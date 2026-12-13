//! Resolving spells and abilities.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use crate::cost::{Bill, Of};
use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Alt, Amount, Deed, Defined, Effect, Face, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;

mod animate;
pub(crate) mod attributes;
mod cards;
mod cascade;
mod change_zone;
mod copy;
mod dig;
mod earthbend;
mod fight;
mod gain_control;
mod lessen;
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
pub(crate) mod upkeep;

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
    animate::lower,
    attributes::lower,
    cards::lower,
    cascade::lower,
    change_zone::lower,
    copy::lower,
    dig::lower,
    fight::lower,
    gain_control::lower,
    make_card::lower,
    manifest::lower,
    play::lower,
    pump::lower,
    reveal::lower,
    set_state::lower,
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
                self.leave_stack(io, id, Zone::Graveyard, true)?;
            }
            return Ok(());
        }

        if let Some(t) = &item.trigger {
            if !self.all_hold(&t.conditions, &item.ctx) {
                return Ok(());
            }
            if t.optional
                && !self.ask_yes(io, item.ctx.you, Question::May(t.text.clone()), Some(item.ctx.source.obj.id))?
            {
                return Ok(());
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
        self.run_steps(io, &mut item)?;
        if let Some(id) = item.spell
            && self.card(id).zone == Zone::Stack
        {
            self.leave_stack(io, id, Zone::Graveyard, false)?;
        }
        Ok(())
    }

    /// Does something without the stack, such as from an opening hand.
    pub(crate) fn run_now(&mut self, io: Io<'_, '_>, effect: &Arc<Effect>, ctx: Ctx) -> Result<(), Stop> {
        let step = |e: &Effect| Step {
            effect: Arc::new(e.clone()),
            targets: Vec::new(),
            controllers: Vec::new(),
            shares: Vec::new(),
        };
        let steps = effect.chain().map(step).collect();
        let mut item = StackItem { spell: None, lost_card: false, ctx, steps, trigger: None, text: String::new() };
        self.run_steps(io, &mut item)
    }

    pub(crate) fn run_steps(&mut self, io: Io<'_, '_>, item: &mut StackItem) -> Result<(), Stop> {
        let mut skipped: Vec<Arc<Effect>> = Vec::new();
        for i in 0..item.steps.len() {
            self.departed.clear();
            let steps = &item.steps[..=i];
            let effect = Arc::clone(&steps[i].effect);
            if skipped.iter().any(|s| Arc::ptr_eq(s, &effect)) {
                continue;
            }
            if !self.all_hold_in(&effect.conditions, &item.ctx, steps) {
                continue;
            }
            if let Some(unless) = &effect.unless {
                let mut paid = false;
                for p in self.defined_players(&unless.payer, &item.ctx, steps) {
                    let ctx = item.ctx.clone();
                    let bill = Bill { ctx: &ctx, payer: p, of: Of::Effect, steps: Some(steps) };
                    if !paid && self.can_pay(&unless.cost, &bill) {
                        let question = Question::PayUnless(item.text.clone());
                        paid = self.ask_yes(io, p, question, Some(item.ctx.source.obj.id))?
                            && self.pay(io, &unless.cost, &bill, None)?.is_some();
                    }
                }
                if unless.then.is_some_and(|then| then != paid) {
                    let after = std::iter::successors(effect.next.clone(), |e| e.next.clone());
                    skipped.extend(after);
                }
                if paid != unless.switched {
                    continue;
                }
            }
            if effect.remember_targets {
                if effect.forget_others {
                    self.change_memory(&mut item.ctx, |remembered, _| remembered.clear());
                }
                let targets = steps[i].targets.clone();
                self.remember(&mut item.ctx, targets);
            }
            self.run(io, &effect.op, &mut item.ctx, steps)?;
            self.return_cards(io)?;
            self.refresh();
        }
        Ok(())
    }

    pub(crate) fn run(&mut self, io: Io<'_, '_>, op: &Op, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let amount = |g: &Self, a: &Amount| g.amount(a, ctx, steps).max(0);
        let count = |g: &Self, a: &Amount| usize::try_from(g.amount(a, ctx, steps)).unwrap_or(0);
        match op {
            Op::Nothing | Op::Charm { .. } => {}
            Op::ForgetRemembered => self.forget_all(ctx),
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
                for o in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.add_counters(o, kind, n);
                }
            }
            Op::PutCountersAll { whose, filter, kind, amount: n } => {
                let n = amount(self, n);
                for id in self.find_of(Zone::Battlefield, whose, filter, ctx, steps) {
                    self.add_counters(id, kind, n);
                }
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
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.tap(id);
                }
            }
            Op::Untap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.untap(id);
                }
            }
            Op::TapAll { whose, filter, untap } => {
                for id in self.find_of(Zone::Battlefield, whose, filter, ctx, steps) {
                    if *untap {
                        self.untap(id);
                    } else {
                        self.tap(id);
                    }
                }
            }
            Op::Token { token, amount: n, owner, tapped } => {
                let n = amount(self, n);
                for p in self.defined_players(owner, ctx, steps) {
                    let made: Vec<_> = (0..n).map(|_| self.create(Arc::clone(token), p, Zone::Nowhere, true)).collect();
                    self.say(|g| format!("{} creates {n} {}", g.player(p).name, token.name));
                    let mut how = Arrival { tapped: *tapped, ..Arrival::default() };
                    self.choose_entry(io, &made, &mut how)?;
                    self.move_cards_with(&made, Zone::Battlefield, how);
                }
            }
            Op::Act(act) => act.run(self, io, ctx, steps)?,
            Op::CounterSpell => {
                for o in self.defined_cards(&Defined::Targets, ctx, steps) {
                    if self.can_be_countered(o.id) {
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
            Op::Energy { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    self.add_player_counters(p, &crate::poison::energy(), n);
                }
            }
            Op::Mana(made) => {
                let mut kinds = 0;
                for p in self.defined_players(&made.who, ctx, steps) {
                    kinds |= self.add_mana(io, made, p, ctx, steps)?;
                }
                if ctx.tapped_for_mana && kinds != 0 {
                    self.tapped_for_mana(io, ctx, kinds)?;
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
        if let Some(order) = io[usize::from(p.0)].shuffled(self, p) {
            let mut same = [order.clone(), self.player(p).library.clone()];
            same.iter_mut().for_each(|l| l.sort_unstable());
            if same[0] == same[1] {
                self.player_mut(p).library = order;
                return;
            }
        }
        let mut library = std::mem::take(&mut self.player_mut(p).library);
        self.rng.shuffle(&mut library);
        self.player_mut(p).library = library;
    }
}
