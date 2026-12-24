//! How long things last that outlive the spell or ability they came from. Java: `phase/Phase`,
//! `SpellAbilityEffect.addUntilCommand` and the commands a `Card` runs when something happens to it.

use std::sync::Arc;

use crate::layers::Lasting;
use crate::rules::{CardRules, CounterKind, Duration, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Snap, Target};

/// What ends something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    EndOfTurn,
    /// The end of the turn after this one.
    EndOfNextTurn,
    EndOfCombat,
    /// The beginning of the next end step.
    EndStep,
    /// The beginning of this player's next turn, upkeep or end step.
    Turn(PlayerId),
    Upkeep(PlayerId),
    EndStepOf(PlayerId),
    /// The end of this player's untap step.
    UntapOver(PlayerId),
    /// The end of this player's next upkeep. Only counts once `armed`, which happens at the end of the upkeep that
    /// it began in. Java: `Phase.registerUntilEnd`.
    EndOfUpkeepOf {
        player: PlayerId,
        armed: bool,
    },
    TurnedDown(Obj),
    /// The end of this player's next turn. Only counts once `armed`, which happens at the end of
    /// the turn it began in if that is the player's own.
    EndOfTurnOf {
        player: PlayerId,
        armed: bool,
    },
    /// State-based actions have been checked.
    StateActions,
    /// The end of combat in this player's next turn after this one.
    EndOfCombatOf {
        player: PlayerId,
        after: u32,
    },
    Leaves(Obj),
    PhasesOut(Obj),
    /// Someone else gets control of it.
    ControlOf(Obj),
    Untaps(Obj),
    TurnsUp(Obj),
    Unattached(Obj, CardId),
    /// It stops being suspected.
    Absolved(Obj),
    /// Nothing, not even a move to another zone.
    Never,
}

impl Game {
    /// What ends something that starts now, or `None` if it cannot even start.
    pub(crate) fn until(&self, duration: Duration, ctx: &Ctx) -> Option<Vec<Until>> {
        self.until_of(duration, ctx, ctx.you)
    }

    /// The same where "your" is another player. Java: `SpellAbilityEffect.checkValidDuration` and
    /// `addUntilCommand`.
    pub(crate) fn until_of(&self, duration: Duration, ctx: &Ctx, you: PlayerId) -> Option<Vec<Until>> {
        let o = ctx.source.obj;
        let host = self.card(o.id);
        // a spell that is about to become a permanent counts already
        let exists = self.is_current(o) && matches!(host.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Stack);
        let there = exists && host.zone != Zone::PhasedOut;
        let yours = host.controller == ctx.you;
        let until = match duration {
            Duration::EndOfTurn => vec![Until::EndOfTurn],
            Duration::EndOfNextTurn => vec![Until::EndOfNextTurn],
            Duration::Permanent => Vec::new(),
            Duration::Perpetual => vec![Until::Never],
            Duration::EndOfCombat => vec![Until::EndOfCombat],
            Duration::NextEndStep => vec![Until::EndStep],
            Duration::YourNextTurn => vec![Until::Turn(you)],
            Duration::YourNextUpkeep => vec![Until::Upkeep(you)],
            Duration::YourNextEndStep => vec![Until::EndStepOf(you)],
            Duration::EndOfYourNextUntap => vec![Until::UntapOver(you)],
            Duration::EndOfYourNextUpkeep => {
                vec![Until::EndOfUpkeepOf { player: you, armed: self.phase != crate::rules::Phase::Upkeep }]
            }
            // what enters as something is not there yet
            Duration::FaceUp => vec![Until::TurnedDown(o), Until::TurnedDown(Obj { stay: o.stay + 1, ..o })],
            Duration::EndOfYourNextTurn => vec![Until::EndOfTurnOf { player: you, armed: self.active != you }],
            Duration::HostLeaves if exists => vec![Until::Leaves(o)],
            Duration::HostLeavesOrEndOfTurn if exists => vec![Until::Leaves(o), Until::EndOfTurn],
            Duration::HostLeavesOrEndOfCombat if exists => vec![Until::Leaves(o), Until::EndOfCombat],
            Duration::ControlLost if exists && yours => vec![Until::Leaves(o), Until::ControlOf(o)],
            Duration::WhileThere if there => vec![Until::Leaves(o), Until::PhasesOut(o)],
            Duration::WhileControlled if there && yours => {
                vec![Until::Leaves(o), Until::PhasesOut(o), Until::ControlOf(o)]
            }
            Duration::WhileTapped if there && host.tapped => {
                vec![Until::Leaves(o), Until::PhasesOut(o), Until::Untaps(o)]
            }
            // phasing out does not end it. Java: `SpellAbilityEffect.addUntilCommand`
            // `Animate` adds which card
            Duration::WhileFaceDown => Vec::new(),
            Duration::WhileTargetTapped => {
                let target = ctx.targets.iter().find_map(|t| if let Target::Card(o) = t { Some(*o) } else { None })?;
                if !self.on_battlefield(target) || !self.card(target.id).tapped {
                    return None;
                }
                vec![Until::Leaves(target), Until::Untaps(target)]
            }
            Duration::StateActions => vec![Until::StateActions],
            Duration::EndOfCombatYourNextTurn => vec![Until::EndOfCombatOf { player: you, after: self.turn }],
            Duration::WhileAttached if there => {
                vec![Until::Leaves(o), Until::PhasesOut(o), Until::Unattached(o, host.attached_to?)]
            }
            _ => return None,
        };
        Some(until)
    }

