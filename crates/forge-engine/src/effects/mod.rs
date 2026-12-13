//! Resolving spells and abilities.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Alt, Amount, Deed, Defined, Effect, Face, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

mod actions;
mod animate;
mod attach;
pub(crate) mod attributes;
mod cards;
mod cascade;
mod chance;
mod change_zone;
mod choose;
mod control;
mod copy;
mod counters;
mod damage;
mod dig;
mod earthbend;
mod fight;
mod gain_control;
mod gone;
mod lessen;
mod life;
mod make_card;
mod manifest;
pub(crate) mod named;
mod phasing;
pub(crate) mod play;
mod poison;
mod protect;
mod pump;
mod retarget;
mod reveal;
pub(crate) mod set_state;
mod stack;
pub(crate) mod tokens;

pub(crate) type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// An effect in a file of its own: its data, how it is read from a script and what it does.
pub trait Act: std::fmt::Debug + Send + Sync + std::panic::RefUnwindSafe {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop>;

    /// Whether this is bad for what it targets. Only a hint for players choosing targets.
    fn is_harmful(&self) -> bool {
        false
    }
}

/// Reads an effect, or says `None` if it is not one of its own.
type Family = fn(Lower<'_>, ApiType, &Reader<'_>, &Aim<'_, '_>) -> Lowered<Option<Op>>;

/// One line per file. The order does not matter.
const FAMILIES: &[Family] = &[
    actions::lower,
    animate::lower,
    attach::lower,
    attributes::lower,
    cards::lower,
    cascade::lower,
    chance::lower,
    change_zone::lower,
    choose::lower,
    control::lower,
    control::lower_more,
    copy::lower,
    counters::lower,
    damage::lower,
    damage::lower_tap,
    dig::lower,
    fight::lower,
    gain_control::lower,
    gone::lower,
    life::lower,
    make_card::lower,
    manifest::lower,
    play::lower,
    pump::lower,
    reveal::lower,
    set_state::lower,
    stack::lower,
    tokens::lower,
    poison::lower,
    named::lower,
    phasing::lower,
    lessen::lower,
    retarget::lower,
    protect::lower,
    earthbend::lower,
];

pub(crate) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    for family in FAMILIES {
        if let Some(op) = family(l, api, r, aim)? {
            return Ok(op);
        }
    }
    Err(format!("effect {api}"))
}

/// The same, for effects that usually are plain ones.
pub(crate) fn richer(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    match api {
        ApiType::Counter => stack::lower(l, api, r, aim),
        ApiType::DealDamage | ApiType::DamageAll => damage::lower(l, api, r, aim),
        ApiType::Sacrifice | ApiType::Destroy | ApiType::DestroyAll => gone::lower(l, api, r, aim),
        ApiType::Tap | ApiType::Untap => damage::lower_tap(l, api, r, aim),
        _ => counters::lower(l, api, r, aim),
    }
}

impl Game {
    /// CR 608: resolves the top of the stack.
    pub(crate) fn resolve_top(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut item) = self.stack.pop() else { return Ok(()) };
        self.departed.clear();
        // CR 608.2b: without a single legal target left, nothing happens
        let chosen: usize = item.steps.iter().map(|s| s.targets.len()).sum();
        for i in 0..item.steps.len() {
            let (before, rest) = item.steps.split_at_mut(i);
            let step = &mut rest[0];
            if let Some(spec) = step.effect.target.clone() {
                let still = |t: &Target| {
                    self.is_legal(*t, &spec, &item.ctx, before, &step.targets) && self.kept_controller(*t, &spec, step)
                };
                let legal: Vec<_> = step.targets.iter().map(still).collect();
                let mut keep = legal.iter();
                step.targets.retain(|_| *keep.next().unwrap_or(&false));
                let mut keep = legal.iter();
                step.shares.retain(|_| *keep.next().unwrap_or(&false));
            }
        }
        let lost = chosen > 0 && item.steps.iter().all(|s| s.targets.is_empty());
        let bestowed = item.spell.filter(|id| self.card(*id).face == Face::Bestowed);
        if let (true, Some(id)) = (lost, bestowed) {
            // CR 702.103e: without anything to enchant it is a creature after all
            self.show_face(id, Face::Original);
            item.steps.clear();
        } else if lost {
            self.say(|_| format!("{} has no legal target left", item.text));
            if let Some(id) = item.spell {
                self.leave_stack_apart(io, id, true)?;
            }
            return Ok(());
        }

