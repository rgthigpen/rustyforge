//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use forge_cards::{CoreType, TriggerType};

use crate::chars::ability_id;
use crate::decide::{Agent, Question};
use crate::rules::{CounterKind, Deed, Enters, Event, Face, Kw, Op, Phase, Trigger, Use, Zone};
use crate::state::{
    AbilityRef, Batch, CardId, Cause, Chars, Ctx, Game, MoveNote, Moved, Obj, PendingTrigger, PlayerId, Root, Snap,
    StackItem, Target,
};
use crate::triggers::{Flag, Key, Spell, Thing};
use crate::turn::Stop;

/// How cards enter or move, where that is up to the effect moving them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Arrival {
    pub controller: Option<PlayerId>,
    pub tapped: bool,
    pub attach_to: Option<CardId>,
    /// What each of several cards is attached to instead.
    pub hosts: Vec<(CardId, CardId)>,
    /// Where in a library: 0 for the top, 1 for below the top card, ..., -1 for the bottom.
    pub position: i32,
    pub counters: Vec<(CounterKind, i32)>,
    pub how: Option<Moved>,
    /// Whom each of these attacks from the moment it enters.
    pub attacks: Vec<(CardId, Target)>,
    pub exiled_with: Option<Obj>,
    /// Moved from the stack by something that does not stop the spell.
    pub spell_goes_on: bool,
    /// What chose haste when it entered.
    pub haste: Vec<CardId>,
    /// What was chosen for each of several cards.
    pub own_counters: Vec<(CardId, CounterKind, i32)>,
    pub marks: Vec<(CardId, crate::mechanics::Marks)>,
    /// The players that Auras enchant.
    pub enchants: Vec<(CardId, PlayerId)>,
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

/// Damage that was dealt: from what, to what, what that was like, and how much.
type Dealt<'a> = (&'a Arc<Snap>, Target, Option<Arc<Snap>>, i32);

