//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use forge_cards::CoreType;

use crate::decide::Question;
use crate::effects::Io;
use crate::lasting::Until;
use crate::replace::{Attempt, Outcome, What};
use crate::rules::{
    AbilityChange, Alternative, CounterKind, Deed, Enters, Event, Extras, Face, Filter, Kw, Phase, Prop, Use, Zone,
};
use crate::state::{
    CardId, Cause, Chars, Chosen, Ctx, Game, MoveNote, Moved, Obj, PlayerId, Snap, StackItem, Target, UntilLeft,
};
use crate::turn::Stop;

/// How cards enter or move, where that is up to the effect moving them or to replacement effects.
#[derive(Clone, Debug, Default)]
pub struct Arrival {
    pub controller: Option<PlayerId>,
    pub tapped: bool,
    pub attach_to: Option<CardId>,
    /// What each of several cards is attached to instead.
    pub hosts: Vec<(CardId, CardId)>,
    /// Where in a library: 0 for the top, 1 for below the top card, ..., -1 for the bottom.
    pub position: i32,
    /// Counters it enters with.
    pub counters: Vec<(CounterKind, i32)>,
    pub chosen: Box<Chosen>,
    pub how: Option<Moved>,
    /// What moves it, where something asks for that: playing a land, a spell that was cast, or an effect
    /// that makes its owner discard it.
    pub by: Option<(By, PlayerId)>,
    /// The card that let the land be played or the spell be cast.
    pub thanks_to: Option<CardId>,
    pub exiled_with: Option<Obj>,
    /// Whether it makes a copy of its spell as it enters.
    pub prepared: bool,
    /// Set for a spell on its way from the stack to the graveyard: whether it had no legal target.
    pub fizzled: Option<bool>,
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
    /// An effect in the command zone that is about what enters, as long as it stays.
    pub effect: Option<CardId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Land,
    Cast,
    Effect,
}

/// An event as triggered abilities see it.
#[derive(Clone, Debug)]
pub enum Happened {
    Moved {
        from: Zone,
        to: Zone,
        card: Arc<Snap>,
    },
    Attacks {
        card: Arc<Snap>,
        alone: bool,
    },
    Blocks {
        blocker: Arc<Snap>,
        attackers: Vec<Arc<Snap>>,
    },
    Blocked {
        attacker: Arc<Snap>,
    },
    Phase {
        phase: Phase,
        player: PlayerId,
    },
    Cast {
        card: Arc<Snap>,
        player: PlayerId,
    },
    Damage {
        source: Arc<Snap>,
        target: Target,
        snap: Option<Arc<Snap>>,
        combat: bool,
    },
    LifeGained {
        player: PlayerId,
    },
    Drawn {
        card: Arc<Snap>,
        player: PlayerId,
        number: i32,
        first: bool,
    },
    Sacrificed {
        card: Arc<Snap>,
        player: PlayerId,
    },
    Tapped {
        card: Arc<Snap>,
    },
    /// `by` controls the spell or ability that says so, if it is neither a cost nor a rule.
    Discarded {
        card: Arc<Snap>,
        player: PlayerId,
        by: Option<PlayerId>,
    },
    ChangedSides {
        card: Arc<Snap>,
        from: PlayerId,
    },
    Transformed {
        card: Arc<Snap>,
    },
    TurnedUp {
        card: Arc<Snap>,
    },
    Attached {
        what: Arc<Snap>,
        to: Arc<Snap>,
    },
    Unattached {
        what: Arc<Snap>,
        from: Arc<Snap>,
    },
    PhasedIn {
        card: Arc<Snap>,
    },
    Unlocked {
        card: Arc<Snap>,
        player: PlayerId,
        door: Face,
    },
    FullyUnlocked {
        card: Arc<Snap>,
        player: PlayerId,
    },
    Used {
        how: Use,
        by: Arc<Snap>,
        card: Arc<Snap>,
    },
    Targeted {
        card: Arc<Snap>,
        by: PlayerId,
    },
    Did {
        deed: Deed,
        player: PlayerId,
        cards: Vec<Arc<Snap>>,
        first: bool,
    },
    Explored {
        explorer: Arc<Snap>,
        found: Option<Arc<Snap>>,
    },
    /// `attached` was attached to it before that was paid for.
    TappedForMana {
        card: Arc<Snap>,
        player: PlayerId,
        made: u8,
        attached: Vec<CardId>,
    },
    Expended {
        player: PlayerId,
        amount: i32,
    },
    Exerted {
        card: Arc<Snap>,
        player: PlayerId,
    },
    Ridden {
        card: Arc<Snap>,
        saddled: bool,
        by: Vec<Arc<Snap>>,
    },
    Solved {
        card: Arc<Snap>,
        player: PlayerId,
    },
}

