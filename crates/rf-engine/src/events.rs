//! Things that happen, and the triggered abilities that notice them.

use std::sync::Arc;

use rf_cards::{CoreType, TriggerType};

use crate::chars::ability_id;
use crate::decide::{Choice, Question, Wanted};
use crate::effects::Io;
use crate::lasting::Until;
use crate::log::Kind;
use crate::quirks::Quirk;
use crate::replace::{Attempt, Doing, Outcome, What};
use crate::rules::{
    AbilityChange, Alternative, CounterKind, Deed, Enters, Event, Extras, Face, Filter, Kw, Op, Phase, Prop, Trigger,
    Use, Zone,
};
use crate::state::{
    CardId, Cause, Chars, Chosen, Ctx, Game, MoveNote, Moved, Obj, PendingTrigger, PlayerId, Snap, StackItem, Step,
    Target, UntilLeft,
};
use crate::turn::Stop;
use crate::watched::{Flag, Key, Spell, Thing};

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
    /// Who puts them on it, if not whoever controls it then. Java: `WithCountersPlacer$`.
    pub counters_by: Option<PlayerId>,
    pub chosen: Box<Chosen>,
    pub how: Option<Moved>,
    /// What moves it, where something asks for that: playing a land, a spell that was cast, or an effect
    /// that makes its owner discard it.
    pub by: Option<(By, PlayerId)>,
    /// The card that let the land be played or the spell be cast.
    pub thanks_to: Option<CardId>,
    pub exiled_with: Option<Obj>,
    pub exiled_by: Option<PlayerId>,
    /// Whether it makes a copy of its spell as it enters.
    pub prepared: bool,
    /// Set for a spell on its way from the stack to the graveyard: whether it had no legal target.
    pub fizzled: Option<bool>,
    /// A spell leaves the stack, and not just its card. Java: `AbilityKey.StackSa`.
    pub with_spell: bool,
    /// Moved from the stack by something that does not stop the spell.
    pub spell_goes_on: bool,
    /// What was found by searching a library.
    pub found: Vec<CardId>,
    /// What was chosen for each of several cards.
    pub own_counters: Vec<(CardId, CounterKind, i32)>,
    pub marks: Vec<(CardId, crate::mechanics::Marks)>,
    /// The players that Auras enchant.
    pub enchants: Vec<(CardId, PlayerId)>,
    /// The face it shows there, if not the usual one.
    pub face: Option<Face>,
    /// What enters attacking, if it is a creature once it is there.
    pub attacks: Vec<(CardId, Joins)>,
    /// An effect in the command zone that is about what enters, as long as it stays.
    pub effect: Option<CardId>,
}

/// How it is settled whom something attacks that enters attacking.
#[derive(Clone, Debug)]
pub enum Joins {
    /// A player chooses for this card, out of these or of all who can be attacked.
    Choose { by: PlayerId, source: CardId, whom: Option<Vec<Target>> },
    /// Whom the creature attacked that was returned for it.
    Instead(Target),
    /// The same, and nobody asks whether it is a creature.
    Ninja(Target),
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
        /// As it was, if it left the battlefield.
        card: Arc<Snap>,
        /// How the card is where it went.
        after: Arc<Snap>,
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
        /// Whether it can be shown, if it was drawn while paying for something: not yet, and then once that is
        /// done. Java: `AbilityKey.CanReveal`.
        can_reveal: Option<bool>,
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
        by: PlayerId,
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
    Plotted {
        card: Arc<Snap>,
    },
    Mutated {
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
    ManaAdded {
        card: Arc<Snap>,
        player: PlayerId,
        made: u8,
        by_mana_ability: bool,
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
    /// Cards that one effect moved, all together.
    Moves,
    /// Described by its [`Cause`] alone. See [`crate::watched`].
    Watched(TriggerType),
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
                | (Self::Plotted { .. }, Happened::Plotted { .. })
                | (Self::Mutated { .. }, Happened::Mutated { .. })
                | (Self::Unlocked { .. }, Happened::Unlocked { .. })
                | (Self::FullyUnlocked { .. }, Happened::FullyUnlocked { .. })
                | (Self::Used { .. }, Happened::Used { .. })
                | (Self::Did { .. }, Happened::Did { .. })
                | (Self::Explored { .. }, Happened::Explored { .. })
                | (Self::TappedForMana { .. }, Happened::TappedForMana { .. })
                | (Self::ManaAdded { .. }, Happened::ManaAdded { .. })
                | (Self::Expended { .. }, Happened::Expended { .. })
                | (Self::Exerted { .. }, Happened::Exerted { .. })
                | (Self::Ridden(_), Happened::Ridden { .. })
                | (Self::Solved { .. }, Happened::Solved { .. })
                | (Self::Moves { .. }, Happened::Moves)
        ) || matches!((self, h), (Self::Watched(mode), Happened::Watched(now)) if mode == now)
    }
}

/// Cards that move at the same time.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    /// The battlefield before, if anything leaves it.
    pub field: Arc<Vec<Arc<Snap>>>,
    /// What was there, in any case.
    pub there: Vec<Obj>,
    /// What could trigger on it then.
    able: Vec<(Obj, Arc<crate::rules::CardRules>)>,
    /// What each card was, what it has become, and where.
    pub(crate) moved: Vec<(Arc<Snap>, Obj, Zone)>,
    /// What was resolving when each of them did, as in [`Game::resolving`].
    by: Vec<Option<u64>>,
    /// The counters that something entered with.
    pub(crate) entered_with: Vec<EnteredWith>,
}

/// Counters a card entered with, and who put them on it if not its controller.
type EnteredWith = (Obj, Vec<(CounterKind, i32)>, Option<PlayerId>);

