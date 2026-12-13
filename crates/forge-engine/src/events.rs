//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use crate::decide::{Agent, Question};
use crate::layers::{Until, What};
use crate::rules::{AbilityChange, CounterKind, Deed, Enters, Event, Extras, Face, Kw, Phase, Use, Zone};
use crate::state::{
    AbilityRef, CardId, Cause, Chars, Ctx, Game, MoveNote, Moved, Obj, PendingTrigger, PlayerId, Root, Snap, StackItem,
    Target,
};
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
    pub exiled_with: Option<Obj>,
    /// Moved from the stack by something that does not stop the spell.
    pub spell_goes_on: bool,
    /// What chose haste when it entered.
    pub haste: Vec<CardId>,
    /// What enters untapped because that was paid for.
    pub paid_for: Vec<CardId>,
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

pub(crate) enum Happened<'a> {
    Moved {
        from: Zone,
        to: Zone,
        card: &'a Snap,
    },
    Attacks {
        card: &'a Snap,
        alone: bool,
    },
    Blocks {
        blocker: &'a Snap,
        attackers: &'a [Arc<Snap>],
    },
    Blocked {
        attacker: &'a Snap,
    },
    Phase {
        phase: Phase,
        player: PlayerId,
    },
    Cast {
        card: &'a Snap,
        player: PlayerId,
    },
    Damage {
        source: &'a Snap,
        target: Target,
        snap: Option<&'a Snap>,
        combat: bool,
    },
    LifeGained {
        player: PlayerId,
    },
    Drawn {
        card: &'a Snap,
        player: PlayerId,
        number: i32,
        first: bool,
    },
    Sacrificed {
        card: &'a Snap,
        player: PlayerId,
    },
    Tapped {
        card: &'a Snap,
    },
    Discarded {
        card: &'a Snap,
        player: PlayerId,
    },
    Transformed {
        card: &'a Snap,
    },
    TurnedUp {
        card: &'a Snap,
    },
    Unlocked {
        card: &'a Snap,
        player: PlayerId,
        door: Face,
    },
    FullyUnlocked {
        card: &'a Snap,
        player: PlayerId,
    },
    Targeted {
        card: &'a Snap,
        by: PlayerId,
    },
    Did {
        deed: Deed,
        player: PlayerId,
        cards: &'a [Arc<Snap>],
        first: bool,
    },
    Used {
        how: Use,
        by: &'a Snap,
        card: &'a Snap,
    },
    Explored {
        explorer: &'a Snap,
        found: Option<&'a Snap>,
    },
    /// `attached` was attached to it before that was paid for.
    TappedForMana {
        card: &'a Snap,
        player: PlayerId,
        made: u8,
        attached: &'a [CardId],
    },
    Expended {
        player: PlayerId,
        amount: i32,
    },
    Exerted {
        card: &'a Snap,
        player: PlayerId,
    },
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
        // decided before any of them is there, so they do not count each other
        let mut entries = Vec::new();
        for (id, old) in ids.iter().zip(&before) {
            let elsewhere = || Entering { counters: how.counters.clone(), ..Entering::default() };
            let there = to(old) == Zone::Battlefield;
            entries.push(if there { self.entering(*id, old, &how) } else { elsewhere() });
        }
        for ((id, old), entry) in ids.iter().zip(&before).zip(entries) {
            self.move_one(*id, old, to(old), &how, entry);
        }
        if !how.haste.is_empty() {
            let fast = how.haste.iter().map(|id| self.obj(*id)).collect();
            let haste = crate::rules::AbilityChange::keywords(crate::rules::KwSet::EMPTY.with(Kw::Haste));
            self.alter(fast, vec![crate::layers::What::Abilities(Arc::new(haste))], Vec::new());
        }
        self.refresh();
        let arrived: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).zone == Zone::Battlefield).collect();
        self.note_worlds(&arrived);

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
            let to = to(old);
            let event = Happened::Moved { from: old.zone, to, card: &card };
            let creature = card.types().is(forge_cards::CoreType::Creature);
            self.creature_died |= old.zone == Zone::Battlefield && to == Zone::Graveyard && creature;
            if old.zone != to {
                let after = self.snap(new.id);
                self.moves.push(MoveNote { before: Arc::clone(old), after, from: old.zone, to });
            }
            self.happen_after(&event, &cause, &field);
            if old.zone == Zone::Battlefield {
                self.watch_leaving(old.obj, *new, to);
            }
            if to != Zone::Battlefield {
                self.notice_itself(new.id, old.zone, to);
            }
            if mad(old) {
                self.offer_madness(new.id);
            }
        }
        moved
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
                Enters::TappedUnless(_) => out.tapped |= !how.paid_for.contains(&id),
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
        Entering { tapped, mut counters, prepared }: Entering,
    ) {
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
        card.last = Some(Arc::clone(old));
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
        card.counters.clear();
        card.uses.clear();
        card.uses_ever.clear();
        card.remembered.clear();
        card.imprinted.clear();
        // Java: `SpellAbilityEffect.handleExiledWith`
        card.exiled_with = how.exiled_with.filter(|_| !card.token);
        card.came_from = Some(old.zone);
        card.how = how.how;
        card.marks = how.marks.iter().find(|(c, _)| *c == id).map(|(_, m)| m.clone()).unwrap_or_default();
        card.cant_be_countered = false;
        card.exerted_by.clear();
        let gifts = (std::mem::take(&mut card.enters_with), std::mem::take(&mut card.gains));
        // a spell that goes on without its card still knows how it was cast
        if !(from_stack && (to == Zone::Battlefield || how.spell_goes_on)) {
            (card.x_paid, card.extras, card.cast) = (0, Extras::default(), None);
            card.spent = Arc::default();
        }
        (card.adventurer, card.transformed) = (None, 0);
        (card.foretold, card.plotted, card.exile_after) = (false, false, false);
        (card.warped, card.unearthed, card.manifested) = (false, false, false);
        (card.must_attack, card.changed_sides) = (None, false);
        (card.entered_turn, card.new_since_upkeep) = (turn, true);
        if from_stack && to == Zone::Battlefield {
            // CR 400.7a: what changed the spell changes the permanent that it becomes
            let now = self.obj(id);
            // CR 607.2q: what was exiled to pay for the spell is exiled with the permanent
            for other in self.cards.iter_mut().filter(|c| c.exiled_with == Some(old.obj)) {
                other.exiled_with = Some(now);
            }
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
        if let Some(list) = self.zone_list(owner, to) {
            match usize::try_from(how.position) {
                Ok(at) if to == Zone::Library => list.insert(at.min(list.len()), id),
                _ => list.push(id),
            }
        }
        if to == Zone::Battlefield && from_stack {
            counters.extend(gifts.0);
            for (kws, until_end_of_turn) in gifts.1 {
                let affected = vec![self.obj(id)];
                let what = vec![What::Abilities(Arc::new(AbilityChange::keywords(kws)))];
                let until = if until_end_of_turn { vec![Until::EndOfTurn] } else { Vec::new() };
                self.alter(affected, what, until);
            }
        }
        for (kind, n) in counters {
            self.add_counters(id, &kind, n);
        }
        if prepared {
            self.prepare(id, self.card(id).controller);
        }
    }

    /// What was moved only until this leaves the battlefield is on its way back.
    fn host_left(&mut self, host: Obj) {
        let (gone, rest) = std::mem::take(&mut self.until_left).into_iter().partition(|u| u.host == host);
        self.until_left = rest;
        let gone: Vec<crate::state::UntilLeft> = gone;
        self.returning.extend(gone.into_iter().flat_map(|u| u.cards));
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
    fn watchers(&self, before: &[Arc<Snap>]) -> Vec<Arc<Snap>> {
        let had = |id: CardId| before.iter().any(|s| s.obj.id == id && !s.rules.triggers.is_empty());
        let here = self.battlefield.iter().filter(|id| !self.card(**id).rules.triggers.is_empty() || had(**id));
        let command = self.cards_in(Zone::Command).into_iter().map(|id| self.snap(id));
        here.map(|id| self.snap(*id)).chain(command).chain(self.departed.iter().cloned()).collect()
    }

    /// Puts every ability that triggers on this event in line for the stack.
    pub(crate) fn happen(&mut self, happened: &Happened<'_>, cause: &Cause) {
        self.happen_after(happened, cause, &[]);
    }

    /// `before` is the battlefield as abilities that look back in time see it.
    fn happen_after(&mut self, happened: &Happened<'_>, cause: &Cause, before: &[Arc<Snap>]) {
        for now in &self.watchers(before) {
            let left = !self.on_battlefield(now.obj) && now.zone != Zone::Command;
            let then = before.iter().find(|s| s.obj == now.obj).unwrap_or(now);
            // what it had before counts for abilities that look back, even if it has lost them since
            let triggers = now.rules.triggers.iter().enumerate().filter(|(_, t)| !t.event.looks_back());
            let earlier = then.rules.triggers.iter().enumerate().filter(|(_, t)| t.event.looks_back());
            for (i, trigger) in triggers.chain(earlier) {
                let source = if trigger.event.looks_back() { then } else { now };
                let mut ctx = self.ctx_of(Arc::clone(source));
                if left && !trigger.event.looks_back() || !self.event_matches(&trigger.event, happened, &ctx) {
                    continue;
                }
                let mut cause = cause.clone();
                if let (Event::Did { card: Some(f), .. }, Happened::Did { cards, .. }) = (&trigger.event, happened) {
                    cause.amount = cards.iter().filter(|c| self.matches(f, c, &ctx)).count() as i32;
                }
                ctx.cause = Some(Arc::new(cause));
                ctx.root = Some(Root::Trigger(Arc::clone(trigger)));
                if !self.all_hold(&trigger.conditions, &ctx) {
                    continue;
                }
                if let Some(limit) = trigger.per_turn
                    && !self.use_trigger(now.obj, AbilityRef::trigger(&source.rules, i), limit)
                {
                    continue;
                }
                self.pending.push(PendingTrigger { trigger: Arc::clone(trigger), ctx, ask_first: false });
            }
        }
    }

    /// An ability about the card itself going somewhere, wherever from, works in the zone it goes to.
    fn notice_itself(&mut self, id: CardId, from: Zone, to: Zone) {
        let card = self.snap(id);
        for trigger in card.rules.triggers.iter().filter(|t| t.event.follows_card()) {
            let mut ctx = self.ctx_of(Arc::clone(&card));
            ctx.cause = Some(Arc::new(Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(card.obj),
                player: Some(card.owner),
                ..Cause::default()
            }));
            let happened = Happened::Moved { from, to, card: &card };
            if self.event_matches(&trigger.event, &happened, &ctx) && self.all_hold(&trigger.conditions, &ctx) {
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
            (Event::Tapped { card: f }, Happened::Tapped { card })
            | (Event::TurnedUp { card: f }, Happened::TurnedUp { card })
            | (Event::Transformed { card: f }, Happened::Transformed { card }) => self.matches(f, card, ctx),
            (Event::Expended { player: f, amount: wanted }, Happened::Expended { player: p, amount }) => {
                wanted == amount && player(f, *p)
            }
            (Event::Exerted { card: f, player: by }, Happened::Exerted { card: c, player: p }) => {
                card(f, c) && player(by, *p)
            }
            (event, Happened::TappedForMana { card, player, made, attached }) => {
                // also if it is gone, sacrificed for the mana
                if ctx.source.attached_to.is_none() && attached.contains(&ctx.source.obj.id) {
                    let source = Snap { attached_to: Some(card.obj.id), ..Snap::clone(&ctx.source) };
                    let ctx = Ctx { source: Arc::new(source), ..ctx.clone() };
                    return self.tapped_for_mana_matches(event, card, *player, *made, &ctx);
                }
                self.tapped_for_mana_matches(event, card, *player, *made, ctx)
            }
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

    /// Java: `Player.addExpentThisTurn`.
    pub(crate) fn expend(&mut self, player: PlayerId, n: i32) {
        for _ in 0..n {
            self.player_mut(player).expended += 1;
            let amount = self.player(player).expended;
            let cause = Cause { player: Some(player), amount, ..Cause::default() };
            self.happen(&Happened::Expended { player, amount }, &cause);
        }
    }

    pub(crate) fn exert(&mut self, id: CardId, player: PlayerId) {
        self.card_mut(id).exerted_by.push(player);
        let card = self.snap(id);
        self.say(|g| format!("{} exerts {}", g.player(player).name, g.name(id)));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(&Happened::Exerted { card: &card, player }, &cause);
    }

    pub(crate) fn tapped_for_mana_matches(&self, e: &Event, card: &Snap, p: PlayerId, made: u8, ctx: &Ctx) -> bool {
        let Event::TappedForMana { card: f, player, made: wanted } = e else { return false };
        wanted & made != 0
            && f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
            && player.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
    }

    pub(crate) fn tapped_for_mana_cause(&self, card: &Arc<Snap>, player: PlayerId, made: u8) -> Cause {
        Cause { card: Some(Arc::clone(card)), player: Some(player), made, ..Cause::default() }
    }

    /// Something was tapped for mana. What happens at once does so here, such as making more mana.
    pub(crate) fn tapped_for_mana(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        ctx: &mut Ctx,
        made: u8,
    ) -> Result<(), Stop> {
        let attached = std::mem::take(&mut ctx.attached);
        let card = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let cause = self.tapped_for_mana_cause(&card, ctx.you, made);
        let before = self.pending.len();
        let event = Happened::TappedForMana { card: &card, player: ctx.you, made, attached: &attached };
        self.happen(&event, &cause);
        ctx.attached = attached;
        let new = self.pending.split_off(before);
        let (now, later): (Vec<_>, Vec<_>) = new.into_iter().partition(|t| t.trigger.at_once);
        self.pending.extend(later);
        for mut t in now {
            t.ctx.choose = std::mem::take(&mut ctx.choose);
            if let Some(steps) = self.choose_steps(io, t.ctx.you, &t.trigger.effect, &t.ctx)? {
                let text = t.trigger.text.clone();
                let mut item =
                    StackItem { spell: None, lost_card: false, ctx: t.ctx, steps, trigger: Some(t.trigger), text };
                self.run_steps(io, &mut item)?;
                ctx.choose = item.ctx.choose;
            }
        }
        Ok(())
    }

    pub(crate) fn attack_event(&mut self, id: CardId, defender: PlayerId, alone: bool) {
        let card = self.snap(id);
        let mut attacked: Vec<_> = self.combat.iter().flat_map(|c| &c.attacks).map(|a| a.defender).collect();
        attacked.sort_unstable();
        attacked.dedup();
        let cause = Cause {
            card: Some(Arc::clone(&card)),
            target: Some(Target::Player(defender)),
            defender: Some(defender),
            player: Some(card.controller),
            amount: attacked.len() as i32,
            ..Cause::default()
        };
        self.happen(&Happened::Attacks { card: &card, alone }, &cause);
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
        attacks.into_iter().find(|a| a.attacker.id == attacker).map(|a| a.defender)
    }

    pub(crate) fn blocked_event(&mut self, attacker: CardId, defender: PlayerId) {
        let attacker = self.snap(attacker);
        let cause = Cause { card: Some(Arc::clone(&attacker)), defender: Some(defender), ..Cause::default() };
        self.happen(&Happened::Blocked { attacker: &attacker }, &cause);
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
            self.deed_event(Deed::LoseLife, p, &[], n);
        }
    }

    /// Deals damage from several sources at once (CR 120.3).
    pub(crate) fn deal_damage(&mut self, hits: &[(Arc<Snap>, Target, i32)], combat: bool) {
        let mut dealt = Vec::new();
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
                    let mut poisoned = if source.now.kws.has(Kw::Infect) { *n } else { 0 };
                    if poisoned == 0 {
                        self.player_mut(*p).life -= n;
                        self.player_mut(*p).life_lost += n;
                    }
                    if combat {
                        poisoned += source.rules.toxic();
                    }
                    poison.push((*p, poisoned));
                    None
                }
                Target::Card(o) => {
                    // CR 120.1a: nothing else can be dealt damage
                    if !self.on_battlefield(*o) || !self.card(o.id).rules.is(forge_cards::CoreType::Creature) {
                        continue;
                    }
                    let snap = self.snap(o.id);
                    let wither = source.now.kws.has(Kw::Wither) || source.now.kws.has(Kw::Infect);
                    let creature = snap.rules.is(forge_cards::CoreType::Creature);
                    if wither && creature {
                        withered.push((o.id, *n));
                    }
                    let card = self.card_mut(o.id);
                    if !(wither && creature) {
                        card.damage += n;
                    }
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
                defender: self.defender_of(source),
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
        let lost = |p: PlayerId| {
            let on = |d: &&(&Arc<Snap>, Target, Option<Arc<Snap>>, i32)| {
                d.1 == Target::Player(p) && !d.0.now.kws.has(Kw::Infect)
            };
            dealt.iter().filter(on).map(|d| d.3).sum::<i32>()
        };
        let losers: Vec<_> = self.player_ids().map(|p| (p, lost(p))).filter(|(_, n)| *n > 0).collect();
        for (p, n) in losers {
            self.deed_event(Deed::LoseLife, p, &[], n);
        }
        for (p, n) in poison {
            self.add_player_counters(p, &crate::poison::poison(), n);
        }
        for (id, n) in withered {
            self.add_counters(id, &CounterKind::M1M1, n);
        }
    }

    pub(crate) fn draw(&mut self, p: PlayerId, n: i32) -> Vec<Obj> {
        let mut drawn = Vec::new();
        for _ in 0..n {
            let Some(&id) = self.player(p).library.first() else {
                self.player_mut(p).drew_from_empty = true;
                break;
            };
            drawn.extend(self.move_cards(&[id], Zone::Hand));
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

    pub(crate) fn discard(&mut self, ids: &[CardId]) -> Vec<Obj> {
        for id in ids {
            self.say(|g| format!("{} discards {}", g.player(g.card(*id).owner).name, g.name(*id)));
        }
        let how = Arrival { how: Some(Moved::Discarded), ..Arrival::default() };
        let gone = self.move_cards_with(ids, Zone::Graveyard, how);
        for o in &gone {
            let card = self.snap(o.id);
            self.player_mut(card.owner).discarded += 1;
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.owner), ..Cause::default() };
            self.happen(&Happened::Discarded { card: &card, player: card.owner }, &cause);
        }
        let cards: Vec<_> = gone.iter().map(|o| self.snap(o.id)).collect();
        if let Some(first) = cards.first() {
            self.deed_event(Deed::DiscardAll, first.owner, &cards, cards.len() as i32);
        }
        gone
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
            for t in mine {
                if let Some(steps) = self.choose_steps(io, p, &t.trigger.effect, &t.ctx)? {
                    self.say(|_| format!("{} triggers: {}", t.ctx.source.rules.name, t.trigger.text));
                    let text = t.trigger.text.clone();
                    self.stack.push(StackItem {
                        spell: None,
                        lost_card: false,
                        ctx: t.ctx,
                        steps,
                        trigger: Some(t.trigger),
                        text,
                    });
                    io[usize::from(p.0)].stacked(self, p);
                    self.targets_event();
                }
            }
        }
        Ok(true)
    }
}