pub(crate) enum Happened<'a> {
    Moved { from: Zone, to: Zone, card: &'a Snap },
    Attacks { card: &'a Snap, alone: bool },
    Blocks { blocker: &'a Snap, attackers: &'a [Arc<Snap>] },
    Blocked { attacker: &'a Snap },
    Phase { phase: Phase, player: PlayerId },
    Cast { card: &'a Snap, player: PlayerId },
    Damage { source: &'a Snap, target: Target, snap: Option<&'a Snap>, combat: bool },
    LifeGained { player: PlayerId },
    Drawn { card: &'a Snap, player: PlayerId, number: i32, first: bool },
    Sacrificed { card: &'a Snap, player: PlayerId },
    Tapped { card: &'a Snap },
    Discarded { card: &'a Snap, player: PlayerId },
    Moves,
    Watched(TriggerType),
    Transformed { card: &'a Snap },
    TurnedUp { card: &'a Snap },
    Unlocked { card: &'a Snap, player: PlayerId, door: Face },
    FullyUnlocked { card: &'a Snap, player: PlayerId },
    Targeted { card: &'a Snap, by: PlayerId },
    Did { deed: Deed, player: PlayerId, cards: &'a [Arc<Snap>], first: bool },
    Used { how: Use, by: &'a Snap, card: &'a Snap },
    Explored { explorer: &'a Snap, found: Option<&'a Snap> },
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
        let mad = |old: &Snap| how.how == Some(Moved::Discarded) && old.rules.madness.is_some();
        let unearthed: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).unearthed).collect();
        let finality = CounterKind::Named("FINALITY".into());
        let dies = |old: &Snap| to == Zone::Graveyard && old.zone == Zone::Battlefield;
        let to = |old: &Snap| {
            if to == Zone::Graveyard && (old.rules.exiled_instead || mad(old))
                // a finality counter sends what would die into exile
                || dies(old) && old.counters(&finality) > 0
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
        if leaving && self.batch.before.is_empty() {
            self.batch.before.clone_from(&field);
        }
        // decided before any of them is there, so they do not count each other
        let mut entries = Vec::new();
        for (id, old) in ids.iter().zip(&before) {
            let elsewhere = || Entering { counters: how.counters.clone(), ..Entering::default() };
            let there = to(old) == Zone::Battlefield;
            entries.push(if there { self.entering(*id, old, &how) } else { elsewhere() });
        }
        let state = |id: &CardId| self.card(*id).rules.triggers.iter().any(|t| t.event == Event::State);
        let watched = self.battlefield.iter().any(state);
        let mut entered_with = Vec::new();
        for ((id, old), entry) in ids.iter().zip(&before).zip(entries) {
            entered_with.push(self.move_one(*id, old, to(old), &how, entry));
            // Java moves one card after another and looks at what is left each time
            if watched && ids.len() > 1 {
                self.refresh();
                self.state_triggers();
            }
        }
        self.enter_attacking(&how.attacks);
        if !how.haste.is_empty() {
            let fast = how.haste.iter().map(|id| self.obj(*id)).collect();
            let haste = crate::rules::AbilityChange::keywords(crate::rules::KwSet::EMPTY.with(Kw::Haste));
            self.alter(fast, vec![crate::layers::What::Abilities(Arc::new(haste))], Vec::new());
        }
        self.refresh();
        let arrived: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).zone == Zone::Battlefield).collect();
        self.note_worlds(&arrived);

        let moved: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        for (old, new) in before.iter().zip(&moved).filter(|(old, _)| old.zone != to(old)) {
            let to = to(old);
            let after = self.snap(new.id);
            self.moves.push(MoveNote { before: Arc::clone(old), after, from: old.zone, to });
        }
        for (old, new) in before.iter().zip(&moved).filter(|(old, _)| old.zone != to(old)) {
            let to = to(old);
            self.batch.moves.push((old.zone, to, Arc::clone(old), *new));
        }
        for (new, counters) in moved.iter().zip(entered_with) {
            let by = self.card(new.id).controller;
            let counters: crate::counters::Puts =
                counters.into_iter().filter(|(_, n)| *n > 0).map(|(kind, n)| (Target::Card(*new), kind, n)).collect();
            for (t, kind, n) in &counters {
                self.counters_added(*t, kind, *n, by);
            }
            if !counters.is_empty() {
                self.counters_together(counters, by);
            }
        }
        for (old, new) in before.iter().zip(&moved) {
            let to = to(old);
            // what left is judged by how it was, everything else by how it is
            let card = if old.zone == Zone::Battlefield { Arc::clone(old) } else { self.snap(new.id) };
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(*new),
                player: Some(card.controller),
                ..Cause::default()
            };
            let event = Happened::Moved { from: old.zone, to, card: &card };
            let creature = card.types().is(forge_cards::CoreType::Creature);
            self.creature_died |= old.zone == Zone::Battlefield && to == Zone::Graveyard && creature;
            self.happen_after(&event, &cause, &field);
            if old.zone == Zone::Battlefield {
                self.watch_leaving(old.obj, *new, to);
            }
            if mad(old) {
                self.offer_madness(new.id);
            }
        }
        moved
    }

    /// Everything that moved since the last time did so together.
    pub(crate) fn moves_event(&mut self) {
        if self.holding_moves > 0 {
            return;
        }
        let batch = std::mem::take(&mut self.batch);
        let ids: Vec<_> = batch.moves.iter().map(|(.., o)| o.id).collect();
        if ids.is_empty() || !self.anything_triggers(&ids, |e| matches!(e, Event::Moves { .. })) {
            return;
        }
        let now = |g: &Self, o: Obj| g.known(o).unwrap_or_else(|| g.snap(o.id));
        let moves = batch.moves.iter().map(|(from, to, old, new)| (*from, *to, Arc::clone(old), now(self, *new)));
        let cause = Cause { moves: moves.collect(), ..Cause::default() };
        self.happen_after(&Happened::Moves, &cause, &batch.before);
    }

    fn anything_triggers(&self, about: &[CardId], on: impl Fn(&Event) -> bool) -> bool {
        self.watchers(about, &[]).iter().any(|s| s.rules.triggers.iter().any(|t| on(&t.event)))
    }

    /// The face that a card will show on the battlefield.
    pub(crate) fn face_entering(&self, id: CardId, how: &Arrival) -> Face {
        let card = self.card(id);
        // a card only keeps showing another face from the stack to the battlefield
        how.face.unwrap_or(if self.night == Some(true) && card.whole.daybound {
            Face::Backside
        } else if card.zone == Zone::Stack {
            card.face
        } else if card.whole.types.has_subtype("Room") {
            Face::EmptyRoom
        } else if card.zone == Zone::Nowhere {
            // a copy of something that shows its back does too
            card.face
        } else {
            Face::Original
        })
    }

    /// How a card enters the battlefield. Decided before any of those that enter together is there, so
    /// they do not count themselves or each other.
    fn entering(&mut self, id: CardId, old: &Arc<Snap>, how: &Arrival) -> Entering {
        let from_stack = old.zone == Zone::Stack;
        self.show_face(id, self.face_entering(id, how));
        let you = how.controller.unwrap_or(if from_stack { old.controller } else { old.owner });
        let arriving = self.rules_on_arrival(id, you);
        let mut out = Entering { tapped: how.tapped, counters: how.counters.clone(), prepared: false };
        let mut ctx = self.ctx_of(Arc::clone(old));
        if !Arc::ptr_eq(&arriving, &old.rules) {
            Arc::make_mut(&mut ctx.source).rules = Arc::clone(&arriving);
        }
        ctx.you = you;
        for e in &arriving.enters {
            match e {
                Enters::Tapped(conditions) => out.tapped |= self.all_hold(conditions, &ctx),
                Enters::Counters(kind, n, conditions) => {
                    if self.all_hold(conditions, &ctx) {
                        out.counters.push((kind.clone(), self.amount(n, &ctx, &[])));
                    }
                }
                // settled before it began to move
                Enters::Riot | Enters::Day | Enters::Tribute(_) | Enters::Devour(..) => {}
                Enters::Prepared => out.prepared = true,
            }
        }
        let own = how.own_counters.iter().filter(|(id, ..)| *id == old.obj.id);
        out.counters.extend(own.map(|(_, kind, n)| (kind.clone(), *n)));
        out
    }

    fn move_one(
        &mut self,
        id: CardId,
        old: &Arc<Snap>,
        to: Zone,
        how: &Arrival,
        Entering { tapped, counters, prepared }: Entering,
    ) -> Vec<(CounterKind, i32)> {
        let owner = old.owner;
        let from_stack = old.zone == Zone::Stack;
        if to != Zone::Battlefield {
            self.show_face(id, how.face.unwrap_or_default());
        }
        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
            self.unprepare(id);
            self.host_left(old.obj);
            let phased = self.cards_in(Zone::PhasedOut);
            for other in self.battlefield.iter().copied().chain(phased).collect::<Vec<_>>() {
                if self.card(other).attached_to == Some(id) {
                    self.detach(other);
                }
            }
        }

        let (time, turn) = (self.tick(), self.turn);
        let card = self.card_mut(id);
        let before = card.last.replace(Arc::clone(old));
        card.stay += 1;
        card.zone = to;
        card.timestamp = time;
        card.world_since = None;
        (card.controller, card.own_controller, card.controlled_since) = (owner, owner, 0);
        card.changes.clear();
        card.altered = false;
        card.rules = Arc::clone(&card.printed);
        card.now = Chars::of(&card.rules);
        (card.tapped, card.settled, card.damage, card.deathtouched) = (false, false, 0, false);
        card.attached_to = None;
        card.damaged_by.clear();
        card.counters.clear();
        card.uses.clear();
        card.used_up.clear();
        card.modes_chosen.clear();
        card.remembered.clear();
        card.chosen = Default::default();
        card.targeted_by.clear();
        card.attacks_this_turn = 0;
        card.taps_this_turn = 0;
        card.monstrous = false;
        card.renowned = false;
        card.counter_times.clear();
        card.detained.clear();
        card.got_counters.clear();
        card.imprinted.clear();
        // Java: `SpellAbilityEffect.handleExiledWith`
        card.exiled_with = how.exiled_with.filter(|_| !card.token);
        card.came_from = Some(old.zone);
        card.how = how.how;
        card.marks = how.marks.iter().find(|(c, _)| *c == id).map(|(_, m)| m.clone()).unwrap_or_default();
        if !(from_stack && to == Zone::Battlefield) {
            // a spell that goes on without its card still knows how it was cast
            if !(from_stack && how.spell_goes_on) {
                (card.x_paid, card.kicked, card.cast) = (0, false, None);
            }
        }
        (card.adventurer, card.transformed) = (None, 0);
        (card.foretold, card.plotted, card.exile_after) = (false, false, false);
        (card.warped, card.unearthed, card.manifested) = (false, false, false);
        (card.must_attack, card.changed_sides) = (None, false);
        card.entered_turn = turn;
        if from_stack && to == Zone::Battlefield {
            // CR 400.7a: what changed the spell changes the permanent that it becomes
            let now = self.obj(id);
            let affected = self.lasting.iter_mut().flat_map(|l| &mut l.affected);
            affected.filter(|o| **o == old.obj).for_each(|o| *o = now);
        }
        let card = self.card_mut(id);
        if to == Zone::Battlefield {
            card.controller = how.controller.unwrap_or(if from_stack { old.controller } else { owner });
            (card.own_controller, card.side) = (card.controller, card.controller);
            if how.controller.is_some_and(|p| p != owner) {
                card.controlled_since = time;
            }
            card.tapped = tapped;
            card.attached_to = how.hosts.iter().find(|(c, _)| *c == id).map(|(_, host)| *host).or(how.attach_to);
        }
        // Java: `Zone.add` leaves out tokens, although they know where they went until they cease to exist
        let copy = self.card(id).prepared_by.is_some() && to == Zone::Exile;
        let ceases = self.card(id).token && !copy && !matches!(to, Zone::Battlefield | Zone::Stack);
        self.ghosts.extend(before);
        if let Some(list) = self.zone_list(owner, to).filter(|_| !ceases) {
            match usize::try_from(how.position) {
                Ok(at) if to == Zone::Library => list.insert(at.min(list.len()), id),
                _ => list.push(id),
            }
        }
        for (kind, n) in &counters {
            self.raise_counters(id, kind, *n);
        }
        if prepared {
            self.prepare(id, self.card(id).controller);
        }
        counters
    }

    /// What was moved only until this leaves the battlefield is on its way back.
    fn host_left(&mut self, host: Obj) {
        let (gone, rest) = std::mem::take(&mut self.until_left).into_iter().partition(|u| u.host == host);
        self.until_left = rest;
        let gone: Vec<crate::state::UntilLeft> = gone;
        self.returning.extend(gone.into_iter().flat_map(|u| u.cards));
    }

    /// Counts a use of an ability that has a limit per turn. False if it was used up, which is
    /// also remembered for what has left.
    fn use_trigger(&mut self, source: Obj, ability: AbilityRef, limit: u32) -> bool {
        let uses = if self.on_battlefield(source) || self.card(source.id).zone == Zone::Command {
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

    /// Everything whose abilities might trigger now, what has left included. Something can have had
    /// an ability `before` that it has lost because of the event.
    fn watchers(&self, about: &[CardId], before: &[Arc<Snap>]) -> Vec<Arc<Snap>> {
        let had = |id: CardId| before.iter().any(|s| s.obj.id == id && !s.rules.triggers.is_empty());
        let works = |id: &&CardId| {
            let c = self.card(**id);
            let here = c.zone == Zone::Battlefield || about.contains(id);
            c.rules.triggers.iter().any(|t| t.works_in(c.zone) && (here || !t.is_about_itself()))
        };
        let mut out: Vec<_> =
            self.battlefield.iter().filter(|id| works(id) || had(**id)).map(|id| self.snap(*id)).collect();
        out.extend(self.departed.iter().cloned());
        for zone in [Zone::Command, Zone::Stack, Zone::Graveyard, Zone::Exile, Zone::Hand, Zone::Library] {
            out.extend(self.cards_in(zone).iter().filter(works).map(|id| self.snap(*id)));
        }
        out
    }

    pub(crate) fn resolved_too_often(&self, trigger: &Trigger, ctx: &Ctx) -> bool {
        let this = ability_id(&trigger.effect);
        let resolved = self.abilities_resolved.iter();
        let times = resolved.filter(|(o, id, p)| *o == ctx.source.obj && *id == this && *p == ctx.you).count();
        trigger.resolves_per_turn.is_some_and(|n| times >= n as usize)
    }

    /// Puts every ability that triggers on this event in line for the stack.
    pub(crate) fn happen(&mut self, happened: &Happened<'_>, cause: &Cause) {
        self.happen_after(happened, cause, &[]);
    }

    /// `before` is the battlefield as abilities that look back in time see it.
    pub(crate) fn happen_after(&mut self, happened: &Happened<'_>, cause: &Cause, before: &[Arc<Snap>]) {
        for now in &self.watchers(&cause.ids(), before) {
            let left = now.zone == Zone::Battlefield && !self.on_battlefield(now.obj);
            let then = before.iter().find(|s| s.obj == now.obj).unwrap_or(now);
            // what it had before counts for abilities that look back, even if it has lost them since
            let triggers = now.rules.triggers.iter().enumerate().filter(|(_, t)| !t.event.looks_back());
            let earlier = then.rules.triggers.iter().enumerate().filter(|(_, t)| t.event.looks_back());
            for (i, trigger) in triggers.chain(earlier) {
                if !trigger.works_in(now.zone) {
                    continue;
                }
                if came_with_them(&trigger.event, now, cause, &self.batch) {
                    continue;
                }
                let source = if trigger.event.looks_back() { then } else { now };
                let mut ctx = self.ctx_of(Arc::clone(source));
                if left && !trigger.event.looks_back() || !self.event_matches(&trigger.event, happened, &ctx) {
                    continue;
                }
                let Some(mut cause) = self.passes(&trigger.tests, cause, &ctx) else { continue };
                ctx.x = cause.x.unwrap_or(ctx.x);
                if let (Event::Did { card: Some(f), .. }, Happened::Did { cards, .. }) = (&trigger.event, happened) {
                    cause.amount = cards.iter().filter(|c| self.matches(f, c, &ctx)).count() as i32;
                }
                ctx.cause = Some(Arc::new(cause));
                ctx.root = Some(Root::Trigger(Arc::clone(trigger)));
                if !self.all_hold(&trigger.conditions, &ctx) {
                    continue;
                }
                if self.resolved_too_often(trigger, &ctx) {
                    continue;
                }
                // triggers that do the same thing share the limit
                let same = source.rules.triggers.iter().position(|t| !t.name.is_empty() && t.name == trigger.name);
                if let Some(limit) = trigger.per_turn
                    && !self.use_trigger(now.obj, AbilityRef::trigger(&source.rules, same.unwrap_or(i)), limit)
                {
                    continue;
                }
                self.pending.push(PendingTrigger { trigger: Arc::clone(trigger), ctx, ask_first: false });
            }
        }
    }

    /// Puts abilities in line whose only trigger is how things are. Java: `TriggerType.Always`.
    pub(crate) fn state_triggers(&mut self) {
        for id in self.battlefield.clone() {
            let rules = Arc::clone(&self.card(id).rules);
            for trigger in rules.triggers.iter().filter(|t| t.event == Event::State) {
                let same = |ctx: &Ctx, t: &Arc<Trigger>| ctx.source.obj.id == id && Arc::ptr_eq(t, trigger);
                let waiting = self.pending.iter().any(|p| same(&p.ctx, &p.trigger))
                    || self.stack.iter().any(|s| s.trigger.as_ref().is_some_and(|t| same(&s.ctx, t)));
                let ctx = self.ctx(id);
                if !waiting
                    && self.passes(&trigger.tests, &Cause::default(), &ctx).is_some()
                    && self.all_hold(&trigger.conditions, &ctx)
                {
                    self.pending.push(PendingTrigger { trigger: Arc::clone(trigger), ctx, ask_first: false });
                }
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
            (Event::Blocks { card: f, attacker: a }, Happened::Blocks { blocker, attackers }) => {
                self.matches(f, blocker, ctx) && attackers.iter().any(|c| card(a, c))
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
            (
                Event::Drawn { card: f, player: by, number: n, first: is_first },
                Happened::Drawn { card: c, player: p, number, first },
            ) => {
                card(f, c)
                    && player(by, *p)
                    && n.is_none_or(|n| n == *number)
                    && is_first.is_none_or(|is_first| is_first == *first)
            }
            (Event::FullyUnlocked { card: f, player: by }, Happened::FullyUnlocked { card: c, player: p })
            | (Event::Sacrificed { card: f, player: by }, Happened::Sacrificed { card: c, player: p })
            | (Event::Discarded { card: f, player: by }, Happened::Discarded { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (Event::TargetedByOpponent, Happened::Targeted { card, by }) => {
                card.obj == ctx.source.obj && *by != ctx.you
            }
            (
                Event::Unlocked { card: f, player: by, door },
                Happened::Unlocked { card: c, player: p, door: opened },
            ) => door.is_none_or(|d| d == *opened && c.obj == ctx.source.obj) && card(f, c) && player(by, *p),
            (
                Event::Did { deed, player: by, card: f, first: is_first },
                Happened::Did { deed: done, player: p, cards, first },
            ) => {
                deed == done
                    && player(by, *p)
                    && (!is_first || *first)
                    && f.as_ref().is_none_or(|f| cards.iter().any(|c| self.matches(f, c, ctx)))
            }
            (Event::Used { how, by: f, card: g }, Happened::Used { how: so, by, card: c }) => {
                how == so && card(f, by) && card(g, c)
            }
            (Event::Explored { explorer: f, found: g }, Happened::Explored { explorer, found }) => {
                card(f, explorer) && g.as_ref().is_none_or(|g| found.is_some_and(|c| self.matches(g, c, ctx)))
            }
            (Event::Moves { .. }, Happened::Moves) => true,
            (Event::Watched(mode), Happened::Watched(now)) => mode == now,
            (Event::Tapped { card: f }, Happened::Tapped { card })
            | (Event::TurnedUp { card: f }, Happened::TurnedUp { card })
            | (Event::Transformed { card: f }, Happened::Transformed { card }) => self.matches(f, card, ctx),
            _ => false,
        }
    }

    // --- events other than moves ---

    pub(crate) fn phase_event(&mut self, phase: Phase) {
        let player = self.active;
        if phase == Phase::EndCombat {
            self.combat_ends();
        }
        if phase == Phase::Upkeep {
            self.tick_suspended();
        }
        self.no_longer_later(phase);
        self.happen(&Happened::Phase { phase, player }, &Cause { player: Some(player), ..Cause::default() });
        self.end_waiting(phase, player);
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        self.casts.push(player);
        if let Some(permanent) = self.card_mut(id).prepared_by.take() {
            self.unprepare(permanent);
        }
        let card = self.snap(id);
        self.cast_this_turn.push(Arc::clone(&card));
        let spell = self.stack.last().map(|item| Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&card)))));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        let cause = Cause { x: Some(card.x_paid), ..cause }.with(Key::SpellAbility, spell);
        self.cascade(id);
        self.happen(&Happened::Cast { card: &card, player }, &cause);
        self.copied_event();
    }

    /// The activated ability on top of the stack was just put there by a player.
    pub(crate) fn activated_event(&mut self) {
        let Some(item) = self.stack.last() else { return };
        // what was sacrificed for it is as it last was
        let card = self.known(item.ctx.source.obj).unwrap_or(Arc::clone(&item.ctx.source));
        let cause = Cause { player: Some(item.ctx.you), x: Some(item.ctx.x), ..Cause::default() }
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&card))))])
            .with(Key::Activator, [Thing::Player(item.ctx.you)])
            .with(Key::Card, [Thing::Card(card)]);
        self.happen_watched(TriggerType::AbilityCast, &cause);
    }

    /// CR 400.7f: an ability of an Aura that triggers when what it enchants leaves finds what the Aura
    /// became in the graveyard. Java: `MagicStack.adjustAuraHost`.
    fn adjust_aura(&self, t: &mut PendingTrigger) {
        let source = &t.ctx.source;
        let o = source.obj;
        let leaves = match &t.trigger.event {
            Event::ZoneChange { from: Some(from), card, .. } => {
                from[..] == [Zone::Battlefield]
                    && card.0.iter().any(|a| a.props.first() == Some(&(false, crate::rules::Prop::HasSourceAttached)))
            }
            _ => false,
        };
        if leaves
            && source.types().has_subtype("Aura")
            && !self.is_current(o)
            && self.card(o.id).zone == Zone::Graveyard
        {
            t.ctx.source = self.snap(o.id);
        }
    }

    /// Whatever is on top of the stack was just cast or copied.
    pub(crate) fn copied_event(&mut self) {
        let Some(item) = self.stack.last() else { return };
        let (Some(id), player) = (item.spell, item.ctx.you) else { return };
        let card = self.snap(id);
        let spell = Spell::of(item, Arc::clone(&card));
        let cause = Cause { player: Some(player), x: Some(card.x_paid), ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(spell))])
            .with(Key::Activator, [Thing::Player(player)]);
        if self.card(id).token {
            self.happen_watched(TriggerType::SpellCopy, &cause);
        }
        self.happen_watched(TriggerType::SpellCastOrCopy, &cause);
    }

    /// Whatever is on top of the stack was just put there.
    pub(crate) fn targets_event(&mut self) {
        self.ward_event();
        let Some(item) = self.stack.last() else { return };
        if let [charm, mode, ..] = &item.steps[..]
            && let Op::Charm { modes, fresh: Some(_), .. } = &charm.effect.op
            && let Some((_, text)) = modes.iter().find(|(e, _)| Arc::ptr_eq(e, &mode.effect))
        {
            let chosen = (ability_id(&charm.effect), text.clone(), self.turn);
            let source = item.ctx.source.obj;
            if self.is_current(source) {
                self.card_mut(source.id).modes_chosen.push(chosen);
            }
        }
        let Some(item) = self.stack.last() else { return };
        let spell = Arc::new(Spell::of(item, self.known(item.ctx.source.obj).unwrap_or(Arc::clone(&item.ctx.source))));
        let mut seen = Vec::new();
        for t in spell.targets.clone() {
            if seen.contains(&t) {
                continue;
            }
            seen.push(t);
            let cause = Cause { player: Some(spell.you), ..Cause::default() }
                .with(Key::SourceSA, [Thing::Spell(Arc::clone(&spell))])
                .with(Key::Source, [Thing::Card(Arc::clone(&spell.source))])
                .with(Key::Target, self.as_thing(t));
            let (mut first, mut valiant) = (false, false);
            if let Target::Card(o) = t {
                let card = self.card_mut(o.id);
                first = card.targeted_by.is_empty();
                valiant = card.controller == spell.you && !card.targeted_by.contains(&spell.you);
                card.targeted_by.push(spell.you);
            }
            let cause = cause.flag(Flag::FirstTime, first).flag(Flag::Valiant, valiant);
            self.happen_watched(TriggerType::BecomesTarget, &cause);
        }
        if !seen.is_empty() {
            let cause = Cause { player: Some(spell.you), ..Cause::default() }
                .with(Key::SourceSA, [Thing::Spell(Arc::clone(&spell))])
                .with(Key::Source, [Thing::Card(Arc::clone(&spell.source))])
                .with(Key::Targets, seen.iter().filter_map(|t| self.as_thing(*t)));
            self.happen_watched(TriggerType::BecomesTargetOnce, &cause);
        }
        if seen.iter().any(|t| self.is_crime(spell.you, *t)) {
            self.player_mut(spell.you).crimes += 1;
            self.player_event(TriggerType::CommitCrime, spell.you, 0, None);
        }
    }

    /// Modes were chosen for the top of the stack.
    pub(crate) fn dilemma_event(&mut self) {
        let Some(item) = self.stack.last() else { return };
        // each chosen mode is a step of its own after the choice
        let chose = matches!(&item.steps[..], [charm, _, ..] if matches!(charm.effect.op, Op::Charm { .. }));
        if chose {
            self.player_event(TriggerType::FacesDilemma, item.ctx.you, 0, None);
        }
    }

    /// Whether targeting this breaks the law. Java: `MagicStack.commitCrimeCheck`.
    fn is_crime(&self, you: PlayerId, t: Target) -> bool {
        match t {
            Target::Player(p) => p != you,
            Target::Card(o) => {
                let c = self.card(o.id);
                c.controller != you && matches!(c.zone, Zone::Battlefield | Zone::Graveyard | Zone::Stack)
            }
        }
    }

    pub(crate) fn tapped_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let taps = &mut self.card_mut(id).taps_this_turn;
        *taps += 1;
        let first = *taps == 1;
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        let cause = cause.flag(Flag::FirstTime, first);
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

    pub(crate) fn attack_event(&mut self, id: CardId, defender: Target, others: &[CardId], first: bool) {
        let card = self.snap(id);
        let player = self.defending_player(defender);
        let others_here: Vec<_> = others.iter().map(|o| Thing::Card(self.snap(*o))).collect();
        let mut attacked: Vec<Target> = Vec::new();
        for a in self.combat.iter().flat_map(|c| &c.attacks) {
            if !attacked.contains(&a.defender) {
                attacked.push(a.defender);
            }
        }
        let cause = Cause {
            card: Some(Arc::clone(&card)),
            target: Some(defender),
            target_snap: self.target_snap(defender),
            defender: player,
            player: Some(card.controller),
            amount: attacked.len() as i32,
            ..Cause::default()
        };
        let cause = cause.with(Key::Attacked, self.as_thing(defender)).with(Key::OtherAttackers, others_here);
        let cause = cause.flag(Flag::FirstTime, first);
        self.happen(&Happened::Attacks { card: &card, alone: others.is_empty() }, &cause);
    }

    /// All attacks together, and then those on each player or planeswalker.
    pub(crate) fn attackers_event(&mut self, attacks: &[(CardId, Target)]) {
        let Some((first, _)) = attacks.first() else { return };
        let player = self.card(*first).controller;
        let mut attacked: Vec<Target> = Vec::new();
        attacks.iter().for_each(|(_, t)| {
            if !attacked.contains(t) {
                attacked.push(*t);
            }
        });
        let by = |g: &Self, of: Option<Target>| -> Vec<Thing> {
            let these = attacks.iter().filter(|(_, t)| of.is_none_or(|of| of == *t));
            these.map(|(id, _)| Thing::Card(g.snap(*id))).collect()
        };
        for t in &attacked {
            let cause = Cause { player: Some(player), ..Cause::default() }
                .with(Key::Attackers, by(self, Some(*t)))
                .with(Key::AttackedTarget, self.as_thing(*t))
                .with(Key::AttackingPlayer, [Thing::Player(player)]);
            self.happen_watched(TriggerType::AttackersDeclaredOneTarget, &cause);
        }
        let cause = Cause { player: Some(player), ..Cause::default() }
            .with(Key::Attackers, by(self, None))
            .with(Key::AttackedTarget, attacked.iter().filter_map(|t| self.as_thing(*t)))
            .with(Key::AttackingPlayer, [Thing::Player(player)]);
        self.happen_watched(TriggerType::AttackersDeclared, &cause);
    }

    pub(crate) fn block_event(&mut self, blocker: CardId, attackers: &[CardId]) {
        let blocker = self.snap(blocker);
        let attackers: Vec<_> = attackers.iter().map(|id| self.snap(*id)).collect();
        let cause = Cause {
            card: Some(Arc::clone(&blocker)),
            target: attackers.first().map(|a| Target::Card(a.obj)),
            target_snap: attackers.first().cloned(),
            more_targets: attackers.iter().skip(1).cloned().collect(),
            ..Cause::default()
        };
        self.happen(&Happened::Blocks { blocker: &blocker, attackers: &attackers }, &cause);
    }

    /// Whom this card, or what it is attached to, is attacking.
    ///
    /// Java: `Combat.getDefendingPlayerRelatedTo`.
    fn defender_of(&self, card: &Snap) -> Option<PlayerId> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let attacker = card.attached_to.unwrap_or(card.obj.id);
        attacks.into_iter().find(|a| a.attacker.id == attacker).and_then(|a| self.defending_player(a.defender))
    }

    pub(crate) fn blocked_event(&mut self, attacker: CardId, defender: Target, blockers: &[CardId]) {
        let attacker = self.snap(attacker);
        let blockers: Vec<_> = blockers.iter().map(|b| self.snap(*b)).collect();
        let cause =
            Cause { card: Some(Arc::clone(&attacker)), defender: self.defending_player(defender), ..Cause::default() }
                .with(Key::Blockers, blockers.iter().cloned().map(Thing::Card));
        self.happen(&Happened::Blocked { attacker: &attacker }, &cause);
        for b in blockers {
            let cause = Cause::default()
                .with(Key::Attacker, [Thing::Card(Arc::clone(&attacker))])
                .with(Key::Blocker, [Thing::Card(b)]);
            self.happen_watched(TriggerType::AttackerBlockedByCreature, &cause);
        }
    }

    pub(crate) fn unblocked_event(&mut self, attacker: CardId, defender: Target) {
        let player = self.defending_player(defender);
        let cause = Cause { defender: player, ..Cause::default() }
            .with(Key::Attacker, [Thing::Card(self.snap(attacker))])
            .with(Key::Defender, self.as_thing(defender))
            .with(Key::DefendingPlayer, player.map(Thing::Player));
        self.happen_watched(TriggerType::AttackerUnblocked, &cause);
    }

    /// An event about one card that a player did something with.
    pub(crate) fn card_event(&mut self, mode: TriggerType, card: Arc<Snap>, player: Option<PlayerId>) {
        let cause = Cause { player, ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::Player, player.map(Thing::Player));
        self.happen_watched(mode, &cause);
    }

    pub(crate) fn player_event(&mut self, mode: TriggerType, player: PlayerId, amount: i32, flag: Option<Flag>) {
        let cause = Cause { player: Some(player), amount, flags: flag.into_iter().collect(), ..Cause::default() }
            .with(Key::Player, [Thing::Player(player)]);
        self.happen_watched(mode, &cause);
    }

    /// The player attacked, or the one whose planeswalker is.
    pub(crate) fn defending_player(&self, defender: Target) -> Option<PlayerId> {
        match defender {
            Target::Player(p) => Some(p),
            Target::Card(o) => self.known(o).map(|s| s.controller),
        }
    }

    fn target_snap(&self, t: Target) -> Option<Arc<Snap>> {
        if let Target::Card(o) = t { self.known(o) } else { None }
    }

    /// Something a player did with cards, after all of it. `n` is what abilities know as the amount.
    pub(crate) fn deed_event(&mut self, deed: Deed, player: PlayerId, cards: &[Arc<Snap>], n: i32) {
        let first = deed != Deed::Surveil || self.player(player).surveilled == 0;
        let cause = Cause { player: Some(player), amount: n, ..Cause::default() };
        self.happen(&Happened::Did { deed, player, cards, first }, &cause);
    }

    pub(crate) fn used_event(&mut self, how: Use, by: &Arc<Snap>, card: &Arc<Snap>) {
        let cause = Cause {
            card: Some(Arc::clone(by)),
            target: Some(Target::Card(card.obj)),
            target_snap: Some(Arc::clone(card)),
            ..Cause::default()
        };
        self.happen(&Happened::Used { how, by, card }, &cause);
    }

    pub(crate) fn explore_event(&mut self, explorer: &Arc<Snap>, found: Option<&Snap>) {
        let cause = Cause { card: Some(Arc::clone(explorer)), player: Some(explorer.controller), ..Cause::default() };
        self.happen(&Happened::Explored { explorer, found }, &cause);
    }

    // --- life, damage and cards ---

    pub(crate) fn gain_life(&mut self, p: PlayerId, n: i32) {
        if n > 0 && !self.player(p).lost {
            let player = self.player_mut(p);
            player.life = player.life.saturating_add(n);
            let first = player.life_gained_this_turn == 0;
            player.life_gained_this_turn = player.life_gained_this_turn.saturating_add(n);
            self.say(|g| format!("{} gains {n} life ({})", g.player(p).name, g.player(p).life));
            let cause = Cause { player: Some(p), amount: n, ..Cause::default() }.flag(Flag::FirstTime, first);
            self.happen(&Happened::LifeGained { player: p }, &cause);
        }
    }

    pub(crate) fn lose_life(&mut self, p: PlayerId, n: i32) {
        if n > 0 {
            let player = self.player_mut(p);
            player.life = player.life.saturating_sub(n);
            self.say(|g| format!("{} loses {n} life ({})", g.player(p).name, g.player(p).life));
            self.life_lost_event(p, n);
            self.deed_event(Deed::LoseLife, p, &[], n);
        }
    }

    fn life_lost_event(&mut self, p: PlayerId, n: i32) {
        let player = self.player_mut(p);
        let first = player.life_lost_this_turn == 0;
        player.life_lost_this_turn = player.life_lost_this_turn.saturating_add(n);
        self.player_event(TriggerType::LifeLost, p, n, first.then_some(Flag::FirstTime));
    }

    /// Deals damage from several sources at once (CR 120.3).
    /// Says what was damaged and by which card, if that happened right away.
    pub(crate) fn deal_damage(&mut self, hits: &[(Arc<Snap>, Target, i32)], combat: bool) -> Vec<(CardId, Target)> {
        if let Some(held) = self.held_damage.as_mut().filter(|_| !combat) {
            held.extend_from_slice(hits);
            return Vec::new();
        }
        let hits = &self.shielded(hits, combat);
        let mut dealt = Vec::new();
        let mut lethal: Vec<(Obj, i32)> = Vec::new();
        self.last_excess.clear();
        let mut lost: Vec<(PlayerId, i32)> = Vec::new();
        // counters come after everything else
        let (mut poison, mut withered) = (Vec::new(), Vec::new());
        for (source, target, n) in hits {
            if *n <= 0 || self.is_prevented(source, *target, combat) {
                continue;
            }
            let snap = match target {
                Target::Player(p) => {
                    if self.player(*p).lost {
                        continue;
                    }
                    // CR 120.3b
                    let infects = source.now.kws.has(Kw::Infect);
                    let mut poisoned = if infects { *n } else { 0 };
                    if !infects {
                        self.player_mut(*p).life -= n;
                        match lost.iter_mut().find(|(q, _)| q == p) {
                            Some((_, total)) => *total += n,
                            None => lost.push((*p, *n)),
                        }
                    }
                    self.player_mut(*p).damaged_this_turn = true;
                    if combat {
                        poisoned += source.rules.toxic();
                    }
                    poison.push((*p, poisoned, source.controller));
                    None
                }
                Target::Card(o) => {
                    // CR 120.1a: nothing else can be dealt damage
                    let types = &self.card(o.id).rules.types;
                    let (creature, walker) = (types.is(CoreType::Creature), types.is(CoreType::Planeswalker));
                    if !self.on_battlefield(*o) || !creature && !walker {
                        continue;
                    }
                    let snap = self.snap(o.id);
                    let wither = source.now.kws.has(Kw::Wither) || source.now.kws.has(Kw::Infect);
                    if lethal.iter().all(|(l, _)| l != o) {
                        lethal.push((*o, self.takes(o.id)));
                    }
                    if creature {
                        if wither {
                            withered.push((o.id, *n, source.controller));
                        }
                        let card = self.card_mut(o.id);
                        card.damage += if wither { 0 } else { *n };
                        card.deathtouched |= source.now.kws.has(Kw::Deathtouch);
                    }
                    self.card_mut(o.id).damaged_by.push(source.obj);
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
            self.damage_this_turn.push((source.obj, *target, *n));
            dealt.push((source, *target, snap, *n));
        }
        for (o, n) in lethal {
            let n = if self.card(o.id).deathtouched { 1 } else { n };
            let total: i32 = dealt.iter().filter(|d| d.1 == Target::Card(o)).map(|d| d.3).sum();
            self.last_excess.push((o, total - n));
        }
        for (i, (source, target, snap, n)) in dealt.iter().enumerate() {
            let cause = Cause {
                card: Some(Arc::clone(source)),
                target: Some(*target),
                target_snap: snap.clone(),
                player: Some(source.controller),
                defender: self.defender_of(source),
                amount: *n,
                combat,
                copies: true,
                ..Cause::default()
            };
            self.happen(&Happened::Damage { source, target: *target, snap: snap.as_deref(), combat }, &cause);
            if let Target::Card(o) = target
                && self.card(o.id).rules.is(CoreType::Planeswalker)
            {
                self.remove_counters(o.id, &CounterKind::Loyalty, *n);
            }
            // lifelink is one gain for everything a source dealt
            let same = |d: &Dealt<'_>| d.0.obj == source.obj;
            if source.now.kws.has(Kw::Lifelink) && !dealt[i + 1..].iter().any(same) {
                let total = dealt.iter().filter(|d| same(d)).map(|d| d.3).sum();
                self.gain_life(source.controller, total);
            }
        }
        for (p, n) in lost {
            self.life_lost_event(p, n);
            self.deed_event(Deed::LoseLife, p, &[], n);
        }
        for (p, n, by) in poison {
            self.add_player_counters(p, &crate::poison::poison(), n, by);
        }
        for (id, n, by) in withered {
            self.add_counters(id, &CounterKind::M1M1, n, by);
        }
        self.damaged_once_events(&dealt, combat);
        dealt.iter().map(|d| (d.0.obj.id, d.1)).collect()
    }

    /// Damage it takes to destroy a permanent. Java: `Card.getExcessDamageValue`.
    pub(crate) fn takes(&self, id: CardId) -> i32 {
        let c = self.card(id);
        let creature = c.rules.is(CoreType::Creature).then(|| {
            let left = (c.now.toughness - c.damage).max(0);
            if c.deathtouched { 0 } else { left }
        });
        let walker = c.rules.is(CoreType::Planeswalker);
        let walker = walker.then(|| self.count_on(Target::Card(self.obj(id)), &CounterKind::Loyalty));
        creature.into_iter().chain(walker).min().unwrap_or(0)
    }

    /// Leaves out damage to permanents with a shield counter, which costs them one.
    fn shielded(&mut self, hits: &[(Arc<Snap>, Target, i32)], combat: bool) -> Vec<(Arc<Snap>, Target, i32)> {
        let shield = CounterKind::Named("SHIELD".into());
        let mut saved: Vec<Target> = Vec::new();
        // what is prevented anyway does not cost a counter: it comes first in Java's list
        for (_, t, _) in hits.iter().filter(|(s, t, n)| *n > 0 && !self.is_prevented(s, *t, combat)).collect::<Vec<_>>()
        {
            if let Target::Card(o) = t
                && self.on_battlefield(*o)
                && !saved.contains(t)
                && self.remove_counters(o.id, &shield, 1) > 0
            {
                saved.push(*t);
            }
        }
        hits.iter().filter(|(_, t, _)| !saved.contains(t)).cloned().collect()
    }

    /// The same damage again, once for each source and once for everything that was damaged.
    fn damaged_once_events(&mut self, dealt: &[Dealt<'_>], combat: bool) {
        let once = |e: &Event| {
            matches!(
                e,
                Event::Watched(TriggerType::DamageDealtOnce | TriggerType::DamageDoneOnce | TriggerType::DamageAll)
            )
        };
        let about = dealt.iter().flat_map(|d| [Some(d.0.obj.id), d.2.as_ref().map(|s| s.obj.id)]).flatten();
        if dealt.is_empty() || !self.anything_triggers(&about.collect::<Vec<_>>(), once) {
            return;
        }
        let thing = |t: &Target, snap: &Option<Arc<Snap>>| match (t, snap) {
            (Target::Player(p), _) => Some(Thing::Player(*p)),
            (Target::Card(_), snap) => snap.clone().map(Thing::Card),
        };
        let mut sources: Vec<&Arc<Snap>> = Vec::new();
        let mut targets: Vec<(Target, &Option<Arc<Snap>>)> = Vec::new();
        for (source, target, snap, _) in dealt {
            if sources.iter().all(|s| s.obj != source.obj) {
                sources.push(source);
            }
            if targets.iter().all(|(t, _)| t != target) {
                targets.push((*target, snap));
            }
        }
        let pairs = dealt.iter().filter_map(|(s, t, snap, n)| Some((Arc::clone(s), thing(t, snap)?, *n)));
        let all = Cause { combat, copies: true, damage: pairs.collect(), ..Cause::default() };
        for source in sources {
            let hit = dealt.iter().filter(|d| d.0.obj == source.obj);
            let hit = hit.filter_map(|(_, t, snap, n)| Some((thing(t, snap)?, *n))).collect();
            let cause = Cause { combat, ..Cause::default() }
                .with(Key::Source, [Thing::Card(Arc::clone(source))])
                .weighted(Key::Targets, hit);
            self.happen_watched(TriggerType::DamageDealtOnce, &cause);
        }
        for (target, snap) in targets {
            let by = dealt.iter().filter(|d| d.1 == target);
            let by: Vec<_> = by.map(|(s, .., n)| (Thing::Card(Arc::clone(s)), *n)).collect();
            let attacker = dealt.iter().find(|d| d.1 == target).map(|d| Thing::Player(d.0.controller));
            let cause = Cause { combat, copies: true, ..Cause::default() }
                .with(Key::Target, thing(&target, snap))
                .with(Key::AttackingPlayer, attacker)
                .weighted(Key::Sources, by);
            self.happen_watched(TriggerType::DamageDoneOnce, &cause);
        }
        self.happen_watched(TriggerType::DamageAll, &all);
    }

    pub(crate) fn draw(&mut self, p: PlayerId, n: i32) -> Vec<Obj> {
        let mut drawn = Vec::new();
        for _ in 0..n {
            let Some(&id) = self.player(p).library.first() else {
                self.player_mut(p).drew_from_empty = true;
                break;
            };
            let before = self.batch.moves.len();
            drawn.extend(self.move_cards(&[id], Zone::Hand));
            // drawing is not one of the moves that effects make together
            self.batch.moves.truncate(before);
            let first = self.phase == Phase::Draw && self.active == p && self.player(p).drawn_in_step == 0;
            let step = i32::from(self.phase == Phase::Draw);
            let player = self.player_mut(p);
            (player.drawn, player.drawn_in_step) = (player.drawn + 1, player.drawn_in_step + step);
            let number = player.drawn;
            self.say(|g| format!("{} draws a card", g.player(p).name));
            let card = self.snap(id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(p), ..Cause::default() };
            if number == 1 {
                self.offer_miracle(id);
            }
            self.happen(&Happened::Drawn { card: &card, player: p, number, first }, &cause);
        }
        drawn
    }

    pub(crate) fn sacrifice(&mut self, ids: &[CardId]) {
        let snaps: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        for s in &snaps {
            self.say(|g| format!("{} sacrifices {}", g.player(s.controller).name, s.rules.name));
        }
        self.move_cards(ids, Zone::Graveyard);
        for s in &snaps {
            self.player_mut(s.controller).sacrificed_this_turn.push(Arc::clone(s));
            let cause = Cause { card: Some(Arc::clone(s)), player: Some(s.controller), ..Cause::default() };
            self.happen(&Happened::Sacrificed { card: s, player: s.controller }, &cause);
        }
    }

    pub(crate) fn destroy(&mut self, ids: &[CardId]) {
        let shield = CounterKind::Named("SHIELD".into());
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.has(*id, Kw::Indestructible)).collect();
        let ids: Vec<_> = ids.into_iter().filter(|id| self.remove_counters(*id, &shield, 1) == 0).collect();
        for id in &ids {
            self.say(|g| format!("{} is destroyed", g.name(*id)));
        }
        self.move_cards(&ids, Zone::Graveyard);
    }

    pub(crate) fn discard(&mut self, ids: &[CardId]) -> Vec<Obj> {
        for id in ids {
            self.say(|g| format!("{} discards {}", g.player(g.card(*id).owner).name, g.name(*id)));
        }
        let mut cards = Vec::new();
        let how = Arrival { how: Some(Moved::Discarded), ..Arrival::default() };
        let gone = self.move_cards_with(ids, Zone::Graveyard, how);
        for o in &gone {
            let card = self.snap(o.id);
            self.player_mut(card.owner).discarded += 1;
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.owner), ..Cause::default() };
            self.happen(&Happened::Discarded { card: &card, player: card.owner }, &cause);
            self.player_mut(card.owner).discarded_this_turn.push(Arc::clone(&card));
            cards.push(card);
        }
        for p in self.alive() {
            let own: Vec<_> = cards.iter().filter(|c| c.owner == p).map(|c| Thing::Card(Arc::clone(c))).collect();
            if !own.is_empty() {
                let amount = own.len() as i32;
                let cause = Cause { player: Some(p), amount, ..Cause::default() }
                    .with(Key::Player, [Thing::Player(p)])
                    .with(Key::Cards, own);
                self.happen_watched(TriggerType::DiscardedAll, &cause);
            }
        }
        gone
    }

    // --- the stack ---

    /// CR 603.3: the active player's triggers go on the stack first. False if there were none.
    pub(crate) fn stack_triggers(&mut self, io: &mut [Box<dyn Agent + '_>]) -> Result<bool, Stop> {
        if self.pending.is_empty() {
            return Ok(false);
        }
        for p in self.alive() {
            // what triggered because of an earlier player's abilities can join in here already
            let pending = std::mem::take(&mut self.pending);
            let (mut mine, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(|t| t.ctx.you == p);
            self.pending = rest;
            // those without a legal target never get there, so they are the first to be left out
            let (able, hopeless): (Vec<_>, Vec<_>) =
                mine.into_iter().partition(|t| self.has_targets(&t.trigger.effect, &t.ctx));
            mine = able;
            for t in hopeless {
                io[usize::from(p.0)].leaves_out(self, t.ctx.source.obj.id, &t.trigger.text);
            }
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
            for mut t in mine {
                self.adjust_aura(&mut t);
                if let Some(steps) = self.choose_steps(io, p, &t.trigger.effect, &t.ctx)? {
                    self.say(|_| format!("{} triggers: {}", t.ctx.source.rules.name, t.trigger.text));
                    let text = t.trigger.text.clone();
                    self.stack.push(StackItem {
                        spell: None,
                        lost_card: false,
                        ctx: t.ctx,
                        steps,
                        trigger: Some(t.trigger),
                        loyalty: false,
                        text,
                    });
                    io[usize::from(p.0)].stacked(self, p);
                    self.targets_event();
                    self.dilemma_event();
                }
            }
        }
        Ok(true)
    }
}

/// Whether a card only got where its trigger works together with the cards the trigger is about.
fn came_with_them(event: &Event, watcher: &Snap, cause: &Cause, batch: &Batch) -> bool {
    let only = |from: &Option<Vec<Zone>>, z| from.as_deref() == Some(&[z]);
    match event {
        Event::ZoneChange { from, .. } if only(from, Zone::Battlefield) && watcher.zone == Zone::Graveyard => {
            batch.moves.iter().any(|(.., new)| *new == watcher.obj)
        }
        Event::Moves { from, .. } if only(from, Zone::Graveyard) && watcher.zone == Zone::Battlefield => {
            cause.moves.iter().any(|(.., new)| new.obj == watcher.obj)
        }
        _ => false,
    }
}