/// Cards that moved because of one effect, for abilities that only look at it as a whole. Java:
/// `CardZoneTable`.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub moves: Vec<(Zone, Zone, Arc<Snap>, Obj)>,
    /// The battlefield before the first of them left it.
    pub before: Arc<Vec<Arc<Snap>>>,
    /// What was on the battlefield before any of them moved.
    pub there: Vec<Obj>,
    /// A land was played.
    pub land_play: bool,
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
        // Java: `SimultaneousETB`
        let entering = if to == Zone::Battlefield { ids.to_vec() } else { Vec::new() };
        let before_them = std::mem::replace(&mut self.entering, entering);
        let crowd = self.crowd_starts();
        let moved = (|| {
            for id in ids {
                self.move_one(io, *id, to, how)?;
                self.moved_in_crowd(*id);
                self.look_between(ids.len());
            }
            Ok(())
        })();
        self.crowd_ends(crowd);
        moved?;
        self.entering = before_them;
        self.enter_attacking(io, &how.attacks)?;
        self.close_batch(opened);
        Ok(before.iter().filter(|o| !self.is_current(**o)).map(|o| self.obj(o.id)).collect())
    }

    /// Java moves one card after another, and abilities whose only trigger is how things are look at what
    /// is left each time.
    fn look_between(&mut self, moving: usize) {
        let state = |id: &CardId| self.card(*id).rules.triggers.iter().any(|t| t.event == Event::State);
        if moving > 1 && !self.settling && self.battlefield.iter().any(state) {
            self.refresh();
            self.state_triggers();
        }
    }

    /// From now on everything moves at the same time, until [`Game::close_batch`]. What replacement
    /// effects move instead belongs to it too. False if that was already so.
    pub(crate) fn open_batch(&mut self, ids: &[CardId]) -> bool {
        let leaving = ids.iter().any(|id| self.card(*id).zone == Zone::Battlefield);
        // one look at the battlefield: a crowd that dies together is not looked at again for each of them
        let field =
            if leaving { self.at_rest(|g| g.battlefield.iter().map(|id| g.snap(*id)).collect()) } else { Vec::new() };
        match &mut self.open_batch {
            Some(open) => {
                if open.field.is_empty() && leaving {
                    open.field = Arc::new(field);
                }
                false
            }
            None => {
                let there = self.battlefield.iter().map(|id| self.obj(*id)).collect();
                self.open_batch = Some(Batch {
                    field: Arc::new(field),
                    there,
                    able: self.able_to_trigger(),
                    moved: Vec::new(),
                    by: Vec::new(),
                    entered_with: Vec::new(),
                });
                true
            }
        }
    }
    /// Everything has moved, and abilities can trigger on it.
    pub(crate) fn close_batch(&mut self, opened: bool) {
        if !opened {
            return;
        }
        let Some(mut batch) = self.open_batch.take() else { return };
        if batch.moved.is_empty() {
            return;
        }
        let able = std::mem::take(&mut batch.able);
        self.refresh();
        let arrived: Vec<_> =
            batch.moved.iter().filter(|(.., to)| *to == Zone::Battlefield).map(|(_, o, _)| o.id).collect();
        if !arrived.is_empty() {
            self.note_worlds(&arrived);
        }
        let hosts: Vec<_> = arrived.iter().filter_map(|id| Some((*id, self.card(*id).attached_to?))).collect();
        if self.table.before.is_empty() {
            self.table.before = Arc::clone(&batch.field);
        }
        if self.table.moves.is_empty() {
            self.table.there.clone_from(&batch.there);
        }
        for (old, new, to) in batch.moved.iter().filter(|(old, _, to)| old.zone != *to) {
            self.table.moves.push((old.zone, *to, Arc::clone(old), *new));
        }
        for (new, counters, placer) in batch.entered_with {
            let by = placer.unwrap_or(self.card(new.id).controller);
            let counters: crate::counters::Puts =
                counters.into_iter().map(|(kind, n)| (Target::Card(new), kind, n)).collect();
            for (t, kind, n) in &counters {
                self.counters_added(*t, kind, *n, by);
            }
            if !counters.is_empty() {
                self.counters_together(counters, by);
            }
        }
        let effects =
            batch.moved.iter().zip(&batch.by).filter(|((.., to), by)| *to == Zone::Battlefield && by.is_some());
        let newcomers = Arc::new(effects.map(|((_, new, _), _)| *new).collect::<Vec<_>>());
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
            }
            .with(Key::Cause, self.doing());
            let now = self.card(new.id).how;
            let cause = cause
                .flag(Flag::Resolved, now == Some(Moved::Resolved))
                .flag(Flag::Fizzled, now == Some(Moved::Fizzled));
            let creature = card.types().is(rf_cards::CoreType::Creature);
            self.creature_died |= left && to == Zone::Graveyard && creature;
            let after = self.snap(new.id);
            if old.zone != to {
                let after = Arc::clone(&after);
                self.moves.push(MoveNote { before: Arc::clone(&old), after, from: old.zone, to });
            }
            let created = old.zone == Zone::Nowhere && to == Zone::Battlefield && card.token;
            let token = created.then(|| Arc::clone(&card));
            let event = Happened::Moved { from: old.zone, to, card, after };
            self.happen_together(event, cause, Arc::clone(&batch.field), Arc::clone(&newcomers));
            if let Some(token) = token {
                let creator = token.owner;
                self.card_event(TriggerType::TokenCreated, token, Some(creator));
            }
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
        self.note_lost_triggers(able);
    }

    /// Whether something keeps this card off the battlefield.
    pub(crate) fn cant_enter(&self, id: CardId, face: Face, how: &Arrival) -> bool {
        let old = self.snap(id);
        let you = how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { old.owner });
        let becomes = Snap { controller: you, zone: Zone::Battlefield, ..Snap::clone(&self.as_face(id, face)) };
        let from = old.zone;
        self.cant_happen(&Attempt {
            what: What::Move { was: old, from, to: Zone::Battlefield, how: Box::new(how.clone()) },
            affected: Target::Card(self.obj(id)),
            card: Some(Arc::new(becomes)),
            outcome: None,
            counting: None,
        })
    }

    /// The face that a card will show on the battlefield.
    pub(crate) fn face_entering(&self, id: CardId, how: &Arrival) -> Face {
        let card = self.card(id);
        // a card only keeps showing another face from the stack to the battlefield, or if it was exiled face
        // down and nothing has turned it over
        how.face.unwrap_or(if card.zone == Zone::Exile && card.face.is_down() {
            card.face
        } else if self.night == Some(true) && card.whole.daybound {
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
        let to = if self.to_junkyard(id, to) { Zone::Junkyard } else { to };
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
        let (waiting, later) = (self.pending.len(), self.delayed.len());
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
                // it is turned to its front first, and only then something can happen to it instead. Java:
                // `GameAction.changeZone` sets the original state before it runs the replacement effects
                let card = self.card(id);
                let turned = to != Zone::Stack && !matches!(card.face, Face::Original | Face::PreparedSpell);
                Arc::clone(if turned { card.original() } else { card.base() })
            };
            how.prepared = to == Zone::Battlefield && rules.enters.contains(&Enters::Prepared);
            // what was chosen to cast it stays chosen. Java: `GameAction.changeZone` moves the card itself there,
            // and a copy of it, which forgets that, to every other place
            if to == Zone::Battlefield && *how.chosen == Default::default() {
                *how.chosen = self.card(id).chosen.clone();
            }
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
                what: What::Move { was: Arc::clone(&old), from: old.zone, to, how: Box::new(how) },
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
            how = *changed;
        }
        // a copy of something prepared has a spell to copy only once it is that
        let copies = |l: &crate::layers::Lasting| l.what.iter().any(|w| matches!(w, crate::layers::What::Copy(..)));
        let is_copy = self.lasting.iter().any(|l| l.time > start && l.affected.contains(&old.obj) && copies(l));
        let prepared = is_copy && std::mem::take(&mut how.prepared);
        if old.zone == Zone::Battlefield && to == Zone::Graveyard && self.card(id).merged.len() > 1 {
            let order = io[usize::from(old.owner.0)].zone_order(self, old.owner, &self.card(id).merged, to);
            if let Some(order) = order {
                self.card_mut(id).merged = order;
            }
        }
        let fell = old.zone == Zone::Battlefield
            && old.types().has_subtype("Aura")
            && old.attached_to.is_some_and(|h| self.card(h).zone == Zone::Battlefield && !self.can_attach(id, h, true));
        // CR 123.5c: the owner says which of its cards keeps the stickers
        let parts = self.card(id).merged.clone();
        let mut keeper = id;
        let stays = old.zone == Zone::Battlefield && matches!(to, Zone::Graveyard | Zone::Exile | Zone::Command);
        if stays && parts.len() > 1 && !self.card(id).stickers.is_empty() {
            let choices = parts.iter().copied().map(Choice::Card).collect();
            let question = Question::Choose(Wanted::Objects);
            keeper = self.ask_cards(io, old.owner, question, None, choices, 1, 1)?.first().copied().unwrap_or(id);
        }
        self.put(id, &old, to, how);
        if keeper != id {
            let stickers = std::mem::take(&mut self.card_mut(id).stickers);
            self.card_mut(keeper).stickers.extend(stickers);
        }
        if fell {
            // Java takes it off first, and only what saw it leave still knows what it was attached to
            self.card_mut(id).last = Some(Arc::new(Snap { attached_to: None, ..Snap::clone(&old) }));
        }
        // what it got while it was entering is meant for what it is now, and what enters the battlefield keeps
        // everything: it stays the same object in Java (`GameAction.changeZone`)
        let new = self.obj(id);
        for l in self.lasting.iter_mut().filter(|l| l.time > start || to == Zone::Battlefield) {
            l.affected.iter_mut().filter(|o| **o == old.obj).for_each(|o| *o = new);
        }
        // and "when you do" belongs to what it is now, too
        if to == Zone::Battlefield && (self.pending.len() > waiting || self.delayed.len() > later) {
            let now = self.snap(id);
            let pending = self.pending.iter_mut().skip(waiting).map(|t| &mut t.ctx);
            let delayed = self.delayed.iter_mut().skip(later).map(|d| &mut d.from);
            for ctx in pending.chain(delayed).filter(|ctx| ctx.source.obj == old.obj) {
                ctx.source = Arc::clone(&now);
            }
        }
        if prepared {
            self.refresh();
            self.prepare(id, self.card(id).controller);
        }
        Ok(())
    }
    /// Puts a card into a zone, where it becomes something new.
    pub(crate) fn put(&mut self, id: CardId, old: &Arc<Snap>, to: Zone, how: Arrival) {
        let (owner, prepared) = (old.owner, how.prepared);
        let from_stack = old.zone == Zone::Stack;
        if to != Zone::Battlefield {
            // what is cast is turned up first
            if to != Zone::Stack {
                self.lose_itself(id);
            }
            self.show_face(id, how.face.unwrap_or_default());
            self.card_mut(id).look_as_usual();
        }
        if let Some(list) = self.zone_list(owner, old.zone) {
            list.retain(|c| *c != id);
        }
        if old.zone == Zone::Battlefield {
            self.departed.push(Arc::clone(old));
            self.unprepare(id);
            self.host_left(old.obj);
            self.twins_left(id);
        }
        if matches!(old.zone, Zone::Battlefield | Zone::Graveyard) {
            let phased = self.cards_in(Zone::PhasedOut);
            for other in self.battlefield.iter().copied().chain(phased).collect::<Vec<_>>() {
                if self.card(other).attached_to == Some(id) {
                    self.detach(other, Arc::clone(old));
                }
            }
        }

        let host = self.card(id).attached_to.filter(|_| old.zone == Zone::Battlefield).map(|host| self.snap(host));
        let (time, turn) = (self.tick(), self.turn);
        let hidden = matches!(to, Zone::Hand | Zone::Library | Zone::Nowhere);
        let kept = if hidden || old.counters.is_empty() || !self.is_odd(Quirk::CountersRemain, Some(old), None) {
            Vec::new()
        } else {
            old.counters.clone()
        };
        let card = self.card_mut(id);
        let before = card.last.replace(Arc::clone(old));
        card.stay += 1;
        card.known = crate::knowledge::after_move(card.known, old.zone, to, owner);
        card.zone = to;
        card.timestamp = time;
        card.world_since = None;
        card.just_moved = card.commander;
        (card.controller, card.own_controller, card.controlled_since) = (owner, owner, 0);
        card.changes.clear();
        card.altered = false;
        // CR 123.5
        let hidden =
            [Zone::Library, Zone::Hand, Zone::AttractionDeck, Zone::ContraptionDeck, Zone::PlanarDeck, Zone::Sideboard];
        if hidden.contains(&to) || to == Zone::Nowhere {
            card.stickers.clear();
        }
        card.rules = Arc::clone(&card.printed);
        card.now = Chars::of(&card.rules);
        (card.tapped, card.settled, card.damage, card.deathtouched) = (false, false, 0, false);
        card.attached_to = None;
        card.damaged_by.clear();
        card.counters = kept;
        card.uses.clear();
        card.modes_chosen.clear();
        card.combat_modes = Default::default();
        (card.fought_since, card.enlisted) = (Default::default(), false);
        card.uses_ever.clear();
        // what it remembers and has imprinted goes along. Java: `CardCopyService.copyCard`
        card.chosen = *how.chosen;
        card.targeted_by.clear();
        (card.attacks_this_turn, card.taps_this_turn) = (0, 0);
        card.attacked_last_turn_of.clear();
        (card.monstrous, card.renowned) = (false, false);
        card.counter_times.clear();
        card.detained.clear();
        card.got_counters.clear();
        // Java: `SpellAbilityEffect.handleExiledWith`
        card.exiled_with = how.exiled_with.filter(|_| !card.token);
        card.exiled_by = how.exiled_by.filter(|_| to == Zone::Exile && !card.token);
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
            (card.convoked, card.delved, card.compleated) = (Vec::new(), Vec::new(), 0);
        }
        (card.adventurer, card.transformed) = (None, 0);
        card.parts.clear();
        (card.foretold, card.plotted, card.exile_after) = (false, false, false);
        (card.warped, card.unearthed, card.manifested) = (false, false, false);
        card.seen_by.clear();
        (card.haunting, card.encoded_on) = (None, None);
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
            card.entered_under = card.controller;
            if how.controller.is_some_and(|p| p != owner) {
                card.controlled_since = time;
            }
            card.tapped = how.tapped;
            card.attached_to = how.hosts.iter().find(|(c, _)| *c == id).map(|(_, host)| *host).or(how.attach_to);
        }
        self.ghosts.extend(before);
        let land = how.by.is_some_and(|(by, _)| by == By::Land);
        self.said_move(id, old, to, how.how, land);
        let parts = if old.zone == Zone::Battlefield { self.come_apart(id, to) } else { vec![id] };
        for part in parts {
            // Java: `Zone.add` leaves out tokens, although they know where they went until they cease to exist
            let card = self.card(part);
            let (copy, planar) = (card.prepared_by.is_some() && to == Zone::Exile, card.rules.is_planar());
            if card.token && !copy && !matches!(to, Zone::Battlefield | Zone::Stack) {
                continue;
            }
            let owner = card.owner;
            let place = (to == Zone::Command).then(|| self.command_place(part)).flatten();
            if let Some(list) = self.zone_list(owner, to) {
                match usize::try_from(how.position) {
                    Ok(at) if matches!(to, Zone::Library | Zone::PlanarDeck) => list.insert(at.min(list.len()), part),
                    _ if place.is_some() => list.insert(place.unwrap_or_default(), part),
                    // commanders come before everything else there
                    _ if to == Zone::Command && !planar => list.insert(0, part),
                    _ => list.push(part),
                }
            }
        }
        let placer = how.counters_by;
        let mut counters = how.counters;
        counters.retain(|(kind, n)| *n > 0 && !self.cant_put_counter(&self.snap(id), kind));
        for (kind, n) in &counters {
            self.raise_counters(id, kind, *n);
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
            batch.entered_with.push((new, counters, placer));
            batch.by.push(self.resolving);
        }
        if prepared {
            self.prepare(id, self.card(id).controller);
        }
    }

    /// What was moved only until this leaves the battlefield is on its way back.
    pub(crate) fn host_left(&mut self, host: Obj) {
        let (gone, rest): (Vec<UntilLeft>, _) =
            std::mem::take(&mut self.until_left).into_iter().partition(|u| u.host == host);
        self.until_left = rest;
        self.returning.extend(gone.into_iter().flat_map(|u| {
            let then = u.then;
            u.cards.into_iter().map(move |(o, zone)| (o, zone, then.clone()))
        }));
    }

    pub(crate) fn resolved_too_often(&self, trigger: &Trigger, ctx: &Ctx) -> bool {
        let this = ability_id(&trigger.effect);
        let resolved = self.abilities_resolved.iter();
        let times = resolved.filter(|(o, id, p)| *o == ctx.source.obj && *id == this && *p == ctx.you).count();
        trigger.resolves_per_turn.is_some_and(|n| times >= n as usize)
    }

    /// Once the cards of an effect have moved, Java lists anew what can trigger, with only this battlefield to
    /// look back at (`CardZoneTable.triggerChangesZoneAll`). It does not settle first what earlier effects have
    /// triggered. If each player in turn sacrifices something, what the first one sacrificed has lost its own
    /// abilities about that by the time they are looked for.
    pub(crate) fn forget_departed(&mut self) {
        if self.holding_moves == 0 && !self.table.moves.is_empty() {
            let there = &self.table.there;
            self.departed.retain(|gone| there.contains(&gone.obj));
            // what only goes to the command zone is in no such table, and then nothing is listed anew. Java:
            // `GameAction.moveTo` leaves out the parameters with the table for that zone
            if self.table.moves.iter().any(|(_, to, ..)| *to != Zone::Command) {
                self.seen_leaving.extend(there);
            }
        }
    }

    /// Everything that moved since the last time did so together.
    pub(crate) fn moves_event(&mut self) {
        if self.holding_moves > 0 {
            return;
        }
        let table = std::mem::take(&mut self.table);
        // Java: `CardZoneTable.triggerTokenCreatedOnce`
        let tokens = table.moves.iter().filter(|(from, to, old, _)| {
            *from == Zone::Nowhere && *to == Zone::Battlefield && self.card(old.obj.id).token
        });
        let tokens: Vec<_> = tokens.map(|(.., new)| self.known(*new).unwrap_or_else(|| self.snap(new.id))).collect();
        if !tokens.is_empty() {
            let made = |m: &&MoveNote| m.from == Zone::Nowhere && m.to == Zone::Battlefield && m.after.token;
            let first = self.alive().into_iter().filter(|p| {
                let now = tokens.iter().filter(|t| t.owner == *p).count();
                now > 0 && self.moves.iter().filter(made).filter(|m| m.after.owner == *p).count() == now
            });
            let cause = Cause::default()
                .with(Key::FirstTimers, first.map(Thing::Player).collect::<Vec<_>>())
                .with(Key::Cards, tokens.into_iter().map(Thing::Card));
            self.happen_watched(TriggerType::TokenCreatedOnce, cause);
        }
        // what left had its abilities as it was on the battlefield: Ratchet, Rescue Racer sees itself die
        let was = |s: &Arc<Snap>| s.rules.triggers.iter().any(|t| matches!(t.event, Event::Moves { .. }));
        if table.moves.is_empty()
            || !(self.anything_triggers(|e| matches!(e, Event::Moves { .. })) || table.before.iter().any(was))
        {
            return;
        }
        let now = |g: &Self, o: Obj| g.known(o).unwrap_or_else(|| g.snap(o.id));
        let moves = table.moves.iter().map(|(from, to, old, new)| (*from, *to, Arc::clone(old), now(self, *new)));
        let cause = Cause { moves: moves.collect(), ..Cause::default() }
            .with(Key::Cause, self.doing())
            .flag(Flag::LandPlay, table.land_play);
        self.happen_after(Happened::Moves, cause, table.before);
    }

    /// Whether any card has an ability that this could set off, wherever it is.
    pub(crate) fn anything_triggers(&self, on: impl Fn(&Event) -> bool) -> bool {
        self.cards.iter().any(|c| c.rules.triggers.iter().any(|t| on(&t.event)))
            || self.delayed.iter().any(|d| on(&d.trigger.event))
    }

    /// Puts abilities in line whose only trigger is how things are. Java: `TriggerType.Always`.
    pub(crate) fn state_triggers(&mut self) {
        // a plane that is face up has them too
        for id in self.battlefield.iter().chain(self.active_planes()).copied().collect::<Vec<_>>() {
            let rules = Arc::clone(&self.card(id).rules);
            for trigger in rules.triggers.iter().filter(|t| t.event == Event::State) {
                let same = |ctx: &Ctx, t: &Arc<Trigger>| ctx.source.obj.id == id && Arc::ptr_eq(t, trigger);
                let waiting = self.pending.iter().any(|p| same(&p.ctx, &p.trigger))
                    // what is resolving is still on the stack. Java: `MagicStack.hasStateTrigger`
                    || self.stack.iter().chain(self.resolving_item.as_deref()).any(|s| {
                        s.trigger.as_ref().is_some_and(|t| same(&s.ctx, t))
                    });
                let ctx = self.ctx(id);
                if !waiting
                    && self.passes(&trigger.tests, &Cause::default(), &ctx).is_some()
                    && self.all_hold(&trigger.conditions, &ctx)
                {
                    crate::seen::fired(&ctx.source.rules.name, trigger);
                    self.pending.push(PendingTrigger {
                        trigger: Arc::clone(trigger),
                        ctx,
                        ability: None,
                        ask_first: false,
                    });
                }
            }
        }
    }

    /// The same for effects in the command zone, which do not use the stack and go on while it is true.
    /// Java looks at them each time that it checks the state.
    pub(crate) fn effect_state_triggers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        for id in self.cards_in(Zone::Command) {
            let rules = Arc::clone(&self.card(id).rules);
            for trigger in rules.triggers.iter().filter(|t| t.immediate && t.event == Event::State) {
                for _ in 0..2 {
                    let ctx = self.ctx(id);
                    if self.card(id).zone != Zone::Command || !self.all_hold(&trigger.conditions, &ctx) {
                        break;
                    }
                    self.abilities_resolved.push((ctx.source.obj, ability_id(&trigger.effect), ctx.you));
                    self.trigger_now(io, trigger, ctx)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn event_matches(&self, event: &Event, happened: &Happened, ctx: &Ctx) -> bool {
        let card = |f: &Option<_>, c: &Snap| f.as_ref().is_none_or(|f| self.matches(f, c, ctx));
        let player = |f: &Option<_>, p: PlayerId| f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx));
        match (event, happened) {
            (Event::ZoneChange { from, to, card: f }, Happened::Moved { from: was, to: now, card, after }) => {
                // Java: `TriggerChangesZone.performTest` only looks back if that is the one place it is about
                let looks_back =
                    from.as_deref() == Some(&[Zone::Battlefield]) || matches!(now, Zone::Battlefield | Zone::Nowhere);
                from.as_ref().is_none_or(|z| z.contains(was))
                    && to.as_ref().is_none_or(|z| z.contains(now))
                    && was != now
                    && self.matches(f, if looks_back { card } else { after }, ctx)
            }
            (Event::RememberedLeft { from, to_any }, Happened::Moved { from: was, to: now, card, .. }) => {
                let elsewhere = was != now && from.contains(was);
                // an effect keeps what was exiled by the same thing that made it
                let made_during = self.card(ctx.source.obj.id).made_during;
                let by = ctx.cause.as_ref().and_then(|c| c.by);
                // and Java knows no cause for what is exiled as a cost
                let paid = self.card(card.obj.id).how == Some(Moved::Paid);
                let exiled = *now == Zone::Exile && !paid && (by.is_none() || by != made_during);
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
            (Event::Phase { phases, player: f, second_main, first_ever }, Happened::Phase { phase: now, player }) => {
                phases.contains(now)
                    && (!second_main || self.mains == 2)
                    && (!first_ever || self.upkeeps_begun == 0)
                    && self.player_matches(f, *player, ctx)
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
                        (Target::Card(_), None) | (Target::Ability(_), _) => false,
                    })
            }
            (Event::LifeGained { player: f }, Happened::LifeGained { player: p }) => player(f, *p),
            (
                Event::Drawn { card: f, player: by, number: n, first: is_first, reveals },
                Happened::Drawn { card: c, player: p, number, first, can_reveal },
            ) => {
                can_reveal.is_none_or(|can| can == *reveals)
                    && card(f, c)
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
            (Event::Moves { .. }, Happened::Moves) => true,
            (Event::Watched(mode), Happened::Watched(now)) => mode == now,
            (Event::Tapped { card: f }, Happened::Tapped { card })
            | (Event::Plotted { card: f }, Happened::Plotted { card })
            | (Event::Mutated { card: f }, Happened::Mutated { card })
            | (Event::Transformed { card: f }, Happened::Transformed { card }) => self.matches(f, card, ctx),
            (Event::TurnedUp { card: f, by_you }, Happened::TurnedUp { card, by }) => {
                (!by_you || *by == ctx.you) && self.matches(f, card, ctx)
            }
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
            (
                Event::ManaAdded { by_mana_ability: wanted, .. },
                Happened::ManaAdded { card, player, made, by_mana_ability },
            ) => {
                wanted.is_none_or(|w| w == *by_mana_ability)
                    && self.mana_event_matches(event, card, *player, *made, ctx)
            }
            (event, Happened::TappedForMana { card, player, made, attached }) => {
                // also if it is gone, sacrificed for the mana
                if ctx.source.attached_to.is_none() && attached.contains(&ctx.source.obj.id) {
                    let source = Snap { attached_to: Some(card.obj.id), ..Snap::clone(&ctx.source) };
                    let ctx = Ctx { source: Arc::new(source), ..ctx.clone() };
                    return self.mana_event_matches(event, card, *player, *made, &ctx);
                }
                self.mana_event_matches(event, card, *player, *made, ctx)
            }
            _ => false,
        }
    }

    // --- events other than moves ---

    pub(crate) fn phase_event(&mut self, phase: Phase) {
        let player = self.active;
        if phase == Phase::BeginCombat {
            self.player_mut(player).reigns.iter_mut().filter(|r| r.combat).for_each(|r| r.begun = true);
        }
        if phase == Phase::EndCombat {
            self.player_mut(player).reigns.retain(|r| !r.combat || !r.begun);
            self.combat_ends();
        }
        if phase == Phase::Upkeep {
            self.tick_suspended();
        }
        self.annals.upkeeps += i32::from(phase == Phase::Upkeep);
        self.upkeeps_begun += u32::from(phase == Phase::Upkeep);
        self.annals.ends += i32::from(phase == Phase::End);
        self.no_longer_later(phase);
        self.happen(Happened::Phase { phase, player }, Cause { player: Some(player), ..Cause::default() });
    }

    pub(crate) fn cast_event(&mut self, id: CardId, player: PlayerId) {
        self.casts.push(player);
        self.past_mut(player).spells_ever += 1;
        if let Some(permanent) = self.card_mut(id).prepared_by.take() {
            self.unprepare(permanent);
        }
        let card = self.snap(id);
        self.cast_this_turn.push(Arc::clone(&card));
        let targets = self.stack.last().into_iter().flat_map(|i| &i.steps).flat_map(|s| &s.targets);
        let targets: Vec<_> = targets.copied().collect();
        if !targets.is_empty() {
            self.aimed_this_turn.push((card.obj, targets));
        }
        let spell = self.stack.last().map(|item| Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&card)))));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        // how many spells that makes this turn, for storm
        let amount = i32::try_from(self.cast_this_turn.len()).unwrap_or(i32::MAX);
        let all: Vec<_> = self.cast_this_turn.iter().cloned().map(Thing::Card).collect();
        let cause = Cause { x: Some(card.x_paid), amount, ..cause }
            .with(Key::SpellAbility, spell)
            .with(Key::CurrentCastSpells, all);
        let both = cause.clone().with(Key::Activator, [Thing::Player(player)]);
        self.happen_watched(TriggerType::SpellAbilityCast, both.with(Key::Card, [Thing::Card(Arc::clone(&card))]));
        self.cascade(id);
        for trigger in self.card(id).rules.when_cast.clone() {
            let ctx = self.ctx(id);
            self.pending.push(PendingTrigger { trigger, ctx, ability: None, ask_first: false });
        }
        self.happen(Happened::Cast { card, player }, cause);
        self.copied_event(false);
    }

    /// The activated ability on top of the stack was just put there by a player.
    pub(crate) fn activated_event(&mut self) {
        if let Some(item) = self.stack.last().cloned() {
            self.activated_this(&item);
        }
    }

    /// A player has paid for this ability, which need not be on the stack.
    pub(crate) fn activated_this(&mut self, item: &crate::state::StackItem) {
        // what was sacrificed for it is as it last was
        let mut card = self.known(item.ctx.source.obj).unwrap_or(Arc::clone(&item.ctx.source));
        // Java: `GameAction.changeZone` tells the old card where it went, and only for what left the battlefield is
        // there a copy of how it was (`addChangeZoneLKIInfo`). So what was discarded is in the graveyard.
        if card.zone != Zone::Battlefield && !self.is_current(card.obj) {
            let zone = self.card(card.obj.id).zone;
            card = Arc::new(Snap { zone, ..Snap::clone(&card) });
        }
        let ability = Arc::new(Spell::of(item, Arc::clone(&card)));
        let cause =
            Cause { player: Some(item.ctx.you), x: Some(item.ctx.x), amount: item.ctx.life_paid, ..Cause::default() }
                .with(Key::SpellAbility, [Thing::Spell(Arc::clone(&ability))])
                .with(Key::Activator, [Thing::Player(item.ctx.you)])
                .with(Key::Card, [Thing::Card(card)]);
        self.activated_this_turn.push(ability);
        self.happen_watched(TriggerType::SpellAbilityCast, cause.clone());
        self.happen_watched(TriggerType::AbilityCast, cause);
    }

    /// CR 400.7f: an ability of an Aura that triggers when what it enchants leaves finds what the Aura
    /// became in the graveyard. Java: `MagicStack.adjustAuraHost`.
    fn adjust_aura(&self, t: &mut PendingTrigger) {
        let source = &t.ctx.source;
        let o = source.obj;
        if t.trigger.finds_aura
            && source.types().has_subtype("Aura")
            && !self.is_current(o)
            && self.card(o.id).zone == Zone::Graveyard
        {
            t.ctx.source = self.snap(o.id);
        }
    }

    /// The spell or ability that is resolving.
    pub(crate) fn cause_now(&self) -> Option<Arc<Spell>> {
        self.resolving_item.as_ref().map(|by| Arc::new(Spell::of(by, Arc::clone(&by.ctx.source))))
    }

    /// Java: the end of `CounterEffect.removeFromStack`.
    pub(crate) fn countered_event(&mut self, item: &StackItem, card: Arc<Snap>) {
        self.countered.push(Arc::new(item.clone()));
        let by = self.cause_now().map(Thing::Spell);
        let spell = Spell::of(item, Arc::clone(&card));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(item.ctx.you), ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(spell))])
            .with(Key::Cause, by);
        self.happen_watched(TriggerType::Countered, cause);
    }

    /// Whatever is on top of the stack was just cast or copied. The copy of a card can be cast too.
    pub(crate) fn copied_event(&mut self, copied: bool) {
        let Some(item) = self.stack.last() else { return };
        if copied {
            let source = self.known(item.ctx.source.obj).unwrap_or_else(|| Arc::clone(&item.ctx.source));
            self.stacked_event(TriggerType::SpellAbilityCopy, source);
        }
        let Some(item) = self.stack.last() else { return };
        let (Some(id), player) = (item.spell, item.ctx.you) else { return };
        let card = self.snap(id);
        let spell = Spell::of(item, Arc::clone(&card));
        let cause = Cause { player: Some(player), x: Some(card.x_paid), ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(spell))])
            .with(Key::Activator, [Thing::Player(player)]);
        if copied {
            self.happen_watched(TriggerType::SpellCopy, cause.clone());
        }
        self.happen_watched(TriggerType::SpellCastOrCopy, cause);
    }

    /// Anything at all was just put on top of the stack.
    pub(crate) fn stacked_event(&mut self, mode: TriggerType, source: Arc<Snap>) {
        let Some(item) = self.stack.last().filter(|_| self.anything_triggers(|e| *e == Event::Watched(mode))) else {
            return;
        };
        let cause = Cause { player: Some(item.ctx.you), x: Some(item.ctx.x), ..Cause::default() }
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&source))))])
            .with(Key::Activator, [Thing::Player(item.ctx.you)])
            .with(Key::Card, [Thing::Card(source)]);
        self.happen_watched(mode, cause);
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
            let (source, fights) = (item.ctx.source.obj, self.combat.is_some());
            if self.is_current(source) {
                let card = self.card_mut(source.id);
                if fights {
                    card.combat_modes[1].push((chosen.0, chosen.1.clone()));
                }
                card.modes_chosen.push(chosen);
            }
        }
        let Some(item) = self.stack.last() else { return };
        let you = item.ctx.you;
        let mut seen: Vec<Target> = Vec::new();
        for t in item.steps.iter().flat_map(|s| &s.targets) {
            if !seen.contains(t) {
                seen.push(*t);
            }
        }
        let cause = self.stack.last().map(|i| self.known(i.ctx.source.obj).unwrap_or(Arc::clone(&i.ctx.source)));
        if let Some(cause) = cause {
            self.became_targets(self.stack.len() - 1, &seen, &cause);
        }
        if seen.iter().any(|t| self.is_crime(you, *t)) {
            self.player_mut(you).crimes += 1;
            self.player_event(TriggerType::CommitCrime, you, 0, None);
        }
    }

    /// These are targeted now by what is at this place on the stack, and were not before.
    pub(crate) fn became_targets(&mut self, at: usize, targets: &[Target], cause: &Arc<Snap>) {
        let item = &self.stack[at];
        let spell = Arc::new(Spell::of(item, self.known(item.ctx.source.obj).unwrap_or(Arc::clone(&item.ctx.source))));
        for &t in targets {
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
            self.happen_watched(TriggerType::BecomesTarget, cause);
        }
        if !targets.is_empty() {
            let cause = Cause { player: Some(spell.you), ..Cause::default() }
                .with(Key::SourceSA, [Thing::Spell(Arc::clone(&spell))])
                .with(Key::Source, [Thing::Card(Arc::clone(&spell.source))])
                .with(Key::Targets, targets.iter().filter_map(|t| self.as_thing(*t)))
                .with(Key::Cause, [Thing::Card(Arc::clone(cause))]);
            let by_chance = |s: &Step| s.effect.target.as_ref().is_some_and(|t| t.at_random) && !s.targets.is_empty();
            let cause = cause.flag(Flag::Random, spell.item.steps.iter().any(by_chance));
            self.happen_watched(TriggerType::BecomesTargetOnce, cause);
        }
    }

    /// Modes were chosen for the top of the stack.
    pub(crate) fn dilemma_event(&mut self) {
        let Some(item) = self.stack.last() else { return };
        // each chosen mode is a step of its own after the choice
        let chose = matches!(&item.steps[..], [charm, _, ..] if matches!(charm.effect.op, Op::Charm { .. }));
        if chose {
            let you = item.steps[0].chooser.unwrap_or(item.ctx.you);
            let random = match &item.steps[0].effect.op {
                Op::Charm { random: Some(conditions), .. } => self.all_hold(conditions, &item.ctx),
                _ => false,
            };
            self.past_mut(you).dilemmas += 1;
            self.player_event(TriggerType::FacesDilemma, you, 0, random.then_some(Flag::Random));
        }
    }

    /// Whether targeting this breaks the law. Java: `MagicStack.commitCrimeCheck`.
    fn is_crime(&self, you: PlayerId, t: Target) -> bool {
        match t {
            Target::Player(p) => p != you,
            Target::Ability(a) => a.you != you,
            Target::Card(o) => {
                let c = self.card(o.id);
                c.controller != you && matches!(c.zone, Zone::Battlefield | Zone::Graveyard | Zone::Stack)
            }
        }
    }

    pub(crate) fn tapped_event(&mut self, id: CardId, by: Option<PlayerId>, attacks: bool) {
        let card = self.snap(id);
        let taps = &mut self.card_mut(id).taps_this_turn;
        *taps += 1;
        let first = *taps == 1;
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        let helps = self.paying.last().is_some_and(|p| p.teamwork);
        let cause = cause.flag(Flag::Helping, helps).flag(Flag::FirstTime, first).flag(Flag::Attacks, attacks);
        let cause = cause.with(Key::Player, by.map(Thing::Player));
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
        self.annals.exerted.push(self.obj(id));
        let card = self.snap(id);
        self.note(Kind::Other, |s| s.player(player).verb("exerts").t(" ").card(id));
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
        self.happen(Happened::Exerted { card, player }, cause);
    }

    /// Whether an ability that triggers on mana does so for this, whichever way it came about.
    pub(crate) fn mana_event_matches(&self, e: &Event, card: &Snap, p: PlayerId, made: u8, ctx: &Ctx) -> bool {
        let (Event::TappedForMana { card: f, player, made: wanted }
        | Event::ManaAdded { card: f, player, made: wanted, .. }) = e
        else {
            return false;
        };
        wanted.unwrap_or_else(|| self.chosen_colors(ctx).0) & made != 0
            && f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
            && player.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
    }

    pub(crate) fn tapped_for_mana_cause(&self, card: &Arc<Snap>, player: PlayerId, made: u8) -> Cause {
        Cause { card: Some(Arc::clone(card)), player: Some(player), made, ..Cause::default() }
    }

    /// A spell or ability has made mana for a player. Java: `AbilityManaPart.produceMana`, which says so before anything
    /// was tapped for mana.
    pub(crate) fn mana_added(&mut self, io: Io<'_, '_>, ctx: &mut Ctx, p: PlayerId, made: u8) -> Result<(), Stop> {
        if !self.anything_triggers(|e| matches!(e, Event::ManaAdded { .. })) {
            return Ok(());
        }
        let card = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let by_mana_ability = match &ctx.root {
            Some(crate::state::Root::Activated(a)) => a.is_mana,
            Some(crate::state::Root::Trigger(t)) => {
                matches!(t.event, Event::TappedForMana { .. } | Event::ManaAdded { .. }) && t.effect.target.is_none()
            }
            _ => false,
        };
        let cause = self.tapped_for_mana_cause(&card, p, made);
        let event = Happened::ManaAdded { card, player: p, made, by_mana_ability };
        for mut t in self.triggers_at_once(&event, &cause) {
            t.ctx.choose = std::mem::take(&mut ctx.choose);
            let after = self.trigger_now(io, &t.trigger, t.ctx)?;
            ctx.choose = after.choose;
        }
        self.happen(event, cause);
        Ok(())
    }

    /// Each token is an object of its own (CR 111.1, 400.7): what lasts until one of them leaves does not end because
    /// another one that was made with it has left. Java's `CardCopyService.copyCard` gives tokens that are made together
    /// the same list of `getLeavesPlayCommands`, so there it does. This only says where that would have happened.
    fn twins_left(&mut self, id: CardId) {
        let Some(batch) = self.card(id).batch else { return };
        let same = |c: &CardId| *c != id && self.card(*c).batch == Some(batch);
        let twins: Vec<_> = self.battlefield.iter().copied().filter(same).map(|c| self.obj(c)).collect();
        let waits = |u: &crate::lasting::Until| matches!(u, crate::lasting::Until::Leaves(o) if twins.contains(o));
        let lasts = self.cards_in(Zone::Command).into_iter().any(|e| self.card(e).until.iter().any(waits))
            || self.lasting.iter().any(|l| l.until.iter().any(waits));
        let holds = self.until_left.iter().any(|u| twins.contains(&u.host));
        let bound = twins.iter().any(|o| self.card(o.id).prepared.is_some() || self.card(o.id).marks.ring_bearer);
        if lasts || holds || bound {
            self.java_mistake("tokens that are made together end each other's effects");
        }
    }

    /// Something was tapped for mana. What happens at once does so here, such as making more mana.
    pub(crate) fn tapped_for_mana(&mut self, io: Io<'_, '_>, ctx: &mut Ctx, made: u8) -> Result<(), Stop> {
        let card = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let cause = self.tapped_for_mana_cause(&card, ctx.you, made);
        let event = Happened::TappedForMana { card, player: ctx.you, made, attached: ctx.attached.clone() };
        for mut t in self.triggers_at_once(&event, &cause) {
            t.ctx.choose = std::mem::take(&mut ctx.choose);
            let after = self.trigger_now(io, &t.trigger, t.ctx)?;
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

    /// Java: `Card.setPlotted`.
    pub(crate) fn make_plotted(&mut self, id: CardId) {
        self.card_mut(id).plotted = true;
        self.allow_plotted(id);
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Plotted { card }, cause);
    }

    pub(crate) fn turned_up_event(&mut self, id: CardId, by: PlayerId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::TurnedUp { card, by }, cause);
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
        (card.attached_to, card.marks.enchants, card.timestamp) = (Some(host), None, time);
        if self.could_be_replaced(&What::Do { what: Doing::Attach, n: 1, to: None, cards: Vec::new() }) {
            self.just_attached.push((self.obj(id), self.obj(host)));
        }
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

    pub(crate) fn mutated_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Mutated { card }, cause);
    }

    pub(crate) fn transformed_event(&mut self, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(card.controller), ..Cause::default() };
        self.happen(Happened::Transformed { card }, cause);
    }

    /// The attack of the `i`th of these attackers, as they all look now that they attack.
    pub(crate) fn attack_event(&mut self, attackers: &[Arc<Snap>], i: usize, defender: Target, first: bool) {
        let card = Arc::clone(&attackers[i]);
        let player = self.defending_player(defender);
        let others = attackers.iter().enumerate().filter(|(o, _)| *o != i);
        let others_here: Vec<_> = others.map(|(_, a)| Thing::Card(Arc::clone(a))).collect();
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
            // Java: `TriggeredPlayersDefenders`, which leaves out planeswalkers and battles
            amount: attacked.iter().filter(|t| matches!(t, Target::Player(_))).count() as i32,
            ..Cause::default()
        };
        let cause = cause.with(Key::Attacked, self.as_thing(defender)).with(Key::OtherAttackers, others_here);
        let cause = cause.flag(Flag::FirstTime, first);
        self.happen(Happened::Attacks { card, alone: attackers.len() == 1 }, cause);
    }

    /// All attacks together, and then those on each player or planeswalker.
    pub(crate) fn attackers_event(&mut self, attacks: &[(CardId, Target)]) {
        let Some((first, _)) = attacks.first() else { return };
        let player = self.card(*first).controller;
        // in the order of those who can be attacked, whoever was declared first. Java: `Combat.getDefenders`
        let is_attacked = |t: &Target| attacks.iter().any(|(_, to)| to == t);
        let mut attacked: Vec<Target> = self.defenders(player).into_iter().filter(is_attacked).collect();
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
            self.happen_watched(TriggerType::AttackersDeclaredOneTarget, cause);
        }
        let cause = Cause { player: Some(player), ..Cause::default() }
            .with(Key::Attackers, by(self, None))
            .with(Key::AttackedTarget, attacked.iter().filter_map(|t| self.as_thing(*t)))
            .with(Key::AttackingPlayer, [Thing::Player(player)]);
        self.happen_watched(TriggerType::AttackersDeclared, cause);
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
        let cause = cause.with(Key::Attackers, attackers.iter().cloned().map(Thing::Card));
        self.happen(Happened::Blocks { blocker, attackers }, cause);
    }

    /// Whom this card, or what it is attached to, is attacking, or was when it was removed from combat.
    ///
    /// Java: `Combat.getDefendingPlayerRelatedTo`. `removeFromCombat` empties the band of an attacker, and the
    /// band is still found with whom it attacks.
    pub(crate) fn defender_of(&self, card: &Snap) -> Option<PlayerId> {
        let attacks = self.combat.iter().flat_map(|c| c.attacks.iter().chain(&c.removed));
        // Java only looks at what an Aura or Equipment is attached to, even if it attacks itself because it is
        // a creature
        let hangs = ["Aura", "Fortification", "Equipment"].iter().any(|t| card.types().has_subtype(t));
        if hangs && card.attached_to.is_none() {
            return None;
        }
        let attacker = card.attached_to.unwrap_or(card.obj.id);
        attacks.into_iter().find(|a| a.attacker.id == attacker).and_then(|a| self.defending_player(a.defender))
    }

    pub(crate) fn became_blocked_event(&mut self, attacker: CardId, defender: Target, blockers: &[CardId]) {
        let attacker = self.snap(attacker);
        let blockers: Vec<_> = blockers.iter().map(|b| self.snap(*b)).collect();
        let cause = Cause {
            card: Some(Arc::clone(&attacker)),
            target: Some(defender),
            target_snap: self.target_snap(defender),
            defender: self.defending_player(defender),
            ..Cause::default()
        }
        .with(Key::Blockers, blockers.iter().cloned().map(Thing::Card));
        self.happen(Happened::Blocked { attacker: Arc::clone(&attacker) }, cause);
    }

    /// For each creature that blocks an attacker.
    pub(crate) fn blocked_by_event(&mut self, attacker: CardId, blocker: CardId) {
        let cause = Cause::default()
            .with(Key::Attacker, [Thing::Card(self.snap(attacker))])
            .with(Key::Blocker, [Thing::Card(self.snap(blocker))]);
        self.happen_watched(TriggerType::AttackerBlockedByCreature, cause);
    }

    /// Creatures were declared as blockers of these attackers.
    pub(crate) fn blockers_event(&mut self, blockers: &[CardId], attackers: &[CardId]) {
        let all = |g: &Self, ids: &[CardId]| ids.iter().map(|id| Thing::Card(g.snap(*id))).collect::<Vec<_>>();
        let cause =
            Cause::default().with(Key::Blockers, all(self, blockers)).with(Key::Attackers, all(self, attackers));
        self.happen_watched(TriggerType::BlockersDeclared, cause);
    }

    /// Nobody blocked attackers of these players and planeswalkers.
    pub(crate) fn none_blocked_event(&mut self, attacking: PlayerId, defenders: &[Target]) {
        let whom: Vec<_> = defenders.iter().filter_map(|t| self.as_thing(*t)).collect();
        let cause = Cause::default().with(Key::AttackingPlayer, [Thing::Player(attacking)]).with(Key::Defenders, whom);
        self.happen_watched(TriggerType::AttackerUnblockedOnce, cause);
    }

    pub(crate) fn unblocked_event(&mut self, attacker: CardId, defender: Target) {
        let player = self.defending_player(defender);
        let cause = Cause { defender: player, ..Cause::default() }
            .with(Key::Attacker, [Thing::Card(self.snap(attacker))])
            .with(Key::Defender, self.as_thing(defender))
            .with(Key::DefendingPlayer, player.map(Thing::Player));
        self.happen_watched(TriggerType::AttackerUnblocked, cause);
    }

    /// An event about one card that a player did something with.
    /// A player has milled all of these at once, and nobody else has any. Java: `Player.mill` and then
    /// `CardZoneTable.triggerChangesZoneAll`.
    pub(crate) fn milled_event(&mut self, p: PlayerId, cards: Vec<Arc<Snap>>) {
        self.mills_event(p, &cards);
        if !cards.is_empty() {
            let n = cards.len() as i32;
            self.deed_event(Deed::MillAll, p, cards, n);
        }
    }

    /// The same without what is about the cards of all players together.
    pub(crate) fn mills_event(&mut self, p: PlayerId, cards: &[Arc<Snap>]) {
        for card in cards {
            self.card_event(TriggerType::Milled, Arc::clone(card), Some(card.owner));
        }
        if !cards.is_empty() {
            let cause = Cause { player: Some(p), amount: cards.len() as i32, ..Cause::default() }
                .with(Key::Player, [Thing::Player(p)])
                .with(Key::Cards, cards.iter().cloned().map(Thing::Card));
            self.happen_watched(TriggerType::MilledOnce, cause);
        }
    }

    /// These attackers became blocked at the same time.
    pub(crate) fn all_blocked_event(&mut self, attackers: &[CardId]) {
        if !attackers.is_empty() {
            let all = attackers.iter().map(|id| Thing::Card(self.snap(*id))).collect::<Vec<_>>();
            self.happen_watched(TriggerType::AttackerBlockedOnce, Cause::default().with(Key::Attackers, all));
        }
    }

    pub(crate) fn card_event(&mut self, mode: TriggerType, card: Arc<Snap>, player: Option<PlayerId>) {
        let cause = Cause { player, ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::Player, player.map(Thing::Player));
        self.happen_watched(mode, cause);
    }

    /// Whether the game ends in a draw instead of putting this on the stack, because an ability that nobody can stop
    /// comes back again and again (CR 104.4b). Java: `MagicStack.add` and `isRepeatingTrigger`.
    pub(crate) fn ends_in_a_draw(&mut self, item: &StackItem) -> bool {
        /// Java: `MAX_TRIGGER_REPEATS`.
        const REPEATS: u32 = 50;
        /// More than that on the stack is a draw whatever it is.
        const DEPTH: usize = 999;
        let mut repeats = false;
        if let Some(t) = &item.trigger {
            let key = |i: &StackItem| Some((i.ctx.source.obj.id, i.trigger.as_ref()?.text.clone()));
            let this = key(item);
            let aimed = item.steps.first().is_some_and(|s| s.effect.target.is_some());
            if t.optional.is_none() && !aimed && !self.stack.iter().any(|i| key(i) == this) {
                let n = this.map_or(0, |k| {
                    let n = self.repeats.entry(k).or_default();
                    *n += 1;
                    *n
                });
                repeats = n > REPEATS;
            }
        } else {
            // somebody did something
            self.repeats.clear();
        }
        if repeats || self.stack.len() > DEPTH {
            self.note(Kind::Game, |s| s.t("The game is a draw, as this would never end"));
            self.winner = Some(None);
            return true;
        }
        false
    }

    /// A player has bent one of the elements.
    pub(crate) fn bent(&mut self, p: PlayerId, how: crate::annals::Bend) {
        let bends = &mut self.past_mut(p).bends;
        if !bends.contains(&how) {
            bends.push(how);
        }
        self.player_event(TriggerType::ElementalBend, p, 0, None);
    }

    pub(crate) fn player_event(&mut self, mode: TriggerType, player: PlayerId, amount: i32, flag: Option<Flag>) {
        let cause = Cause { player: Some(player), amount, flags: flag.into_iter().collect(), ..Cause::default() }
            .with(Key::Player, [Thing::Player(player)]);
        self.happen_watched(mode, cause);
    }

    /// The player attacked, or the one whose planeswalker is or who protects the battle.
    pub(crate) fn defending_player(&self, defender: Target) -> Option<PlayerId> {
        match defender {
            Target::Player(p) => Some(p),
            Target::Card(o) => self
                .known(o)
                .and_then(|s| if s.types().is(CoreType::Battle) { s.marks.protector } else { Some(s.controller) }),
            Target::Ability(_) => None,
        }
    }

    fn target_snap(&self, t: Target) -> Option<Arc<Snap>> {
        if let Target::Card(o) = t { self.known(o) } else { None }
    }

    /// Something a player did with cards, after all of it. `n` is what abilities know as the amount.
    pub(crate) fn deed_event(&mut self, deed: Deed, player: PlayerId, cards: Vec<Arc<Snap>>, n: i32) {
        let first = deed != Deed::Surveil || self.player(player).surveilled == 0;
        let cause = Cause { player: Some(player), amount: n, ..Cause::default() }
            .with(Key::Cause, self.doing())
            .with(Key::Cards, cards.iter().cloned().map(Thing::Card));
        self.happen(Happened::Did { deed, player, cards, first }, cause);
    }

    /// Somebody scried, and put so many of the cards on the bottom.
    pub(crate) fn scry_event(&mut self, player: PlayerId, n: i32, away: i32) {
        let cause = Cause { player: Some(player), amount: n, away, ..Cause::default() }.with(Key::Cause, self.doing());
        let event = Happened::Did { deed: Deed::Scry, player, cards: Vec::new(), first: true };
        self.happen(event, cause.flag(Flag::ToBottom, away > 0));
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
        self.past_mut(explorer.controller).explored += 1;
        self.happen(Happened::Explored { explorer: Arc::clone(explorer), found }, cause);
    }

    // --- life, damage and cards ---

    /// Lets replacement effects change what a player or a permanent is about to do. `None` if something else
    /// happens instead, or how much of it.
    pub(crate) fn does(&mut self, io: Io<'_, '_>, who: Target, what: Doing, n: i32) -> Result<Option<i32>, Stop> {
        self.does_with(io, who, what, n, None, Vec::new())
    }

    /// What has to be chosen for something because it was just attached. Java: `Card.attachToEntity`.
    pub(crate) fn settle_attached(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        for (what, host) in std::mem::take(&mut self.just_attached) {
            self.does_with(io, Target::Card(what), Doing::Attach, 1, Some(Target::Card(host)), Vec::new())?;
            self.refresh();
        }
        Ok(())
    }

    pub(crate) fn does_with(
        &mut self,
        io: Io<'_, '_>,
        who: Target,
        what: Doing,
        n: i32,
        to: Option<Target>,
        cards: Vec<Target>,
    ) -> Result<Option<i32>, Stop> {
        let card = if let Target::Card(o) = who { self.known(o) } else { None };
        let what = What::Do { what, n, to, cards };
        let mut event = Attempt { what, affected: who, card, outcome: None, counting: None };
        let outcome = self.replace(io, &mut event)?;
        Ok(outcome.is_none_or(|o| o == Outcome::Updated).then(|| event.amount()))
    }

    pub(crate) fn gain_life(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        let by = self.cause_now().map(|by| Arc::clone(&by.source));
        self.gain_life_from(io, p, n, by)
    }

    /// The same because of a certain card.
    pub(crate) fn gain_life_from(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        n: i32,
        source: Option<Arc<Snap>>,
    ) -> Result<(), Stop> {
        if n <= 0 || self.player(p).lost || self.cant_gain_life(p) {
            return Ok(());
        }
        let mut event = Attempt::about_player(p, What::GainLife(n));
        if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) || event.affected != Target::Player(p) {
            return Ok(());
        }
        let n = event.amount();
        if n > 0 {
            let player = self.player_mut(p);
            player.life = player.life.saturating_add(n);
            let first = player.life_gained_this_turn == 0;
            player.life_gained_this_turn = player.life_gained_this_turn.saturating_add(n);
            self.note(Kind::Life, |s| {
                let life = s.g.player(p).life;
                s.player(p).verb("gains").text(format!(" {n} life ({life})"))
            });
            let spell = self.resolving_item.as_ref().is_some_and(|i| i.spell.is_some());
            let cause = Cause { player: Some(p), amount: n, ..Cause::default() }
                .flag(Flag::FirstTime, first)
                .flag(Flag::BySpell, spell)
                .with(Key::LifeFrom, source.map(Thing::Card));
            self.happen(Happened::LifeGained { player: p }, cause);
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
            let player = self.player_mut(p);
            let first = player.life_lost == 0;
            (player.life, player.life_lost) = (player.life.saturating_sub(n), player.life_lost.saturating_add(n));
            // Java: what costs life ends by itself
            self.repeats.clear();
            if !damage {
                self.note(Kind::Life, |s| {
                    let life = s.g.player(p).life;
                    s.player(p).verb("loses").text(format!(" {n} life ({life})"))
                });
            }
            let cause = Cause { player: Some(p), amount: n, ..Cause::default() }
                .flag(Flag::FirstTime, first)
                .with(Key::Player, [Thing::Player(p)])
                .with(Key::Cause, if damage { None } else { self.cause_now().map(Thing::Spell) });
            self.happen_watched(TriggerType::LifeLost, cause);
            match &mut self.loss_map {
                // Java: `Player.payLife` is the only one that puts what was lost in the map
                Some(map) if self.paying_life => map.push((p, n)),
                _ => self.deed_event(Deed::LoseLife, p, Vec::new(), n),
            }
        }
        Ok(n)
    }

    pub(crate) fn draw(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<Vec<Obj>, Stop> {
        let mut drawn = Vec::new();
        if n > 0 && self.does(io, Target::Player(p), Doing::DrawCards, n)?.is_none() {
            return Ok(drawn);
        }
        for _ in 0..n {
            if self.can_draw(p, 1) < 1 {
                break;
            }
            if self.replace(io, &mut Attempt::about_player(p, What::Draw))?.is_some() {
                continue;
            }
            let library = &self.player(p).library;
            let bottom = self.is_odd(Quirk::DrawsFromBottom, None, Some(p));
            let Some(&id) = (if bottom { library.last() } else { library.first() }) else {
                self.player_mut(p).drew_from_empty = true;
                break;
            };
            let before = self.table.moves.len();
            drawn.extend(self.hushed(Some(Zone::Hand), |g| g.move_cards(io, &[id], Zone::Hand))?);
            // drawing is not one of the moves that effects make together
            self.table.moves.truncate(before);
            let first = self.phase == Phase::Draw && self.active == p && self.player(p).drawn_in_step == 0;
            let step = i32::from(self.phase == Phase::Draw);
            let player = self.player_mut(p);
            (player.drawn, player.drawn_in_step) = (player.drawn + 1, player.drawn_in_step + step);
            player.drawn_extra += i32::from(!(step == 1 && player.drawn_in_step == 1));
            let number = player.drawn;
            let new = self.obj(id);
            self.annals.drawn.push(new);
            self.drawn_anyway.iter_mut().for_each(|all| all.push(new));
            self.past_mut(p).last_drawn = Some(id);
            self.note(Kind::Draw, |s| {
                let who = s.g.those_who_know(id);
                let said = s.player(p).verb("draws").t(" a card");
                match who {
                    Some(who) => said.own(who).player(p).verb("draws").t(" ").real(id),
                    None => said,
                }
            });
            let card = self.snap(id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(p), ..Cause::default() };
            if number == 1 {
                self.offer_miracle(id);
            }
            let paying = self.frozen && self.resolving.is_none();
            if paying {
                self.drawn_to_pay.push((self.obj(id), number));
            }
            let can_reveal = paying.then_some(false);
            self.happen(Happened::Drawn { card, player: p, number, first, can_reveal }, cause);
        }
        Ok(drawn)
    }

    /// What was drawn to pay for something can be shown now. Java: `Game.clearTopLibsCast`.
    pub(crate) fn show_drawn(&mut self) {
        for (o, number) in std::mem::take(&mut self.drawn_to_pay) {
            if self.is_current(o) && self.card(o.id).zone == Zone::Hand {
                let (card, player) = (self.snap(o.id), self.card(o.id).owner);
                let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() };
                let first =
                    self.phase == Phase::Draw && self.active == player && self.player(player).drawn_in_step == 1;
                self.happen(Happened::Drawn { card, player, number, first, can_reveal: Some(true) }, cause);
            }
        }
    }

    pub(crate) fn sacrifice(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<(), Stop> {
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.cant_sacrifice(*id, None)).collect();
        let ids = &ids[..];
        let snaps: Vec<_> = ids.iter().map(|id| self.snap(*id)).collect();
        for s in &snaps {
            self.note(Kind::Zone, |say| {
                say.player(s.controller).verb("sacrifices").t(" ").named(s.obj.id, &s.rules.name)
            });
        }
        self.hushed(Some(Zone::Graveyard), |g| g.move_cards(io, ids, Zone::Graveyard))?;
        let all = snaps.clone();
        for s in snaps {
            let player = s.controller;
            self.player_mut(player).sacrificed_this_turn.push(Arc::clone(&s));
            let cause = Cause { card: Some(Arc::clone(&s)), player: Some(player), ..Cause::default() };
            let emerges = |id: CardId| self.card(id).rules.ways.iter().any(|w| w.alt == crate::rules::Alt::Emerge);
            let helps = self.paying.iter().any(|p| p.spell && emerges(p.card));
            let cause = cause.flag(Flag::Helping, helps);
            self.happen(Happened::Sacrificed { card: s, player }, cause);
        }
        for p in self.alive() {
            let own: Vec<_> = all.iter().filter(|s| s.controller == p).map(|s| Thing::Card(Arc::clone(s))).collect();
            if !own.is_empty() {
                let cause = Cause { player: Some(p), amount: own.len() as i32, ..Cause::default() }
                    .with(Key::Player, [Thing::Player(p)])
                    .with(Key::Cards, own);
                self.happen_watched(TriggerType::SacrificedOnce, cause);
            }
        }
        Ok(())
    }

    /// Destroys permanents at the same time. They can only be regenerated if `regenerate`.
    ///
    /// `by` controls the spell or ability that does it.
    pub(crate) fn destroy(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        regenerate: bool,
        by: Option<PlayerId>,
    ) -> Result<(), Stop> {
        self.destroy_each(io, ids, &|_, _| regenerate, by)
    }

    /// `regenerate` is asked for each of them when it is its turn.
    pub(crate) fn destroy_each(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        regenerate: &dyn Fn(&Self, CardId) -> bool,
        by: Option<PlayerId>,
    ) -> Result<(), Stop> {
        let ids: Vec<_> = ids.iter().copied().filter(|id| !self.has(*id, Kw::Indestructible)).collect();
        let (opened, n) = (self.open_batch(&ids), ids.len());
        let there: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        for id in ids {
            // umbra armor may have been destroyed for something else before its turn
            if !there.contains(&self.obj(id)) {
                continue;
            }
            let mut event = Attempt {
                what: What::Destroy { regenerate: regenerate(self, id) },
                affected: Target::Card(self.obj(id)),
                card: Some(self.snap(id)),
                outcome: None,
                counting: None,
            };
            if self.replace(io, &mut event)?.is_none() {
                // a creature that the rules destroy (lethal damage) dies, unless it goes elsewhere; what an effect destroys
                // is destroyed
                let dies = self.settling && self.card(id).rules.is(CoreType::Creature);
                if !dies {
                    self.note(Kind::Zone, |s| s.card(id).verb("is").t(" destroyed"));
                }
                let cause = Cause { player: by, ..Cause::default() }
                    .with(Key::Card, [Thing::Card(self.snap(id))])
                    .with(Key::Causer, by.map(Thing::Player));
                self.happen_watched(TriggerType::Destroyed, cause);
                let told = (!dies).then_some(Zone::Graveyard);
                match told {
                    Some(to) => self.hushed(Some(to), |g| g.move_one(io, id, to, &Arrival::default()))?,
                    None => self.move_one(io, id, Zone::Graveyard, &Arrival::default())?,
                };
                self.look_between(n);
            }
        }
        self.close_batch(opened);
        Ok(())
    }

    /// For a cost or because of the rules.
    pub(crate) fn discard(&mut self, io: Io<'_, '_>, ids: &[CardId]) -> Result<Vec<Obj>, Stop> {
        self.discard_by(io, ids, None)
    }

    /// Everyone discards their own. `by` controls the spell or ability that says so.
    pub(crate) fn discard_by(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        by: Option<PlayerId>,
    ) -> Result<Vec<Obj>, Stop> {
        self.discard_as(io, None, ids, by)
    }

    /// `who` discards all of them, even those of somebody else: "discard that card" of a copy that another player
    /// controls. Java: `DiscardEffect`.
    pub(crate) fn discard_as(
        &mut self,
        io: Io<'_, '_>,
        who: Option<PlayerId>,
        ids: &[CardId],
        by: Option<PlayerId>,
    ) -> Result<Vec<Obj>, Stop> {
        let mut cards = Vec::new();
        let behind = by.map(|p| (By::Effect, p));
        let how = Arrival { how: Some(Moved::Discarded), by: behind, ..Arrival::default() };
        self.move_cards_with(io, ids, Zone::Graveyard, &how)?;
        for p in self.alive() {
            let own: Vec<CardId> = ids.iter().copied().filter(|id| who.unwrap_or(self.card(*id).owner) == p).collect();
            if !own.is_empty() {
                self.note(Kind::Zone, |s| s.player(p).verb("discards").t(" ").cards(&own));
            }
        }
        for id in ids {
            let card = self.snap(*id);
            let player = who.unwrap_or(card.owner);
            self.player_mut(player).discarded += 1;
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(player), ..Cause::default() }
                .with(Key::Cause, by.and_then(|_| self.cause_now()).map(Thing::Spell));
            self.happen(Happened::Discarded { card: Arc::clone(&card), player, by }, cause);
            self.player_mut(player).discarded_this_turn.push(Arc::clone(&card));
            cards.push(card);
        }
        for p in self.alive() {
            let own = cards.iter().filter(|c| who.unwrap_or(c.owner) == p);
            let own: Vec<_> = own.map(|c| Thing::Card(Arc::clone(c))).collect();
            if !own.is_empty() {
                let amount = own.len() as i32;
                let cause = Cause { player: Some(p), amount, ..Cause::default() }
                    .with(Key::Player, [Thing::Player(p)])
                    .with(Key::Cause, self.doing())
                    .with(Key::Cards, own);
                let cause = cause.flag(Flag::Random, self.discards_at_random);
                self.happen_watched(TriggerType::DiscardedAll, cause);
            }
        }
        Ok(ids.iter().map(|id| self.obj(*id)).collect())
    }

    // --- the stack ---

    /// CR 603.3: the active player's triggers go on the stack first. False if there were none.
    pub(crate) fn stack_triggers(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        // an effect of a player who has lost goes on (CR 800.4m), but a trigger that they would control isn't put on
        // the stack (CR 800.4d). Java leaves it in its list for ever: `MagicStack.chooseOrderOfSimultaneousStackEntry`
        let alive = self.alive();
        self.pending.retain(|t| alive.contains(&t.ctx.you));
        if self.pending.is_empty() {
            return Ok(false);
        }
        let before = self.lined_up.clone();
        let ability_triggered = Event::Watched(TriggerType::AbilityTriggered);
        let players = self.alive();
        // Java: `MagicStack.addAllTriggeredAbilitiesToStack`, those about abilities that triggered come last
        let passes = [false, true].into_iter().flat_map(|late| players.iter().map(move |p| (late, *p)));
        for (late, p) in passes {
            // What triggered because of an earlier player's abilities can join in here already, but whatever
            // is about an ability as it goes on the stack waits: `runTrigger` with `holdTrigger`.
            self.run_waiting_now(io)?;
            let pending = std::mem::take(&mut self.pending);
            let mine = |t: &PendingTrigger| t.ctx.you == p && (t.trigger.event == ability_triggered) == late;
            let (mut mine, rest): (Vec<_>, Vec<_>) = pending.into_iter().partition(mine);
            self.pending = rest;
            // those without a legal target never get there, so they are the first to be left out
            let (able, hopeless): (Vec<_>, Vec<_>) =
                mine.into_iter().partition(|t| self.has_targets(&t.trigger.effect, &t.ctx));
            mine = able;
            for t in hopeless {
                io[self.who_decides(p)].leaves_out(self, p, t.ctx.source.obj.id, &t.trigger.text);
            }
            let mut unwanted = Vec::new();
            for (i, t) in mine.iter().enumerate().filter(|(_, t)| t.ask_first) {
                if !self.ask_yes(io, p, Question::Miracle, Some(t.ctx.source.obj.id))? {
                    unwanted.push(i);
                }
            }
            unwanted.into_iter().rev().for_each(|i| drop(mine.remove(i)));
            mine.retain(|t| !io[self.who_decides(p)].leaves_out(self, p, t.ctx.source.obj.id, &t.trigger.text));
            if mine.len() > 1 {
                let choices: Vec<_> = mine.iter().map(|t| t.as_choice(self)).collect();
                // for a player who plays ahead on a copy of the game: what is being ordered, see `stack_ordered`
                self.ordering = Some((p, mine.clone()));
                let order = self.ask(io, p, Question::OrderTriggers, None, choices, mine.len(), mine.len());
                self.ordering = None;
                mine = order?.into_iter().map(|i| mine[i].clone()).collect();
            }
            if self.stack_ordered(io, p, mine)? {
                return Ok(true);
            }
        }
        // those that never got there
        self.lined_up.retain(|n| !before.contains(n));
        Ok(true)
    }

    /// Puts these triggers of `p` on the stack, the first one first. False if the game ended in a draw by that. Also
    /// for a copy of the game that is played ahead from the question about their order, with [`Game::ordering`].
    pub fn stack_ordered(&mut self, io: Io<'_, '_>, p: PlayerId, mine: Vec<PendingTrigger>) -> Result<bool, Stop> {
        for mut t in mine {
            if let Some(what) = t.trigger.java_fix {
                self.java_mistake(what);
            }
            self.adjust_aura(&mut t);
            if let Some(steps) = self.choose_steps(io, p, &t.trigger.effect, &t.ctx)? {
                // a card that triggers from a hand or library (a miracle, say) is not named until it is shown
                let unseen = matches!(t.ctx.source.zone, Zone::Hand | Zone::Library);
                let source = Arc::clone(&t.ctx.source);
                let aimed: Vec<Target> = steps.iter().flat_map(|s| &s.targets).copied().collect();
                // Java: `Card.setSplitStateToPlayAbility`, which does nothing on the battlefield. Its AI does not
                // get there: `ComputerUtil.playStack`
                let card = self.card(t.ctx.source.obj.id);
                let people = io[self.who_decides(p)].settles_triggers(self, p);
                if people
                    && card.zone == Zone::Exile
                    && card.face == Face::FaceDown
                    && self.is_current(t.ctx.source.obj)
                {
                    self.show_face(t.ctx.source.obj.id, Face::Original);
                }
                let (text, tag) = (t.trigger.text.clone(), t.trigger.tag);
                let said_text = if self.log.is_some() { crate::log::with_modes(&text, &steps) } else { String::new() };
                let item = StackItem {
                    spell: None,
                    lost_card: false,
                    ctx: t.ctx,
                    steps,
                    trigger: Some(t.trigger),
                    loyalty: false,
                    tag,
                    exhaust: false,
                    power_up: false,
                    bare: false,
                    text,
                };
                if self.ends_in_a_draw(&item) {
                    return Ok(true);
                }
                self.stack.push(item);
                self.show_stacked(io, p);
                // Java: `MagicStack.add` does not leave out triggered abilities
                if self.stack.last().is_some_and(|top| !self.lined_up.contains(&top.ctx.item)) {
                    self.number_top();
                }
                let key = self.stack.last().map_or(0, |top| top.ctx.item);
                self.note(Kind::Trigger, |s| {
                    let (id, name) = (source.obj.id, source.rules.name.as_str());
                    let who = s.g.those_who_know(id);
                    if unseen && !name.is_empty() && who.is_some() {
                        // the text of such a trigger names the card, too
                        let plain = said_text.replace(name, "this card");
                        let said = s.t("A card").verb("triggers").aimed(&aimed).detail(&plain).item(key);
                        let own = who.unwrap_or_default();
                        return said.own(own).named(id, name).verb("triggers").aimed(&aimed).item(key);
                    }
                    let said = if name.is_empty() { s.t("A face-down card") } else { s.named(id, name) };
                    said.verb("triggers").aimed(&aimed).detail(&said_text).item(key)
                });
                if let Some(top) = self.stack.last() {
                    let source = Arc::clone(&top.ctx.source);
                    let source = self.known(source.obj).unwrap_or(source);
                    self.stacked_event(TriggerType::SpellAbilityCast, source);
                }
                self.targets_event();
                self.dilemma_event();
            }
        }

        Ok(false)
    }
}
