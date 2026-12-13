//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use forge_cards::CoreType;

use crate::decide::Question;
use crate::effects::Io;
use crate::lasting::When;
use crate::replace::{Attempt, Outcome, What};
use crate::rules::{CounterKind, Event, Filter, Kw, Phase, Zone};
use crate::state::{CardId, Cause, Chars, Ctx, Game, Obj, PlayerId, Snap, StackItem, Target};
use crate::turn::Stop;

/// How cards enter or move, where that is up to the effect moving them or to replacement effects.
#[derive(Clone, Debug, Default)]
pub struct Arrival {
    pub controller: Option<PlayerId>,
    pub tapped: bool,
    pub attach_to: Option<CardId>,
    pub bottom: bool,
    /// Counters it enters with.
    pub counters: Vec<(CounterKind, i32)>,
    /// Whether it moves because it is discarded.
    pub discarded: bool,
    /// Set for a spell on its way from the stack to the graveyard: whether it had no legal target.
    pub fizzled: Option<bool>,
}

/// An event as triggered abilities see it.
#[derive(Clone, Debug)]
pub enum Happened {
    Moved { from: Zone, to: Zone, card: Arc<Snap> },
    Attacks { card: Arc<Snap>, alone: bool },
    Blocks { blocker: Arc<Snap>, attacker: Arc<Snap> },
    Blocked { attacker: Arc<Snap> },
    Phase { phase: Phase, player: PlayerId },
    Cast { card: Arc<Snap>, player: PlayerId },
    Damage { source: Arc<Snap>, target: Target, snap: Option<Arc<Snap>>, combat: bool },
    LifeGained { player: PlayerId },
    Drawn { card: Arc<Snap>, player: PlayerId },
    Sacrificed { card: Arc<Snap>, player: PlayerId },
    Tapped { card: Arc<Snap> },
    Discarded { card: Arc<Snap>, player: PlayerId },
}

impl Happened {
    pub(crate) fn is_entering(&self) -> bool {
        matches!(self, Self::Moved { to: Zone::Battlefield, .. })
    }
}

impl Event {
    /// Whether this kind of event could trigger it. Only there to rule out most of them quickly.
    pub(crate) fn is_about(&self, h: &Happened) -> bool {
        matches!(
            (self, h),
            (Self::ZoneChange { .. } | Self::RememberedLeft { .. }, Happened::Moved { .. })
                | (Self::Attacks { .. }, Happened::Attacks { .. })
                | (Self::Blocks { .. }, Happened::Blocks { .. })
                | (Self::Blocked { .. }, Happened::Blocked { .. })
                | (Self::Phase { .. }, Happened::Phase { .. })
                | (Self::SpellCast { .. }, Happened::Cast { .. })
                | (Self::Damage { .. }, Happened::Damage { .. })
                | (Self::LifeGained { .. }, Happened::LifeGained { .. })
                | (Self::Drawn { .. }, Happened::Drawn { .. })
                | (Self::Sacrificed { .. }, Happened::Sacrificed { .. })
                | (Self::Tapped { .. }, Happened::Tapped { .. })
                | (Self::Discarded { .. }, Happened::Discarded { .. })
        )
    }
}

/// Cards that move at the same time.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// The battlefield before, if anything leaves it.
    pub field: Arc<Vec<Arc<Snap>>>,
    /// What was there, in any case.
    pub there: Vec<Obj>,
    /// What each card was, what it has become, and where.
    moved: Vec<(Arc<Snap>, Obj, Zone)>,
}

impl Game {
    /// Moves cards at the same time, each to its owner's copy of the zone.
    pub(crate) fn move_cards(&mut self, io: Io<'_, '_>, ids: &[CardId], to: Zone) -> Result<Vec<Obj>, Stop> {
        self.move_cards_with(io, ids, to, &Arrival::default())
    }

    /// Moves cards at the same time, unless replacement effects do something else with them. Returns
    /// those that moved, wherever to.
    pub(crate) fn move_cards_with(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        to: Zone,
        how: &Arrival,
    ) -> Result<Vec<Obj>, Stop> {
        let before: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        let opened = self.open_batch(ids);
        for id in ids {
            self.move_one(io, *id, to, how)?;
        }
        self.close_batch(opened);
        Ok(before.iter().filter(|o| !self.is_current(**o)).map(|o| self.obj(o.id)).collect())
    }