        if let Some(t) = item.trigger.clone() {
            if t.recheck && !self.all_hold(&t.conditions, &item.ctx) {
                return Ok(());
            }
            if self.resolved_too_often(&t, &item.ctx) {
                return Ok(());
            }
            if let Some(decider) = &t.optional {
                let Some(&p) = self.defined_players(decider, &item.ctx, &[]).first() else { return Ok(()) };
                if !self.ask_yes(io, p, Question::May(t.text.clone()), Some(item.ctx.source.obj.id))? {
                    return Ok(());
                }
            }
            if let Some(cost) = &t.cost {
                let (you, x) = (item.ctx.you, item.ctx.x);
                if !self.can_pay(cost, x, you, &item.ctx) || !self.pay(io, cost, x, you, &item.ctx)? {
                    return Ok(());
                }
                self.moves_event();
                self.refresh();
            }
        }

        if let Some(id) = item.spell
            && self.card(id).rules.is_permanent()
        {
            let attach_to = item.steps.first().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
            self.say(|g| format!("{} enters the battlefield", g.name(id)));
            let sneaks = self.card(id).cast.is_some_and(|c| c.alt == Some(Alt::Sneak));
            let mut how = Arrival { attach_to, tapped: sneaks, ..Arrival::default() };
            let player = item.steps.first().and_then(|s| s.targets.first());
            how.enchants.extend(player.and_then(|t| if let Target::Player(p) = t { Some((id, *p)) } else { None }));
            self.choose_entry(io, &[id], &mut how)?;
            self.move_cards_with(&[id], Zone::Battlefield, how);
            self.moves_event();
            if sneaks {
                self.join_attack(id, item.ctx.source.obj);
            }
            self.settle_in(id, item.ctx.you);
            let door = self.card(id).face;
            if matches!(door, Face::LeftSplit | Face::RightSplit) && self.card(id).zone == Zone::Battlefield {
                self.unlocked_event(id, item.ctx.you, door);
            }
            return Ok(());
        }

