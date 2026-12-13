//! Resolving spells and abilities.

use std::sync::Arc;

use forge_cards::ApiType;

use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::{Attempt, Outcome, What};
use crate::rules::{Amount, Defined, DiscardMode, Duration, Effect, Filter, Kw, KwSet, Op, Zone};
use crate::state::{CardId, Ctx, Game, Lasting, Obj, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;

mod choose;
mod counter;
mod effect;
mod entering;
mod fight;
mod replacing;
mod sacrifice;
mod shield;
mod turns;
mod untap;

pub(crate) use choose::forget_chosen;
pub(crate) use effect::effect_rules;
pub(crate) use entering::{enters_tapped, enters_with};
pub(crate) use replacing::shield_of;
pub(crate) use sacrifice::then_later;

pub(crate) type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// An effect in a file of its own: its data, how it is read from a script and what it does.
pub trait Act: std::fmt::Debug + Send + Sync + std::panic::RefUnwindSafe {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop>;

    /// Whether this is bad for what it targets. Only a hint for players choosing targets.
    fn is_harmful(&self) -> bool {
        false
    }

    /// For effects that change damage: how much of it at most.
    fn shield(&self) -> Option<Amount> {
        None
    }
}

/// Reads an effect, or says `None` if it is not one of its own.
type Family = fn(Lower<'_>, ApiType, &Reader<'_>, &Aim<'_, '_>) -> Lowered<Option<Op>>;

/// One line per file. The order does not matter.
const FAMILIES: &[Family] = &[
    fight::lower,
    effect::lower,
    shield::lower,
    turns::lower,
    choose::lower,
    untap::lower,
    counter::lower,
    sacrifice::lower,
];

pub(crate) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    for family in FAMILIES {
        if let Some(op) = family(l, api, r, aim)? {
            return Ok(op);
        }
    }
    Err(format!("effect {api}"))
}

/// Effects that do something else, or only make sense, as part of a replacement effect.
pub(crate) fn lower_replacing(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    match entering::lower(l, api, r)? {
        None => replacing::lower(l, api, r),
        op => Ok(op),
    }
}

