//! Resolving spells and abilities.

use std::sync::Arc;

use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::rules::{Amount, Defined, DiscardMode, Duration, Filter, KwSet, Op, Zone};
use crate::state::{CardId, Ctx, Game, Lasting, Obj, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

impl Game {
    /// CR 608: resolves the top of the stack.
    pub(crate) fn resolve_top(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut item) = self.stack.pop() else { return Ok(()) };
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
            if let Some(id) = item.spell {
                self.move_cards(&[id], Zone::Graveyard);
            }
            return Ok(());
        }

        if let Some(id) = item.spell
            && self.card(id).rules.is_permanent()
        {
            let attach_to = item.steps.first().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
            self.say(|g| format!("{} enters the battlefield", g.name(id)));
            self.move_cards_with(&[id], Zone::Battlefield, Arrival { attach_to, ..Arrival::default() });
            return Ok(());
        }

        self.run_steps(io, &mut item)?;
        if let Some(id) = item.spell
            && self.card(id).zone == Zone::Stack
        {
            self.move_cards(&[id], Zone::Graveyard);
        }
        Ok(())
    }

    fn run_steps(&mut self, io: Io<'_, '_>, item: &mut StackItem) -> Result<(), Stop> {
        for i in 0..item.steps.len() {
            let steps = &item.steps[..=i];
            let effect = Arc::clone(&steps[i].effect);
            if !self.all_hold_in(&effect.conditions, &item.ctx, steps) {
                continue;
            }
            if let Some(unless) = &effect.unless {
                let mut paid = false;
                for p in self.defined_players(&unless.payer, &item.ctx, steps) {
                    if !paid && self.can_pay(&unless.cost, item.ctx.x, p, &item.ctx) {
                        let question = Question::PayUnless(item.text.clone());
                        paid = self.ask_yes(io, p, question, Some(item.ctx.source.obj.id))?
                            && self.pay(io, &unless.cost, item.ctx.x, p, &item.ctx)?;
                    }
                }
                if paid != unless.switched {
                    continue;
                }
            }
            // a moved card is remembered as what it became
            let targets: Vec<_> = steps[i].targets.iter().map(|t| (*t, self.target_card(*t))).collect();
            self.run(io, &effect.op, &mut item.ctx, steps)?;
            if effect.remember_targets {
                let now = targets.into_iter().map(|(t, card)| card.map_or(t, |id| Target::Card(self.obj(id))));
                item.ctx.remembered.extend(now);
            }
            self.refresh();
        }
        Ok(())
    }

    fn run(&mut self, io: Io<'_, '_>, op: &Op, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let amount = |g: &Self, a: &Amount| g.amount(a, ctx, steps).max(0);
        let count = |g: &Self, a: &Amount| usize::try_from(g.amount(a, ctx, steps)).unwrap_or(0);
        match op {
            Op::Nothing | Op::Charm { .. } => {}
            Op::ForgetRemembered => ctx.remembered.clear(),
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
            Op::DamageAll { cards, players, amount: n } => {
                let n = amount(self, n);
                let dealer = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                let mut targets = Vec::new();
                if let Some(f) = cards {
                    targets.extend(self.find(Zone::Battlefield, f, ctx).iter().map(|id| Target::Card(self.obj(*id))));
                }
                if let Some(f) = players {
                    targets.extend(
                        self.alive().into_iter().filter(|p| self.player_matches(f, *p, ctx)).map(Target::Player),
                    );
                }
                let hits: Vec<_> = targets.into_iter().map(|t| (Arc::clone(&dealer), t, n)).collect();
                self.deal_damage(&hits, false);
            }
            Op::Draw { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players(who, ctx, steps) {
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
                for p in self.defined_players(who, ctx, steps) {
                    self.gain_life(p, n);
                }
            }
            Op::LoseLife { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players(who, ctx, steps) {
                    self.lose_life(p, n);
                }
            }
            Op::Pump { what, power, toughness, kws, duration } => {
                let affected = self.defined_cards(what, ctx, steps);
                let (p, t) = (self.amount(power, ctx, steps), self.amount(toughness, ctx, steps));
                self.change(affected, p, t, *kws, *duration);
            }
            Op::PumpAll { filter, power, toughness, kws } => {
                let affected = self.find(Zone::Battlefield, filter, ctx).iter().map(|id| self.obj(*id)).collect();
                let (p, t) = (self.amount(power, ctx, steps), self.amount(toughness, ctx, steps));
                self.change(affected, p, t, *kws, Duration::EndOfTurn);
            }
            Op::PutCounters { what, kind, amount: n } => {
                let n = amount(self, n);
                for o in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.add_counters(o, kind, n);
                }
            }
            Op::PutCountersAll { filter, kind, amount: n } => {
                let n = amount(self, n);
                for id in self.find(Zone::Battlefield, filter, ctx) {
                    self.add_counters(id, kind, n);
                }
            }
            Op::Destroy { what } => {
                let cards = self.on_battlefield_only(self.defined_cards(what, ctx, steps));
                self.destroy(&cards);
            }
            Op::DestroyAll { filter } => {
                let cards = self.find(Zone::Battlefield, filter, ctx);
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
                let mut all = Vec::new();
                for p in self.defined_players(who, ctx, steps) {
                    let mut own = self.find(Zone::Battlefield, filter, ctx);
                    own.retain(|id| self.card(*id).controller == p);
                    let n = n.min(own.len());
                    let choices = own.into_iter().map(Choice::Card).collect();
                    all.extend(self.ask_cards(io, p, Question::Sacrifice, source, choices, n, n)?);
                }
                self.sacrifice(&all);
            }
            Op::Tap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.tap(id);
                }
            }
            Op::Untap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.card_mut(id).tapped = false;
                }
            }
            Op::TapAll { filter, untap } => {
                for id in self.find(Zone::Battlefield, filter, ctx) {
                    if *untap {
                        self.card_mut(id).tapped = false;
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
                    self.move_cards_with(&made, Zone::Battlefield, Arrival { tapped: *tapped, ..Arrival::default() });
                }
            }
            Op::Move { what, from, to, bottom, tapped, yours, remember } => {
                let cards = self.defined_cards(what, ctx, steps);
                let ids: Vec<_> = cards.iter().map(|o| o.id).filter(|id| from.contains(&self.card(*id).zone)).collect();
                let how =
                    Arrival { controller: yours.then_some(ctx.you), tapped: *tapped, bottom: *bottom, attach_to: None };
                for id in &ids {
                    self.say(|g| format!("{} goes to {to:?}", g.name(*id)));
                }
                let moved = self.move_cards_with(&ids, *to, how);
                if *remember {
                    ctx.remembered.extend(moved.into_iter().map(Target::Card));
                }
            }
            Op::MoveAll { filter, from, to } => {
                let cards = self.find(*from, filter, ctx);
                self.move_cards(&cards, *to);
            }
            Op::Search { from, filter, amount: n, to, tapped, mandatory } => {
                let (you, n) = (ctx.you, count(self, n));
                self.search(io, ctx, (*from, *to), filter, n, *mandatory)?.iter().for_each(|id| {
                    self.say(|g| format!("{} puts {} into {to:?}", g.player(you).name, g.name(*id)));
                    let how = Arrival { tapped: *tapped, controller: Some(you), ..Arrival::default() };
                    self.move_cards_with(&[*id], *to, how);
                });
                if *from == Zone::Library {
                    self.shuffle(you);
                }
            }
            Op::Dig { who, look, take, filter, optional, rest_bottom, rest_grave } => {
                let look = count(self, look);
                let take = take.as_ref().map(|n| count(self, n));
                for p in self.defined_players(who, ctx, steps) {
                    let top: Vec<_> = self.player(p).library.iter().take(look).copied().collect();
                    let open = |g: &Self, id: &CardId| filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx));
                    let mut taken: Vec<_> = top.iter().copied().filter(|id| open(self, id)).collect();
                    if let Some(n) = take {
                        let n = n.min(taken.len());
                        // a filter lets you decline, since nobody else sees the cards
                        let min = if *optional || filter.is_some() { 0 } else { n };
                        let choices = taken.into_iter().map(Choice::Card).collect();
                        let question = Question::Find("cards to put into hand".to_owned());
                        taken = self.ask_cards(io, ctx.you, question, source, choices, min, n)?;
                    }
                    self.move_cards(&taken, Zone::Hand);
                    let rest: Vec<_> = top.into_iter().filter(|id| !taken.contains(id)).collect();
                    if *rest_grave {
                        self.move_cards(&rest, Zone::Graveyard);
                    } else if *rest_bottom {
                        let library = &mut self.player_mut(p).library;
                        library.retain(|id| !rest.contains(id));
                        library.extend(rest);
                    }
                }
            }
            Op::Fight { a, b } => {
                let fighter = |g: &Self, d: &Defined| {
                    let o = *g.defined_cards(d, ctx, steps).first()?;
                    (g.on_battlefield(o) && g.card(o.id).rules.is(forge_cards::CoreType::Creature))
                        .then(|| g.snap(o.id))
                };
                if let (Some(a), Some(b)) = (fighter(self, a), fighter(self, b)) {
                    let hits = [
                        (Arc::clone(&a), Target::Card(b.obj), a.now.power),
                        (Arc::clone(&b), Target::Card(a.obj), b.now.power),
                    ];
                    self.deal_damage(&hits, false);
                }
            }
            Op::CounterSpell => {
                for o in self.defined_cards(&Defined::Targets, ctx, steps) {
                    if !self.card(o.id).rules.cant_be_countered {
                        self.say(|g| format!("{} is countered", g.name(o.id)));
                        self.stack.retain(|s| s.spell != Some(o.id));
                        self.move_cards(&[o.id], Zone::Graveyard);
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

    fn on_battlefield_only(&self, cards: Vec<Obj>) -> Vec<CardId> {
        cards.into_iter().filter(|o| self.on_battlefield(*o)).map(|o| o.id).collect()
    }

    fn change(&mut self, affected: Vec<Obj>, power: i32, toughness: i32, kws: KwSet, duration: Duration) {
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

    pub(crate) fn shuffle(&mut self, p: PlayerId) {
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
