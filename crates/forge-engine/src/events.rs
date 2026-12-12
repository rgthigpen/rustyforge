//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use crate::decide::{Agent, Choice, Question};
use crate::rules::{CounterKind, Enters, Event, Kw, Phase, Zone};
use crate::state::{AbilityRef, CardId, Cause, Ctx, Game, Obj, PendingTrigger, PlayerId, Snap, StackItem, Target};
use crate::turn::Stop;

/// How cards enter or move, where that is up to the effect moving them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Arrival {
    pub controller: Option<PlayerId>,
    pub tapped: bool,
    pub attach_to: Option<CardId>,
    pub bottom: bool,
}

enum Happened<'a> {
    Moved { from: Zone, to: Zone, card: &'a Snap },
    Attacks { card: &'a Snap, alone: bool },
    Blocks { blocker: &'a Snap, attacker: &'a Snap },
    Blocked { attacker: &'a Snap },
    Phase { phase: Phase, player: PlayerId },
    Cast { card: &'a Snap, player: PlayerId },
    Damage { source: &'a Snap, target: Target, snap: Option<&'a Snap>, combat: bool },
    LifeGained { player: PlayerId },
    Drawn { player: PlayerId },
    Sacrificed { card: &'a Snap, player: PlayerId },
    Tapped { card: &'a Snap },
    Discarded { card: &'a Snap, player: PlayerId },
}

impl Game {
    /// Moves cards at the same time, each to its owner's copy of the zone.
    pub(crate) fn move_cards(&mut self, ids: &[CardId], to: Zone) -> Vec<Obj> {
        self.move_cards_with(ids, to, Arrival::default())
    }

    pub(crate) fn move_cards_with(&mut self, ids: &[CardId], to: Zone, how: Arrival) -> Vec<Obj> {
        if ids.is_empty() {
            return Vec::new();
        }
        // CR 603.10: abilities that watch things leave look at the battlefield from before
        let leaving = ids.iter().any(|id| self.card(*id).zone == Zone::Battlefield);
        let watchers: Vec<_> =
            if leaving { self.battlefield.iter().map(|id| self.snap(*id)).collect() } else { Vec::new() };
        let before: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();

        for (id, old) in ids.iter().zip(&before) {
            self.move_one(*id, old, to, how);
        }
        self.refresh();

        let moved: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        for (old, new) in before.iter().zip(&moved) {
            // what left is judged by how it was, everything else by how it is
            let card = if old.zone == Zone::Battlefield { Arc::clone(old) } else { self.snap(new.id) };
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(*new),
                player: Some(card.controller),
                ..Cause::default()
            };
            let event = Happened::Moved { from: old.zone, to, card: &card };
            if old.zone == Zone::Battlefield {
                if to == Zone::Graveyard && card.types().is(forge_cards::CoreType::Creature) {
                    self.creature_died = true;
                }
                self.notice(&event, &cause, &watchers);
            } else {
                self.notice(&event, &cause, &self.current_watchers());
            }
        }
        moved
    }

    fn move_one(&mut self, id: CardId, old: &Arc<Snap>, to: Zone, how: Arrival) {
        let owner = old.owner;
        // decided before the card is there, so it does not count itself
        let (mut tapped, mut counters) = (how.tapped, Vec::new());
        if to == Zone::Battlefield {
            let mut ctx = self.ctx_of(Arc::clone(old));
            ctx.you = how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { owner });
            for e in &old.rules.enters {
                match e {
                    Enters::Tapped(conditions) => tapped |= self.all_hold(conditions, &ctx),
                    Enters::Counters(kind, n, conditions) => {
                        if self.all_hold(conditions, &ctx) {
                            counters.push((kind.clone(), self.amount(n, &ctx, &[])));
                        }
                    }
                }
            }
        }

        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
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
        card.now.power = card.rules.power;
        card.now.toughness = card.rules.toughness;
        card.now.kws = card.rules.kws;
        (card.tapped, card.settled, card.damage, card.deathtouched) = (false, false, 0, false);
        card.attached_to = None;
        card.counters.clear();
        card.uses.clear();
        if !(from_stack && to == Zone::Battlefield) {
            (card.x_paid, card.kicked) = (0, false);
        }
        if to == Zone::Battlefield {
            card.controller = how.controller.unwrap_or(if from_stack { old.controller } else { owner });
            card.entered_turn = turn;
            card.tapped = tapped;
            card.attached_to = how.attach_to;
        }
        if let Some(list) = self.zone_list(owner, to) {
            if to == Zone::Library && !how.bottom {
                list.insert(0, id);
            } else {
                list.push(id);
            }
        }
        for (kind, n) in counters {
            self.add_counters(id, &kind, n);
        }
    }

    pub(crate) fn add_counters(&mut self, id: CardId, kind: &CounterKind, n: i32) {
        let counters = &mut self.card_mut(id).counters;
        match counters.iter_mut().find(|(k, _)| k == kind) {
            Some((_, have)) => *have += n,
            None => counters.push((kind.clone(), n)),
        }
        counters.retain(|(_, n)| *n > 0);
    }

    fn current_watchers(&self) -> Vec<Arc<Snap>> {
        self.battlefield
            .iter()
            .filter(|id| !self.card(**id).rules.triggers.is_empty())
            .map(|id| self.snap(*id))
            .collect()
    }

    /// Puts every ability that triggers on this event in line for the stack.
    fn notice(&mut self, happened: &Happened<'_>, cause: &Cause, watchers: &[Arc<Snap>]) {
        for source in watchers {
            for (i, trigger) in source.rules.triggers.iter().enumerate() {
                let mut ctx = self.ctx_of(Arc::clone(source));
                if !self.event_matches(&trigger.event, happened, &ctx) {
                    continue;
                }
                ctx.cause = Some(Arc::new(cause.clone()));
                if !self.all_hold(&trigger.conditions, &ctx) {
                    continue;
                }
                if let Some(limit) = trigger.per_turn {
                    if self.uses(source.obj.id, AbilityRef::Trigger(i)) >= limit {
                        continue;
                    }
                    self.count_use(source.obj.id, AbilityRef::Trigger(i));
                }
                self.pending.push(PendingTrigger { trigger: Arc::clone(trigger), ctx });
            }
        }
    }

    fn event_matches(&self, event: &Event, happened: &Happened<'_>, ctx: &Ctx) -> bool {
        let card = |f: &Option<_>, c: &Snap| f.as_ref().is_none_or(|f| self.matches(f, c, ctx));
        let player = |f: &Option<_>, p: PlayerId| f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx));
        match (event, happened) {
            (Event::ZoneChange { from, to, card: f }, Happened::Moved { from: was, to: now, card }) => {
                from.as_ref().is_none_or(|z| z.contains(was))
                    && to.as_ref().is_none_or(|z| z.contains(now))
                    && was != now
                    && self.matches(f, card, ctx)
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
            (Event::LifeGained { player: f }, Happened::LifeGained { player: p })
            | (Event::Drawn { player: f }, Happened::Drawn { player: p }) => player(f, *p),
            (Event::Sacrificed { card: f, player: by }, Happened::Sacrificed { card: c, player: p })
            | (Event::Discarded { card: f, player: by }, Happened::Discarded { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (Event::Tapped { card: f }, Happened::Tapped { card }) => self.matches(f, card, ctx),
            _ => false,
        }
    }

    // --- events other than moves ---

    fn happen(&mut self, happened: &Happened<'_>, cause: &Cause) {
        let watchers = self.current_watchers();
        self.notice(happened, cause, &watchers);
    }

    pub(crate) fn phase_event(&mut self, phase: Phase) {
        let player = self.active;
        self.happen(&Happened::Phase { phase, player }, &Cause { player: Some(player), ..Cause::default() });
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(&Happened::Cast { card: &card, player }, &cause);
    }

    pub(crate) fn tapped_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(&Happened::Tapped { card: &card }, &cause);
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
        self.happen(&Happened::Attacks { card: &card, alone }, &cause);
    }

    pub(crate) fn block_event(&mut self, blocker: CardId, attacker: CardId) {
        let (blocker, attacker) = (self.snap(blocker), self.snap(attacker));
        let cause = Cause {
            card: Some(Arc::clone(&blocker)),
            target: Some(Target::Card(attacker.obj)),
            target_snap: Some(Arc::clone(&attacker)),
            ..Cause::default()
        };
        self.happen(&Happened::Blocks { blocker: &blocker, attacker: &attacker }, &cause);
    }

    pub(crate) fn blocked_event(&mut self, attacker: CardId, defender: PlayerId) {
        let attacker = self.snap(attacker);
        let cause = Cause { card: Some(Arc::clone(&attacker)), defender: Some(defender), ..Cause::default() };
        self.happen(&Happened::Blocked { attacker: &attacker }, &cause);
    }

    // --- life, damage and cards ---

    pub(crate) fn gain_life(&mut self, p: PlayerId, n: i32) {
        if n > 0 && !self.player(p).lost {
            self.player_mut(p).life += n;
            self.say(|g| format!("{} gains {n} life ({})", g.player(p).name, g.player(p).life));
            self.happen(&Happened::LifeGained { player: p }, &Cause { player: Some(p), amount: n, ..Cause::default() });
        }
    }

    pub(crate) fn lose_life(&mut self, p: PlayerId, n: i32) {
        if n > 0 {
            self.player_mut(p).life -= n;
            self.say(|g| format!("{} loses {n} life ({})", g.player(p).name, g.player(p).life));
        }
    }

    /// Deals damage from several sources at once (CR 120.3).
    pub(crate) fn deal_damage(&mut self, hits: &[(Arc<Snap>, Target, i32)], combat: bool) {
        let mut dealt = Vec::new();
        for (source, target, n) in hits {
            if *n <= 0 {
                continue;
            }
            let snap = match target {
                Target::Player(p) => {
                    if self.player(*p).lost {
                        continue;
                    }
                    self.player_mut(*p).life -= n;
                    None
                }
                Target::Card(o) => {
                    if !self.on_battlefield(*o) {
                        continue;
                    }
                    let snap = self.snap(o.id);
                    let card = self.card_mut(o.id);
                    card.damage += n;
                    card.deathtouched |= source.now.kws.has(Kw::Deathtouch);
                    Some(snap)
                }
            };
            self.say(|g| {
                let life = match target {
                    Target::Player(p) => format!(" ({})", g.player(*p).life),
                    Target::Card(_) => String::new(),
                };
                format!("{} deals {n} damage to {}{life}", source.rules.name, g.target_name(*target))
            });
            dealt.push((source, *target, snap, *n));
        }
        for (source, target, snap, n) in dealt {
            if source.now.kws.has(Kw::Lifelink) {
                self.gain_life(source.controller, n);
            }
            let cause = Cause {
                card: Some(Arc::clone(source)),
                target: Some(target),
                target_snap: snap.clone(),
                player: Some(source.controller),
                amount: n,
                ..Cause::default()
            };
            self.happen(&Happened::Damage { source, target, snap: snap.as_deref(), combat }, &cause);
        }
    }

    pub(crate) fn draw(&mut self, p: PlayerId, n: i32) {
        for _ in 0..n {
            let Some(&id) = self.player(p).library.first() else {
                self.player_mut(p).drew_from_empty = true;
                return;
            };
            self.move_cards(&[id], Zone::Hand);
            self.say(|g| format!("{} draws a card", g.player(p).name));
            self.happen(&Happened::Drawn { player: p }, &Cause { player: Some(p), ..Cause::default() });
        }
    }

    pub(crate) fn sacrifice(&mut self, ids: &[CardId]) {
        let snaps: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        let watchers = self.current_watchers();
        for s in &snaps {
            self.say(|g| format!("{} sacrifices {}", g.player(s.controller).name, s.rules.name));
        }
        self.move_cards(ids, Zone::Graveyard);
        for s in &snaps {
            let cause = Cause { card: Some(Arc::clone(s)), player: Some(s.controller), ..Cause::default() };
            self.notice(&Happened::Sacrificed { card: s, player: s.controller }, &cause, &watchers);
        }
    }

    pub(crate) fn destroy(&mut self, ids: &[CardId]) {
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.has(*id, Kw::Indestructible)).collect();
        for id in &ids {
            self.say(|g| format!("{} is destroyed", g.name(*id)));
        }
        self.move_cards(&ids, Zone::Graveyard);
    }

    pub(crate) fn discard(&mut self, ids: &[CardId]) {
        for id in ids {
            self.say(|g| format!("{} discards {}", g.player(g.card(*id).owner).name, g.name(*id)));
        }
        for o in self.move_cards(ids, Zone::Graveyard) {
            let card = self.snap(o.id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.owner), ..Cause::default() };
            self.happen(&Happened::Discarded { card: &card, player: card.owner }, &cause);
        }
    }

    // --- the stack ---

    /// CR 603.3: the active player's triggers go on the stack first. False if there were none.
    pub(crate) fn stack_triggers(&mut self, io: &mut [Box<dyn Agent + '_>]) -> Result<bool, Stop> {
        if self.pending.is_empty() {
            return Ok(false);
        }
        let mut pending = std::mem::take(&mut self.pending);
        for p in self.alive() {
            let (mut mine, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(|t| t.ctx.you == p);
            pending = rest;
            if mine.len() > 1 {
                let choices =
                    mine.iter().map(|t| Choice::Text(format!("{}: {}", t.ctx.source.rules.name, t.trigger.text)));
                let order =
                    self.ask(io, p, Question::OrderTriggers, None, choices.collect(), mine.len(), mine.len())?;
                mine = order.into_iter().map(|i| mine[i].clone()).collect();
            }
            for t in mine {
                if let Some(steps) = self.choose_steps(io, p, &t.trigger.effect, &t.ctx)? {
                    self.say(|_| format!("{} triggers: {}", t.ctx.source.rules.name, t.trigger.text));
                    let text = t.trigger.text.clone();
                    self.stack.push(StackItem { spell: None, ctx: t.ctx, steps, trigger: Some(t.trigger), text });
                }
            }
        }
        Ok(true)
    }
}
