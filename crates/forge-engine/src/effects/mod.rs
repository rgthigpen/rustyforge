//! Resolving spells and abilities.

use std::sync::Arc;

use forge_cards::ApiType;

use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, DiscardMode, Duration, Effect, Filter, KwSet, Op, Zone};
use crate::state::{CardId, Ctx, Game, Lasting, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

mod actions;
mod attach;
mod chance;
mod choose;
mod control;
mod counters;
mod damage;
mod fight;
mod gone;
mod life;
mod stack;
mod tokens;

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
    attach::lower,
    chance::lower,
    choose::lower,
    control::lower,
    control::lower_more,
    counters::lower,
    damage::lower,
    damage::lower_tap,
    fight::lower,
    gone::lower,
    life::lower,
    stack::lower,
    tokens::lower,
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
                let each = spec.together == [crate::rules::Together::ForEachPlayer];
                let fits = |t: Target, was: Option<PlayerId>| match t {
                    Target::Card(o) if each => Some(self.card(o.id).controller) == was,
                    _ => step.targets.iter().all(|o| self.fit_together(&spec, *o, t)),
                };
                let was = step.controllers.iter().copied().chain(std::iter::repeat(None));
                let legal = |(t, was): (&Target, _)| self.is_legal(*t, &spec, &item.ctx, before) && fits(*t, was);
                let legal: Vec<_> = step.targets.iter().zip(was).map(legal).collect();
                let mut keep = legal.iter();
                step.controllers.retain(|_| *keep.next().unwrap_or(&false));
                let mut keep = legal.iter();
                step.targets.retain(|_| *keep.next().unwrap_or(&false));
                let mut keep = legal.iter();
                step.shares.retain(|_| *keep.next().unwrap_or(&false));
            }
        }
        if chosen > 0 && item.steps.iter().all(|s| s.targets.is_empty()) {
            self.say(|_| format!("{} has no legal target left", item.text));
            if let Some(id) = item.spell {
                self.not_batched(|g| g.leave_stack(id, Zone::Graveyard, false));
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
            self.move_cards_with(&[id], Zone::Battlefield, Arrival { attach_to, ..Arrival::default() });
            self.moves_event();
            return Ok(());
        }

        item.ctx.targets = item.steps.iter().flat_map(|s| &s.targets).copied().collect();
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
            self.not_batched(|g| g.leave_stack(id, Zone::Graveyard, false));
        }
        Ok(())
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
                let targets = steps[i].targets.clone();
                self.remember(ctx, targets);
            }
            self.run(io, &effect.op, ctx, steps)?;
            self.moves_event();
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
            Op::Mill { who, amount: n } => {
                let n = count(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    let top: Vec<_> = self.player(p).library.iter().take(n).copied().collect();
                    self.move_cards(&top, Zone::Graveyard);
                }
            }
            Op::Discard { who, amount: n, mode } => {
                let n = count(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    let hand = self.player(p).hand.clone();
                    let n = n.min(hand.len());
                    let cards = match mode {
                        DiscardMode::WholeHand => hand,
                        DiscardMode::Random => {
                            let mut hand = hand;
                            if let Some(given) = io[usize::from(p.0)].random_cards(self, p, &hand, n) {
                                self.discard(&given);
                                continue;
                            }
                            self.rng.shuffle(&mut hand);
                            hand.truncate(n);
                            hand
                        }
                        DiscardMode::Choose => {
                            let choices = hand.into_iter().map(Choice::Card).collect();
                            self.ask_cards(io, p, Question::Discard, source, choices, n, n)?
                        }
                    };
                    self.discard(&cards);
                }
            }
            Op::Scry { who, amount: n } => {
                let n = count(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    self.scry(io, p, n, source)?;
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
                self.change(affected, p, t, *kws, *duration);
            }
            Op::PumpAll { whose, filter, power, toughness, kws } => {
                let affected =
                    self.find_of(Zone::Battlefield, whose, filter, ctx, steps).iter().map(|id| self.obj(*id)).collect();
                let (p, t) = (self.amount(power, ctx, steps), self.amount(toughness, ctx, steps));
                self.change(affected, p, t, *kws, Duration::EndOfTurn);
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
            Op::Move { what, from, to, bottom, tapped, yours, remember } => {
                let cards = self.defined_cards(what, ctx, steps);
                let ids: Vec<_> = cards.iter().map(|o| o.id).filter(|id| from.contains(&self.card(*id).zone)).collect();
                let how = Arrival {
                    controller: yours.as_ref().and_then(|d| self.defined_players(d, ctx, steps).first().copied()),
                    tapped: *tapped,
                    bottom: *bottom,
                    attach_to: None,
                };
                for id in &ids {
                    self.say(|g| format!("{} goes to {to:?}", g.name(*id)));
                }
                let ids = if *to == Zone::Library { self.in_owners_order(io, &ids, source)? } else { ids };
                let moved = self.arrive(io, &ids, *to, how)?;
                if *remember {
                    self.remember(ctx, moved.into_iter().map(Target::Card));
                }
            }
            Op::MoveAll { whose, filter, from, to } => {
                let cards = self.find_of(*from, whose, filter, ctx, steps);
                self.arrive(io, &cards, *to, Arrival::default())?;
            }
            Op::Search { from, filter, amount: n, to, tapped, mandatory } => {
                let (you, n) = (ctx.you, count(self, n));
                for id in self.search(io, ctx, (*from, *to), filter, n, *mandatory)? {
                    self.say(|g| format!("{} puts {} into {to:?}", g.player(you).name, g.name(id)));
                    let how = Arrival { tapped: *tapped, controller: Some(you), ..Arrival::default() };
                    self.arrive(io, &[id], *to, how)?;
                }
                if *from == Zone::Library {
                    self.shuffle(io, you);
                }
            }
            Op::Dig { who, look, take, filter, optional, rest_bottom, rest_random, rest_grave } => {
                let look = count(self, look);
                let take = take.as_ref().map(|n| count(self, n));
                for p in self.defined_players(who, ctx, steps) {
                    let top: Vec<_> = self.player(p).library.iter().take(look).copied().collect();
                    let open = |g: &Self, id: &CardId| filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx));
                    let mut taken: Vec<_> = top.iter().copied().filter(|id| open(self, id)).collect();
                    if let Some(n) = take {
                        let n = n.min(taken.len());
                        let min = if *optional { 0 } else { n };
                        let choices = taken.into_iter().map(Choice::Card).collect();
                        let question = Question::Find("cards to put into hand".to_owned());
                        taken = self.ask_cards(io, ctx.you, question, source, choices, min, n)?;
                    }
                    self.move_cards(&taken, Zone::Hand);
                    let mut rest: Vec<_> = top.into_iter().filter(|id| !taken.contains(id)).collect();
                    if *rest_random {
                        let given = io[usize::from(p.0)].random_cards(self, p, &rest, rest.len());
                        rest = given.unwrap_or_else(|| {
                            self.rng.shuffle(&mut rest);
                            rest
                        });
                    } else if rest.len() > 1 {
                        let choices = rest.iter().copied().map(Choice::Card).collect();
                        rest =
                            self.ask_cards(io, ctx.you, Question::Arrange, source, choices, rest.len(), rest.len())?;
                    }
                    if *rest_grave {
                        self.move_cards(&rest, Zone::Graveyard);
                    } else {
                        let library = &mut self.player_mut(p).library;
                        library.retain(|id| !rest.contains(id));
                        if *rest_bottom {
                            library.extend(rest);
                        } else {
                            // each goes on top of the one before
                            rest.into_iter().for_each(|id| library.insert(0, id));
                        }
                    }
                }
            }
            Op::Act(act) => act.run(self, io, ctx, steps)?,
            Op::CounterSpell => {
                for o in self.defined_cards(&Defined::Targets, ctx, steps) {
                    if !self.card(o.id).rules.cant_be_countered {
                        self.say(|g| format!("{} is countered", g.name(o.id)));
                        self.leave_stack(o.id, Zone::Graveyard, false);
                    }
                }
            }
            Op::AttachSource => {
                let host = steps.last().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
                if let Some(host) = host
                    && self.on_battlefield(ctx.source.obj)
                    && host != ctx.source.obj.id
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
    /// chooses. Without anything to choose it still enters, and then does not stay.
    fn arrive(&mut self, io: Io<'_, '_>, ids: &[CardId], to: Zone, how: Arrival) -> Result<Vec<Obj>, Stop> {
        if to != Zone::Battlefield || ids.iter().all(|id| self.card(*id).rules.enchant.is_none()) {
            return Ok(self.move_cards_with(ids, to, how));
        }
        let mut moved = Vec::new();
        let before = self.battlefield.clone();
        for &id in ids {
            let Some(enchant) = self.card(id).rules.enchant.clone() else {
                moved.extend(self.move_cards_with(&[id], to, how));
                continue;
            };
            let you = how.controller.unwrap_or(self.card(id).owner);
            let mut ctx = self.ctx(id);
            ctx.you = you;
            let hosts = before.iter().copied().filter(|h| self.matches(&enchant, &self.snap(*h), &ctx));
            let choices: Vec<_> = hosts.map(Choice::Card).collect();
            let host = self.ask_cards(io, you, Question::AttachTo, Some(id), choices, 1, 1)?.first().copied();
            moved.extend(self.move_cards_with(&[id], to, Arrival { attach_to: host, ..how }));
        }
        Ok(moved)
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
    fn in_owners_order(&self, io: Io<'_, '_>, ids: &[CardId], source: Option<CardId>) -> Result<Vec<CardId>, Stop> {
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

    pub(crate) fn change(&mut self, affected: Vec<Obj>, power: i32, toughness: i32, kws: KwSet, duration: Duration) {
        let until_end_of_turn = duration == Duration::EndOfTurn;
        self.lasting.push(Lasting { affected, power, toughness, kws, until_end_of_turn });
    }

    fn search(
        &self,
        io: Io<'_, '_>,
        ctx: &Ctx,
        (from, to): (Zone, Zone),
        filter: &Filter,
        n: usize,
        mandatory: bool,
    ) -> Result<Vec<CardId>, Stop> {
        let mut found = self.find(from, filter, ctx);
        found.retain(|id| self.card(*id).owner == ctx.you);
        let n = n.min(found.len());
        let choices = found.into_iter().map(Choice::Card).collect();
        let question = Question::Find(format!("cards to put into {to:?}"));
        let min = if mandatory { n } else { 0 };
        self.ask_cards(io, ctx.you, question, Some(ctx.source.obj.id), choices, min, n)
    }

    pub(crate) fn shuffle(&mut self, io: Io<'_, '_>, p: PlayerId) {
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
        self.player_event(forge_cards::TriggerType::Shuffled, p, 0, None);
    }

    fn scry(&mut self, io: Io<'_, '_>, p: PlayerId, n: usize, source: Option<CardId>) -> Result<(), Stop> {
        let top: Vec<_> = self.player(p).library.iter().take(n).copied().collect();
        let cards = |list: &[CardId]| list.iter().copied().map(Choice::Card).collect::<Vec<_>>();
        let bottom = self.ask_cards(io, p, Question::ScryBottom, source, cards(&top), 0, top.len())?;
        let mut kept: Vec<_> = top.iter().copied().filter(|id| !bottom.contains(id)).collect();
        if kept.len() > 1 {
            kept = self.ask_cards(io, p, Question::ScryTop, source, cards(&kept), kept.len(), kept.len())?;
        }
        let library = &mut self.player_mut(p).library;
        library.drain(..top.len());
        library.splice(0..0, kept);
        library.extend(bottom);
        Ok(())
    }
}