    /// From now on everything moves at the same time, until [`Game::close_batch`]. What replacement
    /// effects move instead belongs to it too. False if that was already so.
    pub(crate) fn open_batch(&mut self, ids: &[CardId]) -> bool {
        let leaving = ids.iter().any(|id| self.card(*id).zone == Zone::Battlefield);
        let field = if leaving { self.battlefield.iter().map(|id| self.snap(*id)).collect() } else { Vec::new() };
        match &mut self.open_batch {
            Some(open) => {
                if open.field.is_empty() && leaving {
                    open.field = Arc::new(field);
                }
                false
            }
            None => {
                let there = self.battlefield.iter().map(|id| self.obj(*id)).collect();
                self.open_batch = Some(Batch { field: Arc::new(field), there, moved: Vec::new() });
                true
            }
        }
    }

    /// Everything has moved, and abilities can trigger on it.
    pub(crate) fn close_batch(&mut self, opened: bool) {
        if !opened {
            return;
        }
        let Some(batch) = self.open_batch.take() else { return };
        if batch.moved.is_empty() {
            return;
        }
        self.refresh();
        for (old, new, to) in batch.moved {
            // what left is judged by how it was, everything else by how it is
            let left = old.zone == Zone::Battlefield;
            let card = if left { Arc::clone(&old) } else { self.sized_snap(new.id) };
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(new),
                player: Some(card.controller),
                by: self.resolving,
                ..Cause::default()
            };
            let creature = card.types().is(forge_cards::CoreType::Creature);
            self.creature_died |= left && to == Zone::Graveyard && creature;
            self.happen_later(Happened::Moved { from: old.zone, to, card }, cause, Arc::clone(&batch.field));
        }
    }

    /// Java: `GameAction.changeZone`.
    fn move_one(&mut self, io: Io<'_, '_>, id: CardId, to: Zone, how: &Arrival) -> Result<(), Stop> {
        if self.card(id).effect_of.is_some() {
            self.end_effect(id);
            return Ok(());
        }
        let now = self.snap(id);
        let then = self.open_batch.as_ref().and_then(|b| b.field.iter().find(|s| s.obj == now.obj).cloned());
        let old = then.unwrap_or(now);
        let spell = old.rules.is(CoreType::Instant) || old.rules.is(CoreType::Sorcery);
        // CR 111.8, 304.4, 307.4
        if old.token && !matches!(old.zone, Zone::Battlefield | Zone::Stack | Zone::Nowhere)
            || to == Zone::Battlefield && spell
        {
            return Ok(());
        }
        let mut how = how.clone();
        if old.zone != to {
            let controller = if to == Zone::Battlefield {
                how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { old.owner })
            } else {
                old.owner
            };
            let printed = Arc::clone(&self.card(id).printed);
            let size = Chars { power: printed.power, toughness: printed.toughness, kws: printed.kws };
            let becomes = Snap {
                controller,
                now: size,
                rules: printed,
                zone: if to == Zone::Battlefield { to } else { old.zone },
                attacking: false,
                blocking: false,
                ..Snap::clone(&old)
            };
            let mut event = Attempt {
                what: What::Move { was: Arc::clone(&old), from: old.zone, to, how },
                affected: Target::Card(old.obj),
                card: Some(Arc::new(becomes)),
                outcome: None,
            };
            let outcome = self.replace(io, &mut event)?;
            if outcome.is_some_and(|o| o != Outcome::Updated) {
                let stuck = outcome == Some(Outcome::Prevented) && self.card(id).zone == Zone::Stack;
                if stuck && to != Zone::Graveyard {
                    return self.move_one(io, id, Zone::Graveyard, &Arrival::default());
                }
                return Ok(());
            }
            let What::Move { how: changed, .. } = event.what else { return Ok(()) };
            how = changed;
        }
        self.put(id, &old, to, how);
        Ok(())
    }

    /// Puts a card into a zone, where it becomes something new.
    fn put(&mut self, id: CardId, old: &Arc<Snap>, to: Zone, how: Arrival) {
        let owner = old.owner;
        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
            self.departed.push(Arc::clone(old));
            for other in self.battlefield.clone() {
                if self.card(other).attached_to == Some(id) {
                    self.card_mut(other).attached_to = None;
                }
            }
        }

        let (time, turn) = (self.tick(), self.turn);
        let from_stack = old.zone == Zone::Stack;
        let card = self.card_mut(id);
        card.last = Some(Arc::clone(old));
        card.stay += 1;
        card.zone = to;
        card.timestamp = time;
        card.controller = owner;
        card.rules = Arc::clone(&card.printed);
        card.now.power = card.rules.power;
        card.now.toughness = card.rules.toughness;
        card.now.kws = card.rules.kws;
        (card.tapped, card.settled, card.damage, card.deathtouched) = (false, false, 0, false);
        card.attached_to = None;
        card.counters.clear();
        card.uses.clear();
        card.remembered.clear();
        if !(from_stack && to == Zone::Battlefield) {
            (card.x_paid, card.kicked) = (0, false);
        }
        card.entered_turn = turn;
        if to == Zone::Battlefield {
            card.controller = how.controller.unwrap_or(if from_stack { old.controller } else { owner });
            card.tapped = how.tapped;
            card.attached_to = how.attach_to;
        }
        if let Some(list) = self.zone_list(owner, to) {
            if to == Zone::Library && !how.bottom {
                list.insert(0, id);
            } else {
                list.push(id);
            }
        }
        for (kind, n) in how.counters {
            self.put_counters(id, &kind, n);
        }
        let new = self.obj(id);
        if old.zone == Zone::Battlefield {
            self.moment(When::Leaves(old.obj));
        } else if from_stack && to == Zone::Battlefield {
            self.follow_host(old.obj, new);
        }
        if let Some(batch) = &mut self.open_batch {
            batch.moved.push((Arc::clone(old), new, to));
        }
    }

    /// Changes the number of counters, with nothing else to it.
    pub(crate) fn put_counters(&mut self, id: CardId, kind: &CounterKind, n: i32) {
        let counters = &mut self.card_mut(id).counters;
        match counters.iter_mut().find(|(k, _)| k == kind) {
            Some((_, have)) => *have += n,
            None => counters.push((kind.clone(), n)),
        }
        counters.retain(|(_, n)| *n > 0);
    }

    pub(crate) fn event_matches(&self, event: &Event, happened: &Happened, ctx: &Ctx) -> bool {
        let card = |f: &Option<_>, c: &Snap| f.as_ref().is_none_or(|f| self.matches(f, c, ctx));
        let player = |f: &Option<_>, p: PlayerId| f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx));
        match (event, happened) {
            (Event::ZoneChange { from, to, card: f }, Happened::Moved { from: was, to: now, card }) => {
                from.as_ref().is_none_or(|z| z.contains(was))
                    && to.as_ref().is_none_or(|z| z.contains(now))
                    && was != now
                    && self.matches(f, card, ctx)
            }
            (Event::RememberedLeft { from, to_any }, Happened::Moved { from: was, to: now, card }) => {
                let elsewhere = was != now && from.contains(was);
                // an effect keeps what was exiled by the same thing that made it
                let made_during = self.card(ctx.source.obj.id).made_during;
                let by = ctx.cause.as_ref().and_then(|c| c.by);
                let exiled = *now == Zone::Exile && (by.is_none() || by != made_during);
                let left = elsewhere && !matches!(now, Zone::Stack | Zone::Exile);
                self.matches(&Filter::remembered(), card, ctx) && (*to_any && elsewhere || !to_any && (left || exiled))
            }
            (Event::Attacks { card: f, alone }, Happened::Attacks { card, alone: is_alone }) => {
                (!alone || *is_alone) && self.matches(f, card, ctx)
            }
            (Event::Blocks { card: f, attacker: a }, Happened::Blocks { blocker, attacker }) => {
                self.matches(f, blocker, ctx) && card(a, attacker)
            }
            (Event::Blocked { card: f }, Happened::Blocked { attacker }) => self.matches(f, attacker, ctx),
            (Event::Phase { phase, player: f }, Happened::Phase { phase: now, player }) => {
                phase == now && self.player_matches(f, *player, ctx)
            }
            (Event::SpellCast { card: f, player: by }, Happened::Cast { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (Event::Damage { source: s, target: f, combat: c }, Happened::Damage { source, target, snap, combat }) => {
                c.is_none_or(|c| c == *combat)
                    && card(s, source)
                    && f.as_ref().is_none_or(|f| match (target, snap) {
                        (Target::Player(p), _) => self.player_matches(f, *p, ctx),
                        (Target::Card(_), Some(snap)) => self.matches(f, snap, ctx),
                        (Target::Card(_), None) => false,
                    })
            }
            (Event::LifeGained { player: f }, Happened::LifeGained { player: p }) => player(f, *p),
            (Event::Drawn { card: f, player: by }, Happened::Drawn { card: c, player: p })
            | (Event::Sacrificed { card: f, player: by }, Happened::Sacrificed { card: c, player: p })
            | (Event::Discarded { card: f, player: by }, Happened::Discarded { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (Event::Tapped { card: f }, Happened::Tapped { card }) => self.matches(f, card, ctx),
            _ => false,
        }
    }

    // --- events other than moves ---

    pub(crate) fn phase_event(&mut self, phase: Phase) {
        let player = self.active;
        self.happen(Happened::Phase { phase, player }, Cause { player: Some(player), ..Cause::default() });
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        let card = self.sized_snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(Happened::Cast { card, player }, cause);
    }

    pub(crate) fn tapped_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Tapped { card }, cause);
    }

    pub(crate) fn attack_event(&mut self, id: CardId, defender: PlayerId, alone: bool) {
        let card = self.snap(id);
        let cause = Cause {
            card: Some(Arc::clone(&card)),
            target: Some(Target::Player(defender)),
            defender: Some(defender),
            player: Some(card.controller),
            ..Cause::default()
        };
        self.happen(Happened::Attacks { card, alone }, cause);
    }

    pub(crate) fn block_event(&mut self, blocker: CardId, attacker: CardId) {
        let (blocker, attacker) = (self.snap(blocker), self.snap(attacker));
        let cause = Cause {
            card: Some(Arc::clone(&blocker)),
            target: Some(Target::Card(attacker.obj)),
            target_snap: Some(Arc::clone(&attacker)),
            ..Cause::default()
        };
        self.happen(Happened::Blocks { blocker, attacker }, cause);
    }

    pub(crate) fn blocked_event(&mut self, attacker: CardId, defender: PlayerId) {
        let attacker = self.snap(attacker);
        let cause = Cause { card: Some(Arc::clone(&attacker)), defender: Some(defender), ..Cause::default() };
        self.happen(Happened::Blocked { attacker }, cause);
    }

    // --- life, damage and cards ---

    pub(crate) fn gain_life(&mut self, _io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        if n > 0 && !self.player(p).lost && !self.cant_gain_life(p) {
            self.player_mut(p).life += n;
            self.say(|g| format!("{} gains {n} life ({})", g.player(p).name, g.player(p).life));
            self.happen(Happened::LifeGained { player: p }, Cause { player: Some(p), amount: n, ..Cause::default() });
        }
        Ok(())
    }

    pub(crate) fn lose_life(&mut self, _io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        if n > 0 && !self.cant_lose_life(p) {
            self.player_mut(p).life -= n;
            self.say(|g| format!("{} loses {n} life ({})", g.player(p).name, g.player(p).life));
        }
        Ok(())
    }

    /// Deals damage from several sources at once. Java: `GameAction.dealDamage`.
    pub(crate) fn deal_damage(&mut self, io: Io<'_, '_>, hits: &[Hit], combat: bool) -> Result<(), Stop> {
        // one amount for each source and target
        let mut table: Vec<Hit> = Vec::new();
        for (source, target, n) in hits.iter().filter(|h| h.2 > 0) {
            match table.iter_mut().find(|h| h.0.obj == source.obj && h.1 == *target) {
                Some(same) => same.2 += n,
                None => table.push((Arc::clone(source), *target, *n)),
            }
        }
        let mut sources: Vec<Arc<Snap>> = Vec::new();
        for (source, ..) in &table {
            if sources.iter().all(|s| s.obj != source.obj) {
                sources.push(Arc::clone(source));
            }
        }
        let mut lost = vec![0; self.players.len()];
        for source in sources {
            let mut sum = 0;
            for (_, target, n) in table.iter().filter(|h| h.0.obj == source.obj) {
                let snap = match target {
                    Target::Player(p) if !self.player(*p).lost => {
                        lost[usize::from(p.0)] += n;
                        None
                    }
                    Target::Card(o) if self.on_battlefield(*o) && self.card(o.id).rules.can_be_damaged() => {
                        let snap = self.snap(o.id);
                        let card = self.card_mut(o.id);
                        card.damage += n;
                        card.deathtouched |= source.now.kws.has(Kw::Deathtouch);
                        Some(snap)
                    }
                    _ => continue,
                };
                sum += n;
                self.say(|g| format!("{} deals {n} damage to {}", source.rules.name, g.target_name(*target)));
                let cause = Cause {
                    card: Some(Arc::clone(&source)),
                    target: Some(*target),
                    target_snap: snap.clone(),
                    player: Some(source.controller),
                    amount: *n,
                    ..Cause::default()
                };
                let event = Happened::Damage { source: Arc::clone(&source), target: *target, snap, combat };
                if combat || matches!(target, Target::Card(_)) {
                    self.happen_later(event, cause, Arc::default());
                } else {
                    self.happen(event, cause);
                }
            }
            // lifelink is one gain for everything a source dealt
            if sum > 0 && source.now.kws.has(Kw::Lifelink) {
                self.gain_life(io, source.controller, sum)?;
            }
        }
        for p in self.player_ids() {
            self.lose_life(io, p, lost[usize::from(p.0)])?;
        }
        if combat {
            self.run_waiting(io)?;
        }
        Ok(())
    }

    pub(crate) fn draw(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        for _ in 0..n {
            let Some(&id) = self.player(p).library.first() else {
                self.player_mut(p).drew_from_empty = true;
                return Ok(());
            };
            self.move_cards(io, &[id], Zone::Hand)?;
            self.say(|g| format!("{} draws a card", g.player(p).name));
            let card = self.snap(id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(p), ..Cause::default() };
            self.happen(Happened::Drawn { card, player: p }, cause);
        }
        Ok(())
    }

    pub(crate) fn sacrifice(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<(), Stop> {
        let snaps: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        for s in &snaps {
            self.say(|g| format!("{} sacrifices {}", g.player(s.controller).name, s.rules.name));
        }
        self.move_cards(io, ids, Zone::Graveyard)?;
        for s in snaps {
            let player = s.controller;
            let cause = Cause { card: Some(Arc::clone(&s)), player: Some(player), ..Cause::default() };
            self.happen(Happened::Sacrificed { card: s, player }, cause);
        }
        Ok(())
    }

    /// Destroys permanents at the same time. They can only be regenerated if `regenerate`.
    pub(crate) fn destroy(&mut self, io: Io<'_, '_>, ids: &[CardId], regenerate: bool) -> Result<(), Stop> {
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.has(*id, Kw::Indestructible)).collect();
        let opened = self.open_batch(&ids);
        for id in ids {
            let mut event = Attempt {
                what: What::Destroy { regenerate },
                affected: Target::Card(self.obj(id)),
                card: Some(self.snap(id)),
                outcome: None,
            };
            if self.replace(io, &mut event)?.is_none() {
                self.say(|g| format!("{} is destroyed", g.name(id)));
                self.move_one(io, id, Zone::Graveyard, &Arrival::default())?;
            }
        }
        self.close_batch(opened);
        Ok(())
    }

    pub(crate) fn discard(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<(), Stop> {
        for id in ids {
            self.say(|g| format!("{} discards {}", g.player(g.card(*id).owner).name, g.name(*id)));
        }
        let how = Arrival { discarded: true, ..Arrival::default() };
        self.move_cards_with(io, ids, Zone::Graveyard, &how)?;
        for id in ids {
            let card = self.snap(*id);
            let player = card.owner;
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
            self.happen(Happened::Discarded { card, player }, cause);
        }
        Ok(())
    }

    pub(crate) fn add_counters(&mut self, _io: Io<'_, '_>, id: CardId, kind: &CounterKind, n: i32) -> Result<(), Stop> {
        self.put_counters(id, kind, n);
        Ok(())
    }

    // --- the stack ---

    /// CR 603.3: the active player's triggers go on the stack first. False if there were none.
    pub(crate) fn stack_triggers(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        if self.pending.is_empty() {
            return Ok(false);
        }
        let mut pending = std::mem::take(&mut self.pending);
        for p in self.alive() {
            let (mut mine, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(|t| t.ctx.you == p);
            pending = rest;
            mine.retain(|t| !io[usize::from(p.0)].leaves_out(self, t.ctx.source.obj.id, &t.trigger.text));
            if mine.len() > 1 {
                let choices = mine.iter().map(|t| t.as_choice());
                let order =
                    self.ask(io, p, Question::OrderTriggers, None, choices.collect(), mine.len(), mine.len())?;
                mine = order.into_iter().map(|i| mine[i].clone()).collect();
            }
            for t in mine {
                if let Some(steps) = self.choose_steps(io, p, &t.trigger.effect, &t.ctx)? {
                    self.say(|_| format!("{} triggers: {}", t.ctx.source.rules.name, t.trigger.text));
                    let text = t.trigger.text.clone();
                    self.stack.push(StackItem { spell: None, ctx: t.ctx, steps, trigger: Some(t.trigger), text });
                    io[usize::from(p.0)].stacked(self, p);
                }
            }
        }
        Ok(true)
    }
}

/// Damage from one source to one target.
pub(crate) type Hit = (Arc<Snap>, Target, i32);