impl Game {
    /// CR 608: resolves the top of the stack. Java: `MagicStack.resolveStack`.
    pub(crate) fn resolve_top(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut item) = self.stack.pop() else { return Ok(()) };
        self.frozen = true;
        self.reset_triggers();
        let this = self.tick();
        let before = self.resolving.replace(this);
        let fizzled = self.resolve_item(io, &mut item)?;
        self.resolving = before;
        self.refresh();
        self.reset_triggers();
        if let Some(id) = item.spell
            && self.card(id).zone == Zone::Stack
        {
            let how = Arrival { fizzled: Some(fizzled), ..Arrival::default() };
            self.move_cards_with(io, &[id], Zone::Graveyard, &how)?;
        }
        self.unfreeze(io)
    }

    /// True if nothing happened because no target is legal any more.
    fn resolve_item(&mut self, io: Io<'_, '_>, item: &mut StackItem) -> Result<bool, Stop> {
        // CR 608.2b: without a single legal target left, nothing happens
        let chosen: usize = item.steps.iter().map(|s| s.targets.len()).sum();
        for i in 0..item.steps.len() {
            let (before, rest) = item.steps.split_at_mut(i);
            let step = &mut rest[0];
            if let Some(spec) = step.effect.target.clone() {
                let legal: Vec<_> = step.targets.iter().map(|t| self.is_legal(*t, &spec, &item.ctx, before)).collect();
                let mut keep = legal.iter();
                step.targets.retain(|_| *keep.next().unwrap_or(&false));
                let mut keep = legal.iter();
                step.shares.retain(|_| *keep.next().unwrap_or(&false));
            }
        }
        if chosen > 0 && item.steps.iter().all(|s| s.targets.is_empty()) {
            self.say(|_| format!("{} has no legal target left", item.text));
            return Ok(true);
        }

        if let Some(t) = &item.trigger {
            if !self.all_hold(&t.conditions, &item.ctx) {
                return Ok(false);
            }
            if t.optional {
                let decider = self.defined_players(&t.decider, &item.ctx, &item.steps).first().copied();
                let question = Question::May(t.text.clone());
                if !self.ask_yes(io, decider.unwrap_or(item.ctx.you), question, Some(item.ctx.source.obj.id))? {
                    return Ok(false);
                }
            }
            if let Some(cost) = &t.cost
                && !self.pay(io, cost, 0, item.ctx.you, &item.ctx)?
            {
                return Ok(false);
            }
        }

        if let Some(id) = item.spell
            && self.card(id).rules.is_permanent()
        {
            let attach_to = item.steps.first().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
            self.say(|g| format!("{} enters the battlefield", g.name(id)));
            let how = Arrival { attach_to, ..Arrival::default() };
            self.move_cards_with(io, &[id], Zone::Battlefield, &how)?;
            return Ok(false);
        }

        item.ctx.targets = item.steps.iter().flat_map(|s| &s.targets).copied().collect();
        self.run_steps(io, &mut item.ctx, &item.steps, &item.text)?;
        Ok(false)
    }

    /// Carries out an effect right away, without the stack. Nothing is targeted. Returns its context
    /// as it is afterwards.
    pub(crate) fn run_now(&mut self, io: Io<'_, '_>, effect: &Arc<Effect>, mut ctx: Ctx) -> Result<Ctx, Stop> {
        let mut steps = Vec::new();
        let mut next = Some(effect);
        while let Some(e) = next {
            steps.push(Step { effect: Arc::clone(e), targets: Vec::new(), shares: Vec::new() });
            next = e.next.as_ref();
        }
        let text = ctx.source.rules.name.clone();
        let this = self.tick();
        let before = self.resolving.replace(this);
        self.run_steps(io, &mut ctx, &steps, &text)?;
        self.resolving = before;
        Ok(ctx)
    }

    fn run_steps(&mut self, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step], text: &str) -> Result<(), Stop> {
        for i in 0..steps.len() {
            if self.winner.is_some() {
                break;
            }
            let steps = &steps[..=i];
            // what a replacement effect does is still part of the event it changes
            if i > 0 && ctx.attempt.is_none() {
                self.reset_triggers();
            }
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
                    }
                }
                if paid {
                    self.collect_triggers(ctx.attempt.is_some());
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
            Op::Damage { to, amount: n, divided, by, gather } => {
                let dealers: Vec<_> = match by {
                    None => vec![self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source))],
                    Some(by) => {
                        let cards = self.defined(by, ctx, steps).into_iter();
                        cards.filter_map(|t| if let Target::Card(o) = t { self.known(o) } else { None }).collect()
                    }
                };
                let n = amount(self, n);
                // without anyone to deal it, nothing is gathered either
                if *gather && !dealers.is_empty() && ctx.gathered.is_none() {
                    ctx.gathered = Some(Vec::new());
                }
                let mut hits = Vec::new();
                for dealer in dealers {
                    if *divided {
                        let step = &steps[steps.len() - 1];
                        hits.extend(step.targets.iter().zip(&step.shares).map(|(t, n)| (Arc::clone(&dealer), *t, *n)));
                    } else {
                        hits.extend(self.defined(to, ctx, steps).into_iter().map(|t| (Arc::clone(&dealer), t, n)));
                    }
                }
                self.deal(io, ctx, hits)?;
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
                self.deal(io, ctx, hits)?;
            }
            Op::Draw { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players_each_time(who, ctx, steps) {
                    self.draw(io, p, n)?;
                }
            }
            Op::Mill { who, amount: n } => {
                let n = count(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    let top: Vec<_> = self.player(p).library.iter().take(n).copied().collect();
                    self.move_cards(io, &top, Zone::Graveyard)?;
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
                                self.discard(io, &given)?;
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
                    self.discard(io, &cards)?;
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
                    self.gain_life(io, p, n * times as i32)?;
                }
            }
            Op::LoseLife { who, amount: n } => {
                let n = amount(self, n);
                let players = self.defined_players(who, ctx, steps);
                for p in &players {
                    self.lose_life(io, *p, n)?;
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
                for o in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.add_counters(io, ctx.you, o, kind, n)?;
                }
            }
            Op::PutCountersAll { whose, filter, kind, amount: n } => {
                let n = amount(self, n);
                for id in self.find_of(Zone::Battlefield, whose, filter, ctx, steps) {
                    self.add_counters(io, ctx.you, id, kind, n)?;
                }
            }
            Op::Destroy { what, regenerate } => {
                let cards = self.on_battlefield_only(self.defined_cards(what, ctx, steps));
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(io, &cards, *regenerate)?;
            }
            Op::DestroyAll { whose, filter, regenerate } => {
                let cards = self.find_of_any(Zone::Battlefield, whose, filter, ctx, steps);
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(io, &cards, *regenerate)?;
            }
            Op::SacrificeSource => {
                let o = ctx.source.obj;
                if self.on_battlefield(o) && self.card(o.id).controller == ctx.you {
                    self.sacrifice(io, &[o.id])?;
                }
            }
            Op::Sacrifice { who, filter, amount: n } => {
                let n = count(self, n);
                // nobody can sacrifice what arrived because of an earlier player's sacrifice
                let before = self.find(Zone::Battlefield, filter, ctx);
                for p in self.defined_players(who, ctx, steps) {
                    let mut own: Vec<_> = before.iter().copied().filter(|id| self.card(*id).controller == p).collect();
                    own.retain(|id| !self.cant_sacrifice(*id));
                    let n = n.min(own.len());
                    let choices = own.into_iter().map(Choice::Card).collect();
                    let chosen = self.ask_cards(io, p, Question::Sacrifice, source, choices, n, n)?;
                    let chosen = self.in_graveyard_order(io, &chosen);
                    self.sacrifice(io, &chosen)?;
                }
            }
            Op::Tap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.tap(id);
                }
            }
            Op::Untap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.untap(id, None);
                }
            }
            Op::TapAll { whose, filter, untap } => {
                for id in self.find_of(Zone::Battlefield, whose, filter, ctx, steps) {
                    if *untap {
                        self.untap(id, None);
                    } else {
                        self.tap(id);
                    }
                }
            }
            Op::Token { token, amount: n, owner, tapped } => {
                let n = amount(self, n);
                for p in self.defined_players(owner, ctx, steps) {
                    let mut event = Attempt::about_player(p, What::Tokens(vec![(Arc::clone(token), p, n)]));
                    if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) {
                        continue;
                    }
                    let What::Tokens(list) = event.what else { continue };
                    let mut made = Vec::new();
                    for (token, p, n) in list {
                        self.say(|g| format!("{} creates {n} {}", g.player(p).name, token.name));
                        made.extend((0..n).map(|_| self.create(Arc::clone(&token), p, Zone::Nowhere, true)));
                    }
                    let how = Arrival { tapped: *tapped, ..Arrival::default() };
                    self.move_cards_with(io, &made, Zone::Battlefield, &how)?;
                }
            }
            Op::Move { what, from, to, bottom, tapped, yours, remember } => {
                let cards = self.defined_cards(what, ctx, steps);
                let ids: Vec<_> = cards.iter().map(|o| o.id).filter(|id| from.contains(&self.card(*id).zone)).collect();
                let how = Arrival {
                    controller: yours.as_ref().and_then(|d| self.defined_players(d, ctx, steps).first().copied()),
                    tapped: *tapped,
                    bottom: *bottom,
                    ..Arrival::default()
                };
                for id in &ids {
                    self.say(|g| format!("{} goes to {to:?}", g.name(*id)));
                }
                let ids = if *to == Zone::Library { self.in_owners_order(io, &ids, source)? } else { ids };
                let moved = self.arrive(io, &ids, *to, &how)?;
                if *remember {
                    self.remember(ctx, moved.into_iter().map(Target::Card));
                }
            }
            Op::MoveAll { whose, filter, from, to } => {
                let cards = self.find_of(*from, whose, filter, ctx, steps);
                self.arrive(io, &cards, *to, &Arrival::default())?;
            }
            Op::Search { from, filter, amount: n, to, tapped, mandatory } => {
                let (you, n) = (ctx.you, count(self, n));
                for id in self.search(io, ctx, (*from, *to), filter, n, *mandatory)? {
                    self.say(|g| format!("{} puts {} into {to:?}", g.player(you).name, g.name(id)));
                    let how = Arrival { tapped: *tapped, controller: Some(you), ..Arrival::default() };
                    self.arrive(io, &[id], *to, &how)?;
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
                    self.move_cards(io, &taken, Zone::Hand)?;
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
                        self.move_cards(io, &rest, Zone::Graveyard)?;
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
                    self.counter_spell(io, o, Zone::Graveyard, &Arrival::default())?;
                }
            }
            Op::AttachSource => {
                let host = steps.last().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
                if let Some(host) = host
                    && self.on_battlefield(ctx.source.obj)
                    && host != ctx.source.obj.id
                    && !self.cant_attach(ctx.source.obj.id, host, false)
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

    /// Java: `CounterEffect.removeFromStack`.
    fn counter_spell(&mut self, io: Io<'_, '_>, o: Obj, to: Zone, how: &Arrival) -> Result<(), Stop> {
        let event = Attempt {
            what: What::Counter,
            affected: Target::Card(o),
            card: Some(self.snap(o.id)),
            outcome: None,
            counting: None,
        };
        if !self.cant_happen(&event) {
            self.say(|g| format!("{} is countered", g.name(o.id)));
            self.stack.retain(|s| s.spell != Some(o.id));
            self.move_cards_with(io, &[o.id], to, how)?;
        }
        Ok(())
    }

    /// Moves cards. An Aura that enters without being cast is attached to something its controller
    /// chooses. Without anything to choose it still enters, and then does not stay.
    fn arrive(&mut self, io: Io<'_, '_>, ids: &[CardId], to: Zone, how: &Arrival) -> Result<Vec<Obj>, Stop> {
        if to != Zone::Battlefield || ids.iter().all(|id| self.card(*id).rules.enchant.is_none()) {
            return self.move_cards_with(io, ids, to, how);
        }
        let mut moved = Vec::new();
        let before = self.battlefield.clone();
        for &id in ids {
            let Some(enchant) = self.card(id).rules.enchant.clone() else {
                moved.extend(self.move_cards_with(io, &[id], to, how)?);
                continue;
            };
            let you = how.controller.unwrap_or(self.card(id).owner);
            let mut ctx = self.ctx(id);
            ctx.you = you;
            let fits = |h: &CardId| self.matches(&enchant, &self.snap(*h), &ctx) && !self.cant_attach(id, *h, false);
            let hosts = before.iter().copied().filter(fits);
            let choices: Vec<_> = hosts.map(Choice::Card).collect();
            let host = self.ask_cards(io, you, Question::AttachTo, Some(id), choices, 1, 1)?.first().copied();
            moved.extend(self.move_cards_with(io, &[id], to, &Arrival { attach_to: host, ..how.clone() })?);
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

    fn change(&mut self, affected: Vec<Obj>, power: i32, toughness: i32, kws: KwSet, duration: Duration) {
        // this only lasts until it has kept the permanent tapped once
        if kws.has(Kw::StaysTapped) {
            for o in &affected {
                if self.on_battlefield(*o) {
                    self.card_mut(o.id).stays_tapped = true;
                }
            }
        }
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