    /// Ends the changes and the effects in the command zone that last until this.
    pub(crate) fn end(&mut self, now: impl Fn(&Until) -> bool) {
        for id in self.cards_in(Zone::Command) {
            if self.card(id).until.iter().any(&now) {
                self.end_effect(id);
            }
        }
        let over: Vec<_> = self.lasting.extract_if(.., |l| l.until.iter().any(&now)).collect();
        self.forget_copies(over);
    }

    /// At the end of a turn, "until the end of your next turn" starts to count.
    pub(crate) fn end_of_turn(&mut self) {
        let active = self.active;
        self.ignoring.clear();
        self.ignoring_players.clear();
        self.end(|u| matches!(u, Until::EndOfTurn) || *u == Until::EndOfTurnOf { player: active, armed: true });
        for u in self.everything_lasting() {
            match u {
                Until::EndOfTurnOf { player, armed } if *player == active => *armed = true,
                Until::EndOfNextTurn => *u = Until::EndOfTurn,
                _ => {}
            }
        }
    }

    /// At the end of a player's upkeep.
    pub(crate) fn end_of_upkeep(&mut self, p: PlayerId) {
        self.end(|u| *u == Until::EndOfUpkeepOf { player: p, armed: true });
        for u in self.everything_lasting() {
            if let Until::EndOfUpkeepOf { player, armed } = u
                && *player == p
            {
                *armed = true;
            }
        }
    }

    /// Whether this permanent has not left, though it may be phased out.
    pub(crate) fn has_stayed(&self, o: Obj) -> bool {
        self.is_current(o) && matches!(self.card(o.id).zone, Zone::Battlefield | Zone::PhasedOut)
    }

    /// Whether a permanent has a counter of this kind.
    pub(crate) fn still_has(&self, t: Target, kind: &CounterKind) -> bool {
        matches!(t, Target::Card(o) if self.card(o.id).zone == Zone::Battlefield
            && self.card(o.id).counters.iter().any(|(k, n)| k == kind && *n > 0))
    }

    fn everything_lasting(&mut self) -> impl Iterator<Item = &mut Until> {
        let changes = self.lasting.iter_mut().flat_map(|l| &mut l.until);
        changes.chain(self.cards.iter_mut().flat_map(|c| &mut c.until))
    }

