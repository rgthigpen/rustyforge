//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use crate::decide::{Agent, Question};
use crate::rules::{CounterKind, Enters, Event, Face, Kw, Phase, Zone};
use crate::state::{AbilityRef, CardId, Cause, Ctx, Game, Obj, PendingTrigger, PlayerId, Snap, StackItem, Target};
use crate::turn::Stop;

/// How cards enter or move, where that is up to the effect moving them.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Arrival {
    pub controller: Option<PlayerId>,
    pub tapped: bool,
    pub attach_to: Option<CardId>,
    pub bottom: bool,
    pub discarded: bool,
    /// The face it shows there, if not the usual one.
    pub face: Option<Face>,
}

/// What is decided for a card before it enters the battlefield.
#[derive(Debug, Default)]
struct Entering {
    tapped: bool,
    counters: Vec<(CounterKind, i32)>,
    prepared: bool,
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
    Drawn { card: &'a Snap, player: PlayerId },
    Sacrificed { card: &'a Snap, player: PlayerId },
    Tapped { card: &'a Snap },
    Discarded { card: &'a Snap, player: PlayerId },
    Transformed { card: &'a Snap },
    TurnedUp { card: &'a Snap },
    Unlocked { card: &'a Snap, player: PlayerId, door: Face },
    FullyUnlocked { card: &'a Snap, player: PlayerId },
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
        let before: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        let mad = |old: &Snap| how.discarded && old.rules.madness.is_some();
        let unearthed: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).unearthed).collect();
        let to = |old: &Snap| {
            if to == Zone::Graveyard && (old.rules.exiled_instead || mad(old))
                || old.zone == Zone::Battlefield && unearthed.contains(&old.obj.id)
            {
                Zone::Exile
            } else {
                to
            }
        };

        let leaving = before.iter().any(|s| s.zone == Zone::Battlefield);
        let field: Vec<_> =
            if leaving { self.battlefield.iter().map(|id| self.snap(*id)).collect() } else { Vec::new() };
        self.departed.extend(before.iter().filter(|s| s.zone == Zone::Battlefield).cloned());
        let entering: Vec<_> = ids
            .iter()
            .zip(&before)
            .map(
                |(id, old)| {
                    if to(old) == Zone::Battlefield { self.entering(*id, old, how) } else { Entering::default() }
                },
            )
            .collect();
        for ((id, old), entering) in ids.iter().zip(&before).zip(entering) {
            self.move_one(*id, old, to(old), how, entering);
        }
        self.refresh();

        let moved: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        for (old, new) in before.iter().zip(&moved) {
            // what left is judged by how it was, everything else by how it is
            let card = if old.zone == Zone::Battlefield { Arc::clone(old) } else { self.sized_snap(new.id) };
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(*new),
                player: Some(card.controller),
                ..Cause::default()
            };
            let to = to(old);
            let event = Happened::Moved { from: old.zone, to, card: &card };
            let creature = card.types().is(forge_cards::CoreType::Creature);
            self.creature_died |= old.zone == Zone::Battlefield && to == Zone::Graveyard && creature;
            self.happen_after(&event, &cause, &field);
            if mad(old) {
                self.offer_madness(new.id);
            }
        }
        moved
    }

    /// How a card enters the battlefield. Decided before any of those that enter together is there, so
    /// they do not count themselves or each other.
    fn entering(&mut self, id: CardId, old: &Arc<Snap>, how: Arrival) -> Entering {
        let from_stack = old.zone == Zone::Stack;
        // a card only keeps showing another face from the stack to the battlefield
        let usual = if self.day == Some(false) && self.card(id).whole.daybound {
            Face::Backside
        } else if from_stack {
            self.card(id).face
        } else if self.card(id).whole.types.has_subtype("Room") {
            Face::EmptyRoom
        } else {
            Face::Original
        };
        self.show_face(id, how.face.unwrap_or(usual));
        let arriving = Arc::clone(&self.card(id).printed);
        let mut out = Entering { tapped: how.tapped, ..Entering::default() };
        let mut ctx = self.ctx_of(Arc::clone(old));
        if !Arc::ptr_eq(&arriving, &old.rules) {
            Arc::make_mut(&mut ctx.source).rules = Arc::clone(&arriving);
        }
        ctx.you = how.controller.unwrap_or(if from_stack { old.controller } else { old.owner });
        for e in &arriving.enters {
            match e {
                Enters::Tapped(conditions) => out.tapped |= self.all_hold(conditions, &ctx),
                Enters::Counters(kind, n, conditions) => {
                    if self.all_hold(conditions, &ctx) {
                        out.counters.push((kind.clone(), self.amount(n, &ctx, &[])));
                    }
                }
                Enters::Prepared => out.prepared = true,
            }
        }
        out
    }

    fn move_one(&mut self, id: CardId, old: &Arc<Snap>, to: Zone, how: Arrival, entering: Entering) {
        let owner = old.owner;
        let from_stack = old.zone == Zone::Stack;
        if to != Zone::Battlefield {
            self.show_face(id, how.face.unwrap_or_default());
        }
        let Entering { tapped, counters, prepared } = entering;

        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
            self.unprepare(id);
            for other in self.battlefield.clone() {
                if self.card(other).attached_to == Some(id) {
                    self.detach(other);
                }
            }
        }

        let (time, turn) = (self.tick(), self.turn);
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
            (card.x_paid, card.kicked, card.cast) = (0, false, None);
        }
        (card.adventurer, card.transformed) = (None, 0);
        (card.foretold, card.plotted, card.exile_after) = (false, false, false);
        (card.warped, card.unearthed, card.manifested) = (false, false, false);
        card.must_attack = None;
        card.discarded = how.discarded;
        card.entered_turn = turn;
        if to == Zone::Battlefield {
            card.controller = how.controller.unwrap_or(if from_stack { old.controller } else { owner });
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
        if prepared {
            self.prepare(id, self.card(id).controller);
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

    /// Counts a use of an ability that has a limit per turn. False if it was used up, which is
    /// also remembered for what has left.
    fn use_trigger(&mut self, source: Obj, ability: AbilityRef, limit: u32) -> bool {
        let uses = if self.on_battlefield(source) {
            &mut self.card_mut(source.id).uses
        } else if let Some(gone) = self.departed.iter_mut().find(|s| s.obj == source) {
            &mut Arc::make_mut(gone).uses
        } else {
            return false;
        };
        match uses.iter_mut().find(|(a, _)| *a == ability) {
            Some((_, n)) if *n >= limit => return false,
            Some((_, n)) => *n += 1,
            None => uses.push((ability, 1)),
        }
        true
    }

    /// Everything whose abilities might trigger now, what has left included.
    fn watchers(&self) -> Vec<Arc<Snap>> {
        let here = self.battlefield.iter().filter(|id| !self.card(**id).rules.triggers.is_empty());
        here.map(|id| self.snap(*id)).chain(self.departed.iter().cloned()).collect()
    }

    /// Puts every ability that triggers on this event in line for the stack.
    fn happen(&mut self, happened: &Happened<'_>, cause: &Cause) {
        self.happen_after(happened, cause, &[]);
    }

    /// `before` is the battlefield as abilities that look back in time see it.
    fn happen_after(&mut self, happened: &Happened<'_>, cause: &Cause, before: &[Arc<Snap>]) {
        for now in &self.watchers() {
            let left = !self.on_battlefield(now.obj);
            let then = before.iter().find(|s| s.obj == now.obj).unwrap_or(now);
            for (i, trigger) in now.rules.triggers.iter().enumerate() {
                let source = if trigger.event.looks_back() { then } else { now };
                let mut ctx = self.ctx_of(Arc::clone(source));
                if left && !trigger.event.looks_back() || !self.event_matches(&trigger.event, happened, &ctx) {
                    continue;
                }
                ctx.cause = Some(Arc::new(cause.clone()));
                if !self.all_hold(&trigger.conditions, &ctx) {
                    continue;
                }
                if let Some(limit) = trigger.per_turn
                    && !self.use_trigger(now.obj, AbilityRef::Trigger(i), limit)
                {
                    continue;
                }
                self.pending.push(PendingTrigger { trigger: Arc::clone(trigger), ctx, ask_first: false });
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
            (Event::LifeGained { player: f }, Happened::LifeGained { player: p }) => player(f, *p),
            (Event::Drawn { card: f, player: by }, Happened::Drawn { card: c, player: p })
            | (Event::FullyUnlocked { card: f, player: by }, Happened::FullyUnlocked { card: c, player: p })
            | (Event::Sacrificed { card: f, player: by }, Happened::Sacrificed { card: c, player: p })
            | (Event::Discarded { card: f, player: by }, Happened::Discarded { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (
                Event::Unlocked { card: f, player: by, door },
                Happened::Unlocked { card: c, player: p, door: opened },
            ) => door.is_none_or(|d| d == *opened && c.obj == ctx.source.obj) && card(f, c) && player(by, *p),
            (Event::Tapped { card: f }, Happened::Tapped { card })
            | (Event::TurnedUp { card: f }, Happened::TurnedUp { card })
            | (Event::Transformed { card: f }, Happened::Transformed { card }) => self.matches(f, card, ctx),
            _ => false,
        }
    }

    // --- events other than moves ---

    pub(crate) fn phase_event(&mut self, phase: Phase) {
        let player = self.active;
        if phase == Phase::Upkeep {
            self.tick_suspended();
        }
        self.no_longer_later(phase);
        self.happen(&Happened::Phase { phase, player }, &Cause { player: Some(player), ..Cause::default() });
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        self.cast_this_turn.push(player);
        if let Some(permanent) = self.card_mut(id).prepared_by.take() {
            self.unprepare(permanent);
        }
        let card = self.sized_snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.cascade(id);
        self.happen(&Happened::Cast { card: &card, player }, &cause);
    }

    pub(crate) fn tapped_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(&Happened::Tapped { card: &card }, &cause);
    }

    pub(crate) fn unlocked_event(&mut self, id: CardId, player: PlayerId, door: Face) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(&Happened::Unlocked { card: &card, player, door }, &cause);
        if card.rules.face == Face::Original {
            self.happen(&Happened::FullyUnlocked { card: &card, player }, &cause);
        }
    }

    pub(crate) fn turned_up_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(&Happened::TurnedUp { card: &card }, &cause);
    }

    pub(crate) fn transformed_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(&Happened::Transformed { card: &card }, &cause);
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
            self.player_mut(p).life_lost += n;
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
                    self.player_mut(*p).life_lost += n;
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
        for (i, (source, target, snap, n)) in dealt.iter().enumerate() {
            let cause = Cause {
                card: Some(Arc::clone(source)),
                target: Some(*target),
                target_snap: snap.clone(),
                player: Some(source.controller),
                amount: *n,
                ..Cause::default()
            };
            self.happen(&Happened::Damage { source, target: *target, snap: snap.as_deref(), combat }, &cause);
            // lifelink is one gain for everything a source dealt
            let same = |d: &(&Arc<Snap>, Target, Option<Arc<Snap>>, i32)| d.0.obj == source.obj;
            if source.now.kws.has(Kw::Lifelink) && !dealt[i + 1..].iter().any(same) {
                let total = dealt.iter().filter(|d| same(d)).map(|d| d.3).sum();
                self.gain_life(source.controller, total);
            }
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
            let card = self.snap(id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(p), ..Cause::default() };
            self.player_mut(p).drawn += 1;
            if self.player(p).drawn == 1 {
                self.offer_miracle(id);
            }
            self.happen(&Happened::Drawn { card: &card, player: p }, &cause);
        }
    }

    pub(crate) fn sacrifice(&mut self, ids: &[CardId]) {
        let snaps: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        for s in &snaps {
            self.say(|g| format!("{} sacrifices {}", g.player(s.controller).name, s.rules.name));
        }
        self.move_cards(ids, Zone::Graveyard);
        for s in &snaps {
            let cause = Cause { card: Some(Arc::clone(s)), player: Some(s.controller), ..Cause::default() };
            self.happen(&Happened::Sacrificed { card: s, player: s.controller }, &cause);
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
        let how = Arrival { discarded: true, ..Arrival::default() };
        for o in self.move_cards_with(ids, Zone::Graveyard, how) {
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
            let mut unwanted = Vec::new();
            for (i, t) in mine.iter().enumerate().filter(|(_, t)| t.ask_first) {
                if !self.ask_yes(io, p, Question::Miracle, Some(t.ctx.source.obj.id))? {
                    unwanted.push(i);
                }
            }
            unwanted.into_iter().rev().for_each(|i| drop(mine.remove(i)));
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