        item.ctx.targets = item.steps.iter().flat_map(|s| &s.targets).copied().collect();
        if item.spell.is_some() && item.ctx.source.now.kws.has(crate::rules::Kw::Ascend) {
            self.try_bless(item.ctx.you);
        }
        if let Some(gift) = item.spell.and_then(|id| self.card(id).rules.gift.clone())
            && item.ctx.source.marks.gift.is_some()
        {
            self.run_now(io, &gift, item.ctx.clone())?;
        }
        if item.spell.is_none()
            && let Some(first) = item.steps.first()
        {
            let id = crate::chars::ability_id(&first.effect);
            self.abilities_resolved.push((item.ctx.source.obj, id, item.ctx.you));
        }
        self.resolving = Some(Arc::new(item.clone()));
        self.run_steps(io, &mut item.ctx, &item.steps, 0, &item.text)?;
        self.resolving = None;
        self.held_damage = None;
        if let Some(id) = item.spell
            && self.card(id).zone == Zone::Stack
        {
            self.leave_stack_apart(io, id, false)?;
        }
        Ok(())
    }

    /// A spell is done. Nothing looks at that as cards moving together.
    fn leave_stack_apart(&mut self, io: Io<'_, '_>, id: CardId, failed: bool) -> Result<(), Stop> {
        if self.card(id).token {
            self.taken_off_stack(id, Zone::Graveyard, false);
            return Ok(());
        }
        let before = std::mem::take(&mut self.batch);
        self.leave_stack(io, id, Zone::Graveyard, failed)?;
        self.batch = before;
        Ok(())
    }

    /// Does something without the stack, such as from an opening hand.
    pub(crate) fn run_now(&mut self, io: Io<'_, '_>, effect: &Arc<Effect>, mut ctx: Ctx) -> Result<(), Stop> {
        let step = |e: &Effect| Step {
            effect: Arc::new(e.clone()),
            targets: Vec::new(),
            controllers: Vec::new(),
            shares: Vec::new(),
        };
        let steps: Vec<_> = effect.chain().map(step).collect();
        self.run_steps(io, &mut ctx, &steps, 0, "")
    }

    /// Carries out an effect that another one contains, and what follows it. Such effects have no
    /// targets of their own; what they call targeted are those of the effects around them.
    pub(crate) fn run_nested(
        &mut self,
        io: Io<'_, '_>,
        effect: &Arc<Effect>,
        ctx: &mut Ctx,
        steps: &[Step],
    ) -> Result<(), Stop> {
        let mut all = steps.to_vec();
        let mut next = Some(effect);
        while let Some(e) = next {
            all.push(Step { effect: Arc::clone(e), targets: Vec::new(), shares: Vec::new(), controllers: Vec::new() });
            next = e.next.as_ref();
        }
        self.refresh();
        self.run_steps(io, ctx, &all, steps.len(), "")
    }

    /// Carries out the steps after the first `from`.
    fn run_steps(&mut self, io: Io<'_, '_>, ctx: &mut Ctx, all: &[Step], from: usize, text: &str) -> Result<(), Stop> {
        for i in from..all.len() {
            self.departed.clear();
            let steps = &all[..=i];
            let effect = Arc::clone(&steps[i].effect);
            if !self.all_hold_in(&effect.conditions, ctx, steps) {
                continue;
            }
            if let Some(unless) = &effect.unless {
                let mut paid = false;
                for p in self.defined_players(&unless.payer, ctx, steps) {
                    if !paid && self.can_pay(&unless.cost, ctx.x, p, ctx) {
                        let question = Question::PayUnless(text.to_owned());
                        paid = self.ask_yes(io, p, question, Some(ctx.source.obj.id))?
                            && self.pay(io, &unless.cost, ctx.x, p, ctx)?;
                        self.moves_event();
                    }
                }
                if paid != unless.switched {
                    continue;
                }
            }
            if effect.remember_targets {
                if effect.forget_others {
                    self.change_memory(ctx, |remembered, _| remembered.clear());
                }
                let targets = steps[i].targets.clone();
                self.remember(ctx, targets);
            }
            self.run(io, &effect.op, ctx, steps)?;
            self.return_cards(io)?;
            self.moves_event();
            self.refresh();
            self.state_triggers();
        }
        Ok(())
    }

    pub(crate) fn run(&mut self, io: Io<'_, '_>, op: &Op, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let amount = |g: &Self, a: &Amount| g.amount(a, ctx, steps).max(0);
        let count = |g: &Self, a: &Amount| usize::try_from(g.amount(a, ctx, steps)).unwrap_or(0);
        match op {
            Op::Nothing | Op::Charm { .. } => {}
            Op::Damage { to, amount: n, divided } => {
                let dealer = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                let hits: Vec<_> = if *divided {
                    let step = &steps[steps.len() - 1];
                    step.targets.iter().zip(&step.shares).map(|(t, n)| (Arc::clone(&dealer), *t, *n)).collect()
                } else {
                    let n = amount(self, n);
                    self.defined(to, ctx, steps).into_iter().map(|t| (Arc::clone(&dealer), t, n)).collect()
                };
                self.deal_damage(&hits, false);
            }
            Op::DamageAll { whose, cards, players, amount: n } => {
                let n = amount(self, n);
                let dealer = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                let mut targets = Vec::new();
                if let Some(f) = cards {
                    let found = self.find_of_any(Zone::Battlefield, whose, f, ctx, steps);
                    targets.extend(found.iter().map(|id| Target::Card(self.obj(*id))));
                }
                if let Some(players) = players {
                    targets.extend(self.defined_players(players, ctx, steps).into_iter().map(Target::Player));
                }
                let hits: Vec<_> = targets.into_iter().map(|t| (Arc::clone(&dealer), t, n)).collect();
                self.deal_damage(&hits, false);
            }
            Op::Draw { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players_each_time(who, ctx, steps) {
                    self.draw(p, n);
                }
            }
            Op::GainLife { who, amount: n } => {
                let n = amount(self, n);
                let each = self.defined_players_each_time(who, ctx, steps);
                for p in self.defined_players(who, ctx, steps) {
                    // one gain, however often they are referred to
                    let times = each.iter().filter(|q| **q == p).count();
                    self.gain_life(p, n * times as i32);
                }
            }
            Op::LoseLife { who, amount: n } => {
                let n = amount(self, n);
                let players = self.defined_players(who, ctx, steps);
                for p in &players {
                    self.lose_life(*p, n);
                }
                ctx.life_lost = n * players.len() as i32;
            }
            Op::Pump { what, power, toughness, kws, duration } => {
                let affected = self.defined_cards(what, ctx, steps);
                let (p, t) = (self.amount(power, ctx, steps), self.amount(toughness, ctx, steps));
                if let Some(until) = self.until(*duration, ctx) {
                    let what = vec![What::Size(p, t), What::Abilities(Arc::new(AbilityChange::keywords(*kws)))];
                    self.alter(affected, what, until);
                }
            }
            Op::PutCounters { what, kind, amount: n } => {
                let n = amount(self, n);
                let objects = self.with_counters(what, ctx, steps).into_iter();
                let cards = objects.filter(|t| matches!(t, Target::Card(_)));
                let puts = cards.map(|t| (t, kind.clone(), n));
                self.put_counters(puts.collect(), ctx.you);
            }
            Op::PutCountersAll { whose, filter, kind, amount: n } => {
                let n = amount(self, n);
                let cards = self.find_of(Zone::Battlefield, whose, filter, ctx, steps);
                let puts = cards.into_iter().map(|id| (Target::Card(self.obj(id)), kind.clone(), n));
                self.put_counters(puts.collect(), ctx.you);
            }
            Op::Destroy { what } => {
                let cards = self.on_battlefield_only(self.defined_cards(what, ctx, steps));
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(&cards);
            }
            Op::DestroyAll { whose, filter } => {
                let cards = self.find_of_any(Zone::Battlefield, whose, filter, ctx, steps);
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(&cards);
            }
            Op::SacrificeSource => {
                let o = ctx.source.obj;
                if self.on_battlefield(o) && self.card(o.id).controller == ctx.you {
                    self.sacrifice(&[o.id]);
                }
            }
            Op::Sacrifice { who, filter, amount: n } => {
                let n = count(self, n);
                // nobody can sacrifice what arrived because of an earlier player's sacrifice
                let before = self.find(Zone::Battlefield, filter, ctx);
                for p in self.defined_players(who, ctx, steps) {
                    let own: Vec<_> = before.iter().copied().filter(|id| self.card(*id).controller == p).collect();
                    let n = n.min(own.len());
                    let choices = own.into_iter().map(Choice::Card).collect();
                    let chosen = self.ask_cards(io, p, Question::Sacrifice, source, choices, n, n)?;
                    let chosen = self.in_graveyard_order(io, &chosen);
                    self.sacrifice(&chosen);
                }
            }
            Op::Tap { what } => {
                let mut tapped = self.on_battlefield_only(self.defined_cards(what, ctx, steps));
                tapped.retain(|id| self.tap(*id));
                self.tapped_together(&tapped);
            }
            Op::Untap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.untap(id);
                }
            }
            Op::TapAll { whose, filter, untap } => {
                let mut cards = self.find_of(Zone::Battlefield, whose, filter, ctx, steps);
                if *untap {
                    for id in cards {
                        self.untap(id);
                    }
                } else {
                    cards.retain(|id| self.tap(*id));
                    self.tapped_together(&cards);
                }
            }
            Op::Act(act) => act.run(self, io, ctx, steps)?,
            Op::CounterSpell => {
                for o in self.defined_cards(&Defined::Targets, ctx, steps) {
                    if !self.card(o.id).rules.cant_be_countered {
                        self.say(|g| format!("{} is countered", g.name(o.id)));
                        self.stack.retain(|s| s.spell != Some(o.id));
                        self.leave_stack(io, o.id, Zone::Graveyard, true)?;
                    }
                }
            }
            Op::AttachSource => {
                let host = steps.last().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
                if let Some(host) = host
                    && self.on_battlefield(ctx.source.obj)
                    && self.can_attach(ctx.source.obj.id, host, false)
                    && self.card(ctx.source.obj.id).attached_to != Some(host)
                {
                    let time = self.tick();
                    let card = self.card_mut(ctx.source.obj.id);
                    (card.attached_to, card.timestamp) = (Some(host), time);
                }
            }
            Op::Mana(made) => {
                let n = amount(self, &made.amount);
                let kinds: Vec<_> = (0..6).filter(|k| made.kinds & (1 << k) != 0).collect();
                let names = ["white", "blue", "black", "red", "green", "colorless"];
                let choices = kinds.iter().map(|k| Choice::Text(names[*k].to_owned())).collect();
                let picked = self.ask(io, ctx.you, Question::ManaColor, source, choices, 1, 1)?;
                if let Some(kind) = picked.first().map(|i| kinds[*i]) {
                    self.player_mut(ctx.you).pool[kind] += n;
                }
            }
        }
        Ok(())
    }

    /// Moves cards. An Aura that enters without being cast is attached to something its controller
    /// chooses. If there is nothing it could be attached to, not even in a graveyard, it stays where
    /// it is. With only something in a graveyard it enters, and then does not stay.
    pub(crate) fn arrive(&mut self, io: Io<'_, '_>, ids: &[CardId], to: Zone, how: Arrival) -> Result<Vec<Obj>, Stop> {
        let enchants = |g: &Self, id: CardId, how: &Arrival| match how.face {
            Some(face) => g.as_face(id, face).rules.enchant.clone(),
            None => g.card(id).rules.enchant.clone(),
        };
        let here: Vec<_> = ids.iter().copied().filter(|id| self.can_move(*id, to, how.face)).collect();
        let mut how = how;
        if to != Zone::Battlefield || here.iter().all(|id| enchants(self, *id, &how).is_none()) {
            if to == Zone::Battlefield {
                self.choose_entry(io, &here, &mut how)?;
            }
            self.move_cards_with(&here, to, how);
            return Ok(ids.iter().map(|id| self.obj(*id)).collect());
        }
        // what each Aura is attached to is settled before any of them is there
        let mut entering = Vec::new();
        for id in here {
            let attached = how.attach_to.is_some() || how.hosts.iter().any(|(c, _)| *c == id);
            if let Some(enchant) = enchants(self, id, &how).filter(|_| !attached) {
                let you = how.controller.unwrap_or(self.card(id).owner);
                let ctx = Ctx { you, ..self.ctx(id) };
                // a copy can be a creature, and those are never attached
                let creature = self.card(id).rules.is(forge_cards::CoreType::Creature);
                let fits = |h: &CardId| {
                    *h != id
                        && !creature
                        && self.matches(&enchant, &self.snap(*h), &ctx)
                        && !self.guarded_from_attachment(*h, id, false)
                };
                let hosts: Vec<_> = self.battlefield.iter().copied().filter(fits).collect();
                let players: Vec<_> =
                    self.alive().into_iter().filter(|p| self.player_matches(&enchant, *p, &ctx)).collect();
                if !players.is_empty() && !creature {
                    let choices = players.iter().copied().map(Choice::Player).collect();
                    let picked = self.ask(io, you, Question::AttachTo, Some(id), choices, 1, 1)?;
                    how.enchants.extend(picked.first().map(|i| (id, players[*i])));
                    entering.push(id);
                    continue;
                }
                if hosts.is_empty() && !self.cards_in(Zone::Graveyard).iter().any(fits) {
                    continue;
                }
                let choices = hosts.into_iter().map(Choice::Card).collect();
                let host = self.ask_cards(io, you, Question::AttachTo, Some(id), choices, 1, 1)?;
                how.hosts.extend(host.first().map(|h| (id, *h)));
            }
            entering.push(id);
        }
        self.choose_entry(io, &entering, &mut how)?;
        self.move_cards_with(&entering, to, how);
        Ok(ids.iter().map(|id| self.obj(*id)).collect())
    }

    /// Instants and sorceries cannot enter the battlefield, and tokens that have left it stay gone.
    /// What counts is the face that would be there.
    fn can_move(&self, id: CardId, to: Zone, face: Option<Face>) -> bool {
        let c = self.card(id);
        let there = face.map(|f| self.as_face(id, f));
        let rules = there.as_ref().map_or(&c.rules, |s| &s.rules);
        let spell = rules.is(CoreType::Instant) || rules.is(CoreType::Sorcery);
        !(to == Zone::Battlefield && spell)
            && !(c.token && !matches!(c.zone, Zone::Battlefield | Zone::Stack | Zone::Nowhere))
    }

    /// Cards about to go to the graveyard together: the active player's first, each player's in the
    /// order they like.
    pub(crate) fn in_graveyard_order(&self, io: Io<'_, '_>, ids: &[CardId]) -> Vec<CardId> {
        let mut out = Vec::new();
        for p in self.alive() {
            let own: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).owner == p).collect();
            let order = if own.len() > 1 { io[usize::from(p.0)].graveyard_order(self, p, &own) } else { None };
            out.extend(order.unwrap_or(own));
        }
        out
    }

    /// Players put their own cards into a library in the order they like.
    pub(crate) fn in_owners_order(
        &self,
        io: Io<'_, '_>,
        ids: &[CardId],
        source: Option<CardId>,
    ) -> Result<Vec<CardId>, Stop> {
        let mut out = Vec::new();
        for p in self.alive() {
            let own: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).owner == p).collect();
            if own.len() > 1 {
                let choices = own.iter().copied().map(Choice::Card).collect();
                out.extend(self.ask_cards(io, p, Question::Arrange, source, choices, own.len(), own.len())?);
            } else {
                out.extend(own);
            }
        }
        Ok(out)
    }

    fn on_battlefield_only(&self, cards: Vec<Obj>) -> Vec<CardId> {
        cards.into_iter().filter(|o| self.on_battlefield(*o)).map(|o| o.id).collect()
    }

    pub(crate) fn shuffle(&mut self, io: Io<'_, '_>, p: PlayerId) {
        self.new_order(io, p);
        self.deed_event(Deed::Shuffle, p, &[], 0);
    }

    fn new_order(&mut self, io: Io<'_, '_>, p: PlayerId) {
        let given = io[usize::from(p.0)].shuffled(self, p).filter(|order| {
            let mut same = [order.clone(), self.player(p).library.clone()];
            same.iter_mut().for_each(|l| l.sort_unstable());
            same[0] == same[1]
        });
        let library = given.unwrap_or_else(|| {
            let mut library = std::mem::take(&mut self.player_mut(p).library);
            self.rng.shuffle(&mut library);
            library
        });
        self.player_mut(p).library = library;
    }
}