    /// Ends what depends on a permanent that has left, untapped or come loose.
    pub(crate) fn end_stale(&mut self) {
        let effects = self.players.iter().flat_map(|p| &p.command).any(|id| {
            let card = self.card(*id);
            !card.until.is_empty() || card.needs_counter.is_some() || card.about_entered
        });
        if self.lasting.is_empty() && !effects {
            return;
        }
        for id in self.cards_in(Zone::Command) {
            if self.card(id).about_entered {
                // Java: `GameAction.cleanStaticEffect`, a command for when that very permanent leaves
                let mut memory = self.card(id).remembered.clone();
                memory.retain(|t| !matches!(t, Target::Card(o) if !self.has_stayed(*o)));
                let over = memory.is_empty();
                self.card_mut(id).remembered = memory;
                if over {
                    self.end_effect(id);
                }
            }
            if let Some(kind) = self.card(id).needs_counter.clone() {
                // Java: `addForgetCounterTrigger`. It goes on if what it remembered left with a player who lost
                let mut memory = self.card(id).remembered.clone();
                let before = memory.len();
                // what has left did not lose its counters there, so it is still remembered
                let left = |t: &Target| matches!(t, Target::Card(o) if !self.has_stayed(*o));
                memory.retain(|t| left(t) || self.still_has(*t, &kind));
                let over = memory.is_empty() && before > 0;
                self.card_mut(id).remembered = memory;
                if over {
                    self.end_effect(id);
                }
            }
        }
        let stale = |g: &Self, u: &Until| match u {
            Until::Leaves(o) => {
                !g.is_current(*o) || !matches!(g.card(o.id).zone, Zone::Battlefield | Zone::PhasedOut | Zone::Stack)
            }
            Until::Untaps(o) => !g.card(o.id).tapped,
            Until::Unattached(o, to) => g.card(o.id).attached_to != Some(*to),
            _ => false,
        };
        for id in self.cards_in(Zone::Command) {
            if self.card(id).until.iter().any(|u| stale(self, u)) {
                self.end_effect(id);
            }
        }
        let lasting = std::mem::take(&mut self.lasting);
        let goes = |l: &Lasting| {
            l.until.iter().any(|u| stale(self, u))
                || l.players.is_empty() && !l.affected.iter().any(|o| l.is_about(self, *o))
        };
        let (over, kept) = lasting.into_iter().partition(goes);
        self.lasting = kept;
        self.forget_copies(over);
    }

    /// A spell that becomes a permanent is still the same card for what lasts as long as it does.
    pub(crate) fn follow_host(&mut self, old: Obj, new: Obj) {
        for u in self.everything_lasting() {
            match u {
                Until::Leaves(o) | Until::PhasesOut(o) | Until::Untaps(o) | Until::ControlOf(o) if *o == old => {
                    *o = new;
                }
                _ => {}
            }
        }
    }

    /// Puts an effect into the command zone. Java: `SpellAbilityEffect.createEffect`.
    pub(crate) fn add_effect(
        &mut self,
        rules: Arc<CardRules>,
        you: PlayerId,
        from: &Arc<Snap>,
        until: Vec<Until>,
    ) -> CardId {
        // an ability that something else gave is still the card's own
        let name = rules.name.replace("CARDNAME", &from.rules.name);
        let rules = if name == rules.name { rules } else { Arc::new(CardRules { name, ..CardRules::clone(&rules) }) };
        let id = self.create(rules, you, Zone::Command, false);
        let (time, turn, made_during) = (self.tick(), self.turn, self.resolving);
        let made_by = self.resolving_item.clone();
        let card = self.card_mut(id);
        (card.effect_of, card.made_by) = (Some(Arc::clone(from)), made_by);
        card.until = until;
        (card.timestamp, card.entered_turn, card.made_during) = (time, turn, made_during);
        self.player_mut(you).command.push(id);
        id
    }

    /// Takes an effect out of the game. What it remembers stays known to its abilities.
    pub(crate) fn end_effect(&mut self, id: CardId) {
        if self.card(id).zone == Zone::Command && self.card(id).effect_of.is_some() {
            // it can be with another player since its owner left
            self.players.iter_mut().for_each(|p| p.command.retain(|c| *c != id));
            let card = self.card_mut(id);
            card.zone = Zone::Nowhere;
            card.until.clear();
        }
    }
}