impl Happened {
    pub(crate) fn is_entering(&self) -> bool {
        matches!(self, Self::Moved { to: Zone::Battlefield, .. })
    }
}

impl Happened {
    /// The card that `ValidCard` and the like are about.
    fn card(&self) -> Option<CardId> {
        match self {
            Self::Moved { card, .. }
            | Self::Attacks { card, .. }
            | Self::Cast { card, .. }
            | Self::Drawn { card, .. }
            | Self::Sacrificed { card, .. }
            | Self::Tapped { card }
            | Self::ChangedSides { card, .. }
            | Self::Discarded { card, .. } => Some(card.obj.id),
            Self::Damage { source, .. } => Some(source.obj.id),
            _ => None,
        }
    }
}

impl Event {
    /// False if it only triggers on something happening to its own card, and this is about another.
    pub(crate) fn could_be_for(&self, id: CardId, h: &Happened) -> bool {
        let filter = match self {
            Self::ZoneChange { card, .. } | Self::Attacks { card, .. } | Self::Tapped { card } => Some(card),
            Self::SpellCast { card, .. }
            | Self::Drawn { card, .. }
            | Self::Sacrificed { card, .. }
            | Self::Discarded { card, .. }
            | Self::ChangedSides { card, .. }
            | Self::Damage { source: card, .. } => card.as_ref(),
            _ => None,
        };
        let itself = |a: &Alternative| !a.negated && a.props.contains(&(false, Prop::SelfCard));
        let (Some(filter), Some(card)) = (filter, h.card()) else { return true };
        card == id || !filter.0.iter().all(itself)
    }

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
                | (Self::ChangedSides { .. }, Happened::ChangedSides { .. })
                | (Self::TargetedByOpponent, Happened::Targeted { .. })
                | (Self::Transformed { .. }, Happened::Transformed { .. })
                | (Self::TurnedUp { .. }, Happened::TurnedUp { .. })
                | (Self::Attached { .. }, Happened::Attached { .. })
                | (Self::PhasedIn { .. }, Happened::PhasedIn { .. })
                | (Self::Unattached { .. }, Happened::Unattached { .. })
                | (Self::Unlocked { .. }, Happened::Unlocked { .. })
                | (Self::FullyUnlocked { .. }, Happened::FullyUnlocked { .. })
                | (Self::Used { .. }, Happened::Used { .. })
                | (Self::Did { .. }, Happened::Did { .. })
                | (Self::Explored { .. }, Happened::Explored { .. })
                | (Self::TappedForMana { .. }, Happened::TappedForMana { .. })
                | (Self::Expended { .. }, Happened::Expended { .. })
                | (Self::Exerted { .. }, Happened::Exerted { .. })
                | (Self::Ridden(_), Happened::Ridden { .. })
                | (Self::Solved { .. }, Happened::Solved { .. })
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
    pub(crate) moved: Vec<(Arc<Snap>, Obj, Zone)>,
    /// What was resolving when each of them did, as in [`Game::resolving`].
    by: Vec<Option<u64>>,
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
        let fast: Vec<_> = how.haste.iter().filter(|id| ids.contains(id)).map(|id| self.obj(*id)).collect();
        if !fast.is_empty() {
            let haste = crate::rules::AbilityChange::keywords(crate::rules::KwSet::EMPTY.with(Kw::Haste));
            self.alter(fast, vec![crate::layers::What::Abilities(Arc::new(haste))], Vec::new());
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
                self.open_batch = Some(Batch { field: Arc::new(field), there, moved: Vec::new(), by: Vec::new() });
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
        let arrived: Vec<_> =
            batch.moved.iter().filter(|(.., to)| *to == Zone::Battlefield).map(|(_, o, _)| o.id).collect();
        if !arrived.is_empty() {
            self.note_worlds(&arrived);
        }
        let hosts: Vec<_> = arrived.iter().filter_map(|id| Some((*id, self.card(*id).attached_to?))).collect();
        for ((old, new, to), by) in batch.moved.into_iter().zip(batch.by) {
            // what left is judged by how it was, everything else by how it is
            let left = old.zone == Zone::Battlefield;
            let card = if left { Arc::clone(&old) } else { self.snap(new.id) };
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                moved: Some(new),
                player: Some(card.controller),
                by,
                ..Cause::default()
            };
            let creature = card.types().is(forge_cards::CoreType::Creature);
            self.creature_died |= left && to == Zone::Graveyard && creature;
            if old.zone != to {
                let after = self.snap(new.id);
                self.moves.push(MoveNote { before: Arc::clone(&old), after, from: old.zone, to });
            }
            self.happen_later(Happened::Moved { from: old.zone, to, card }, cause, Arc::clone(&batch.field));
            // it went to its owner's side
            if left && old.controller != old.owner {
                let (card, from) = (Arc::clone(&old), old.controller);
                let cause = Cause { card: Some(Arc::clone(&card)), player: Some(from), ..Cause::default() };
                self.happen_later(Happened::ChangedSides { card, from }, cause, Arc::clone(&batch.field));
            }
            if left {
                self.watch_leaving(old.obj, new, to);
            }
            if to == Zone::Exile && old.rules.madness.is_some() && self.card(new.id).how == Some(Moved::Discarded) {
                self.offer_madness(new.id);
            }
        }
        for (id, host) in hosts {
            self.attached_event(id, host);
        }
    }

    /// Whether something keeps this card off the battlefield.
    pub(crate) fn cant_enter(&self, id: CardId, face: Face, how: &Arrival) -> bool {
        let old = self.snap(id);
        let you = how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { old.owner });
        let becomes = Snap { controller: you, zone: Zone::Battlefield, ..Snap::clone(&self.as_face(id, face)) };
        let from = old.zone;
        self.cant_happen(&Attempt {
            what: What::Move { was: old, from, to: Zone::Battlefield, how: how.clone() },
            affected: Target::Card(self.obj(id)),
            card: Some(Arc::new(becomes)),
            outcome: None,
            counting: None,
        })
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

    /// Java: `GameAction.changeZone`.
    fn move_one(&mut self, io: Io<'_, '_>, id: CardId, to: Zone, how: &Arrival) -> Result<(), Stop> {
        if self.card(id).effect_of.is_some() {
            self.end_effect(id);
            return Ok(());
        }
        let card = self.card(id);
        let mad = how.how == Some(Moved::Discarded) && card.rules.madness.is_some();
        let exiled = to == Zone::Graveyard && (card.rules.exiled_instead || mad)
            || card.zone == Zone::Battlefield && card.unearthed;
        let to = if exiled { Zone::Exile } else { to };
        let now = self.snap(id);
        let then = self.open_batch.as_ref().and_then(|b| b.field.iter().find(|s| s.obj == now.obj).cloned());
        let old = then.unwrap_or(now);
        // what counts is the face it will show there
        let face = if to == Zone::Battlefield { Some(self.face_entering(id, how)) } else { None };
        let there = face.map(|face| self.as_face(id, face));
        let spell = there.is_some_and(|s| s.rules.is(CoreType::Instant) || s.rules.is(CoreType::Sorcery));
        // CR 111.8, 304.4, 307.4
        // a copy of a spell that waits in exile can be cast
        if old.token && to != Zone::Stack && !matches!(old.zone, Zone::Battlefield | Zone::Stack | Zone::Nowhere)
            || spell
        {
            return Ok(());
        }
        face.map(|face| self.show_face(id, face));
        let start = self.timestamp;
        let mut how = how.clone();
        let own = std::mem::take(&mut how.own_counters);
        how.counters.extend(own.into_iter().filter(|(c, ..)| *c == id).map(|(_, kind, n)| (kind, n)));
        if old.zone != to {
            let controller = if to == Zone::Battlefield {
                how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { old.owner })
            } else {
                old.owner
            };
            let rules = if to == Zone::Battlefield {
                self.rules_on_arrival(id, controller)
            } else {
                Arc::clone(self.card(id).base())
            };
            how.prepared = to == Zone::Battlefield && rules.enters.contains(&Enters::Prepared);
            if old.zone == Zone::Stack && to == Zone::Battlefield {
                // because of the mana spent on it
                how.counters.append(&mut self.card_mut(id).enters_with);
            }
            let becomes = Snap {
                controller,
                now: Chars::of(&rules),
                rules,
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
                counting: None,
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
        // what it got while it was entering is meant for what it is now
        let new = self.obj(id);
        for l in self.lasting.iter_mut().filter(|l| l.time > start) {
            l.affected.iter_mut().filter(|o| **o == old.obj).for_each(|o| *o = new);
        }
        Ok(())
    }
    /// Puts a card into a zone, where it becomes something new.
    fn put(&mut self, id: CardId, old: &Arc<Snap>, to: Zone, how: Arrival) {
        let (owner, prepared) = (old.owner, how.prepared);
        let from_stack = old.zone == Zone::Stack;
        if to != Zone::Battlefield {
            self.show_face(id, how.face.unwrap_or_default());
        }
        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
            self.departed.push(Arc::clone(old));
            self.unprepare(id);
            self.host_left(old.obj);
            let phased = self.cards_in(Zone::PhasedOut);
            for other in self.battlefield.iter().copied().chain(phased).collect::<Vec<_>>() {
                if self.card(other).attached_to == Some(id) {
                    self.detach(other, Arc::clone(old));
                }
            }
        }

        let host = self.card(id).attached_to.filter(|_| old.zone == Zone::Battlefield).map(|host| self.snap(host));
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
        card.chosen = *how.chosen;
        card.imprinted.clear();
        // Java: `SpellAbilityEffect.handleExiledWith`
        card.exiled_with = how.exiled_with.filter(|_| !card.token);
        card.came_from = Some(old.zone);
        card.how = how.how;
        card.marks = how.marks.iter().find(|(c, _)| *c == id).map(|(_, m)| m.clone()).unwrap_or_default();
        card.cant_be_countered = false;
        card.exerted_by.clear();
        card.enters_with.clear();
        let gains = std::mem::take(&mut card.gains);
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
            let affected = self.lasting.iter_mut().flat_map(|l| &mut l.affected);
            affected.filter(|o| **o == old.obj).for_each(|o| *o = now);
            // CR 607.2q: what was exiled to pay for the spell is exiled with the permanent
            for other in self.cards.iter_mut().filter(|c| c.exiled_with == Some(old.obj)) {
                other.exiled_with = Some(now);
            }
            for (kws, until_end_of_turn) in gains {
                let what = vec![crate::layers::What::Abilities(Arc::new(AbilityChange::keywords(kws)))];
                self.alter(vec![now], what, if until_end_of_turn { vec![Until::EndOfTurn] } else { Vec::new() });
            }
        }
        let card = self.card_mut(id);
        if to == Zone::Battlefield {
            card.controller = how.controller.unwrap_or(if from_stack { old.controller } else { owner });
            (card.own_controller, card.side) = (card.controller, card.controller);
            if how.controller.is_some_and(|p| p != owner) {
                card.controlled_since = time;
            }
            card.tapped = how.tapped;
            card.attached_to = how.hosts.iter().find(|(c, _)| *c == id).map(|(_, host)| *host).or(how.attach_to);
        }
        if let Some(list) = self.zone_list(owner, to) {
            match usize::try_from(how.position) {
                Ok(at) if to == Zone::Library => list.insert(at.min(list.len()), id),
                _ => list.push(id),
            }
        }
        for (kind, n) in how.counters {
            if !self.cant_put_counter(&self.snap(id), &kind) {
                self.put_counters(id, &kind, n);
            }
        }
        if let Some(host) = host {
            self.unattached_event(id, host);
        }
        let new = self.obj(id);
        if let Some(effect) = how.effect.filter(|_| to == Zone::Battlefield) {
            self.card_mut(effect).remembered.push(Target::Card(new));
        }
        if old.zone == Zone::Battlefield {
            self.end(|u| *u == Until::Leaves(old.obj));
        } else if from_stack && to == Zone::Battlefield {
            self.follow_host(old.obj, new);
        }
        if let Some(batch) = &mut self.open_batch {
            batch.moved.push((Arc::clone(old), new, to));
            batch.by.push(self.resolving);
        }
        if prepared {
            self.prepare(id, self.card(id).controller);
        }
    }

    /// What was moved only until this leaves the battlefield is on its way back.
    fn host_left(&mut self, host: Obj) {
        let (gone, rest): (Vec<UntilLeft>, _) =
            std::mem::take(&mut self.until_left).into_iter().partition(|u| u.host == host);
        self.until_left = rest;
        self.returning.extend(gone.into_iter().flat_map(|u| u.cards));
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
            (Event::Blocks { card: f, attacker: a }, Happened::Blocks { blocker, attackers }) => {
                self.matches(f, blocker, ctx) && attackers.iter().any(|c| card(a, c))
            }
            (Event::Blocked { card: f }, Happened::Blocked { attacker }) => self.matches(f, attacker, ctx),
            (Event::Phase { phases, player: f, second_main }, Happened::Phase { phase: now, player }) => {
                phases.contains(now) && (!second_main || self.mains == 2) && self.player_matches(f, *player, ctx)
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
            | (Event::ChangedSides { card: f, from: by }, Happened::ChangedSides { card: c, from: p }) => {
                card(f, c) && player(by, *p)
            }
            (Event::Discarded { card: f, player: who, by }, Happened::Discarded { card: c, player: p, by: says }) => {
                card(f, c) && player(who, *p) && (by.is_none() || says.is_some_and(|p| player(by, p)))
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
                card(f, explorer) && g.as_ref().is_none_or(|g| found.as_ref().is_some_and(|c| self.matches(g, c, ctx)))
            }
            (Event::Attached { what: f, to: host, seen_from_it }, Happened::Attached { what, to }) => {
                card(f, what)
                    && card(host, to)
                    && seen_from_it.as_ref().is_none_or(|f| self.matches(f, to, &self.ctx_of(Arc::clone(what))))
            }
            (Event::PhasedIn { card: f }, Happened::PhasedIn { card: c }) => card(f, c),
            (Event::Unattached { what: f, from: host }, Happened::Unattached { what, from }) => {
                card(f, what) && card(host, from)
            }
            (Event::Tapped { card: f }, Happened::Tapped { card })
            | (Event::TurnedUp { card: f }, Happened::TurnedUp { card })
            | (Event::Transformed { card: f }, Happened::Transformed { card }) => self.matches(f, card, ctx),
            (Event::Expended { player: f, amount: wanted }, Happened::Expended { player: p, amount }) => {
                wanted == amount && player(f, *p)
            }
            (Event::Ridden(r), Happened::Ridden { card, saddled, by }) => {
                self.ridden_matches(r, card, *saddled, by, ctx)
            }
            (Event::Exerted { card: f, player: by }, Happened::Exerted { card: c, player: p })
            | (Event::Solved { card: f, player: by }, Happened::Solved { card: c, player: p }) => {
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
        self.happen(Happened::Phase { phase, player }, Cause { player: Some(player), ..Cause::default() });
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        self.casts.push(player);
        if let Some(permanent) = self.card_mut(id).prepared_by.take() {
            self.unprepare(permanent);
        }
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.cascade(id);
        self.happen(Happened::Cast { card, player }, cause);
    }

    pub(crate) fn tapped_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Tapped { card }, cause);
    }

    /// Java: `Player.addExpentThisTurn`.
    pub(crate) fn expend(&mut self, player: PlayerId, n: i32) {
        for _ in 0..n {
            self.player_mut(player).expended += 1;
            let amount = self.player(player).expended;
            let cause = Cause { player: Some(player), amount, ..Cause::default() };
            self.happen(Happened::Expended { player, amount }, cause);
        }
    }

    pub(crate) fn exert(&mut self, id: CardId, player: PlayerId) {
        self.card_mut(id).exerted_by.push(player);
        let card = self.snap(id);
        self.say(|g| format!("{} exerts {}", g.player(player).name, g.name(id)));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(Happened::Exerted { card, player }, cause);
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
    pub(crate) fn tapped_for_mana(&mut self, io: Io<'_, '_>, ctx: &mut Ctx, made: u8) -> Result<(), Stop> {
        let card = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let cause = self.tapped_for_mana_cause(&card, ctx.you, made);
        let event = Happened::TappedForMana { card, player: ctx.you, made, attached: ctx.attached.clone() };
        for mut t in self.triggers_at_once(&event, &cause) {
            t.ctx.choose = std::mem::take(&mut ctx.choose);
            let after = self.run_now(io, &t.trigger.effect, t.ctx)?;
            ctx.choose = after.choose;
        }
        self.happen(event, cause);
        Ok(())
    }

    pub(crate) fn unlocked_event(&mut self, id: CardId, player: PlayerId, door: Face) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(Happened::Unlocked { card: Arc::clone(&card), player, door }, cause.clone());
        if card.rules.face == Face::Original {
            self.happen(Happened::FullyUnlocked { card, player }, cause);
        }
    }

    pub(crate) fn turned_up_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::TurnedUp { card }, cause);
    }

    pub(crate) fn phased_in_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen_later(Happened::PhasedIn { card }, cause, Arc::default());
    }

    /// Puts an Aura or Equipment on something else. Java: the second half of `Card.attachToEntity`.
    pub(crate) fn set_host(&mut self, id: CardId, host: CardId) {
        if let Some(old) = self.card(id).attached_to {
            self.unattached_event(id, self.snap(old));
        }
        let time = self.tick();
        let card = self.card_mut(id);
        (card.attached_to, card.timestamp) = (Some(host), time);
        self.attached_event(id, host);
    }

    fn attached_event(&mut self, id: CardId, host: CardId) {
        let (what, to) = (self.snap(id), self.snap(host));
        let cause = Cause {
            card: Some(Arc::clone(&what)),
            target: Some(Target::Card(to.obj)),
            target_snap: Some(Arc::clone(&to)),
            player: Some(what.controller),
            ..Cause::default()
        };
        self.happen_later(Happened::Attached { what, to }, cause, Arc::default());
    }

    /// It was attached to this until now, which may have left.
    pub(crate) fn unattached_event(&mut self, id: CardId, from: Arc<Snap>) {
        let what = self.snap(id);
        let cause = Cause {
            card: Some(Arc::clone(&what)),
            target: Some(Target::Card(from.obj)),
            target_snap: Some(Arc::clone(&from)),
            player: Some(what.controller),
            ..Cause::default()
        };
        self.happen_later(Happened::Unattached { what, from }, cause, Arc::default());
    }

    pub(crate) fn changed_sides_event(&mut self, id: CardId, from: PlayerId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(from), ..Cause::default() };
        self.happen(Happened::ChangedSides { card, from }, cause);
    }

    pub(crate) fn transformed_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Transformed { card }, cause);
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
        self.happen(Happened::Attacks { card, alone }, cause);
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
        self.happen(Happened::Blocks { blocker, attackers }, cause);
    }

    /// Whom this card, or what it is attached to, is attacking.
    ///
    /// Java: `Combat.getDefendingPlayerRelatedTo`.
    pub(crate) fn defender_of(&self, card: &Snap) -> Option<PlayerId> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let attacker = card.attached_to.unwrap_or(card.obj.id);
        attacks.into_iter().find(|a| a.attacker.id == attacker).map(|a| a.defender)
    }

    pub(crate) fn blocked_event(&mut self, attacker: CardId, defender: PlayerId) {
        let attacker = self.snap(attacker);
        let cause = Cause { card: Some(Arc::clone(&attacker)), defender: Some(defender), ..Cause::default() };
        self.happen(Happened::Blocked { attacker }, cause);
    }

    /// Something a player did with cards, after all of it. `n` is what abilities know as the amount.
    pub(crate) fn deed_event(&mut self, deed: Deed, player: PlayerId, cards: Vec<Arc<Snap>>, n: i32) {
        let first = deed != Deed::Surveil || self.player(player).surveilled == 0;
        let cause = Cause { player: Some(player), amount: n, ..Cause::default() };
        self.happen(Happened::Did { deed, player, cards, first }, cause);
    }

    pub(crate) fn used_event(&mut self, how: Use, by: &Arc<Snap>, card: &Arc<Snap>) {
        let cause = Cause {
            card: Some(Arc::clone(by)),
            target: Some(Target::Card(card.obj)),
            target_snap: Some(Arc::clone(card)),
            ..Cause::default()
        };
        self.happen(Happened::Used { how, by: Arc::clone(by), card: Arc::clone(card) }, cause);
    }

    pub(crate) fn explore_event(&mut self, explorer: &Arc<Snap>, found: Option<Arc<Snap>>) {
        let cause = Cause { card: Some(Arc::clone(explorer)), player: Some(explorer.controller), ..Cause::default() };
        self.happen(Happened::Explored { explorer: Arc::clone(explorer), found }, cause);
    }

    // --- life, damage and cards ---

    pub(crate) fn gain_life(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        if n <= 0 || self.player(p).lost || self.cant_gain_life(p) {
            return Ok(());
        }
        let mut event = Attempt::about_player(p, What::GainLife(n));
        if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) || event.affected != Target::Player(p) {
            return Ok(());
        }
        let n = event.amount();
        if n > 0 {
            self.player_mut(p).life += n;
            self.say(|g| format!("{} gains {n} life ({})", g.player(p).name, g.player(p).life));
            self.happen(Happened::LifeGained { player: p }, Cause { player: Some(p), amount: n, ..Cause::default() });
        }
        Ok(())
    }

    pub(crate) fn lose_life(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<i32, Stop> {
        self.reduce_life(io, p, n, false)
    }

    /// Java: `Player.loseLife`. Returns how much was lost.
    pub(crate) fn reduce_life(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32, damage: bool) -> Result<i32, Stop> {
        if n <= 0 || self.cant_lose_life(p) {
            return Ok(0);
        }
        let mut event = Attempt::about_player(p, What::LoseLife { amount: n, damage });
        if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) || event.affected != Target::Player(p) {
            return Ok(0);
        }
        let n = event.amount().max(0);
        if n > 0 {
            self.player_mut(p).life -= n;
            self.player_mut(p).life_lost += n;
            self.say(|g| format!("{} loses {n} life ({})", g.player(p).name, g.player(p).life));
            self.deed_event(Deed::LoseLife, p, Vec::new(), n);
        }
        Ok(n)
    }

    pub(crate) fn draw(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<Vec<Obj>, Stop> {
        let mut drawn = Vec::new();
        for _ in 0..n {
            if self.can_draw(p, 1) < 1 {
                break;
            }
            if self.replace(io, &mut Attempt::about_player(p, What::Draw))?.is_some() {
                continue;
            }
            let Some(&id) = self.player(p).library.first() else {
                self.player_mut(p).drew_from_empty = true;
                break;
            };
            drawn.extend(self.move_cards(io, &[id], Zone::Hand)?);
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
            self.happen(Happened::Drawn { card, player: p, number, first }, cause);
        }
        Ok(drawn)
    }

    pub(crate) fn sacrifice(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<(), Stop> {
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.cant_sacrifice(*id)).collect();
        let ids = &ids[..];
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
                counting: None,
            };
            if self.replace(io, &mut event)?.is_none() {
                self.say(|g| format!("{} is destroyed", g.name(id)));
                self.move_one(io, id, Zone::Graveyard, &Arrival::default())?;
            }
        }
        self.close_batch(opened);
        Ok(())
    }

    /// For a cost or because of the rules.
    pub(crate) fn discard(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<Vec<Obj>, Stop> {
        self.discard_by(io, ids, None)
    }

    /// `by` controls the spell or ability that says so.
    pub(crate) fn discard_by(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        by: Option<PlayerId>,
    ) -> Result<Vec<Obj>, Stop> {
        for id in ids {
            self.say(|g| format!("{} discards {}", g.player(g.card(*id).owner).name, g.name(*id)));
        }
        let behind = by.map(|p| (By::Effect, p));
        let how = Arrival { how: Some(Moved::Discarded), by: behind, ..Arrival::default() };
        self.move_cards_with(io, ids, Zone::Graveyard, &how)?;
        for id in ids {
            let card = self.snap(*id);
            self.player_mut(card.owner).discarded += 1;
            let player = card.owner;
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
            self.happen(Happened::Discarded { card, player, by }, cause);
        }
        let cards: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        if let Some(first) = cards.first() {
            let (player, n) = (first.owner, cards.len() as i32);
            self.deed_event(Deed::DiscardAll, player, cards, n);
        }
        Ok(ids.iter().map(|id| self.obj(*id)).collect())
    }

    /// `by` puts counters on a permanent.
    pub(crate) fn add_counters(
        &mut self,
        io: Io<'_, '_>,
        by: PlayerId,
        id: CardId,
        kind: &CounterKind,
        n: i32,
    ) -> Result<(), Stop> {
        self.add_counters_by(io, (by, true), id, kind, n)
    }

    /// The same, where `by` also says whether that is an effect, and not a cost or a special action.
    pub(crate) fn add_counters_by(
        &mut self,
        io: Io<'_, '_>,
        (by, effect): (PlayerId, bool),
        id: CardId,
        kind: &CounterKind,
        n: i32,
    ) -> Result<(), Stop> {
        if n <= 0 || self.cant_put_counter(&self.snap(id), kind) {
            return Ok(());
        }
        let mut event = Attempt {
            what: What::Counters { by, effect, list: vec![(kind.clone(), n)] },
            affected: Target::Card(self.obj(id)),
            card: Some(self.snap(id)),
            outcome: None,
            counting: None,
        };
        if self.replace(io, &mut event)?.is_none_or(|o| o == Outcome::Updated)
            && let What::Counters { list, .. } = event.what
        {
            list.iter().filter(|(_, n)| *n > 0).for_each(|(kind, n)| self.put_counters(id, kind, *n));
        }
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
                    self.show_stacked(io, p);
                    self.targets_event();
                }
            }
        }
        Ok(true)
    }
}
