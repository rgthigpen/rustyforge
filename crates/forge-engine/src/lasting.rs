//! How long things last that outlive the spell or ability they came from. Java: `phase/Phase`,
//! `SpellAbilityEffect.addUntilCommand` and the commands a `Card` runs when something happens to it.

use std::sync::Arc;

use crate::lower::Lowered;
use crate::rules::{CardRules, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Snap};

/// A duration as a script has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Forever,
    EndOfTurn,
    EndOfCombat,
    ThisTurnAndNext,
    YourNextTurn,
    YourNextUpkeep,
    YourNextEndStep,
    EndOfYourNextUntap,
    EndOfYourNextTurn,
    HostLeaves,
    HostLeavesOrEndOfTurn,
    HostLeavesOrEndOfCombat,
    /// While you control the card and it stays on the battlefield.
    HostYours,
    HostUntaps,
}

impl Span {
    pub(crate) fn parse(text: Option<&str>) -> Lowered<Self> {
        Ok(match text {
            None | Some("EndOfTurn" | "UntilEndOfTurn" | "End of Turn") => Self::EndOfTurn,
            Some("Permanent") => Self::Forever,
            Some("UntilEndOfCombat") => Self::EndOfCombat,
            Some("ThisTurnAndNextTurn") => Self::ThisTurnAndNext,
            Some("UntilYourNextTurn") => Self::YourNextTurn,
            Some("UntilYourNextUpkeep") => Self::YourNextUpkeep,
            Some("UntilYourNextEndStep") => Self::YourNextEndStep,
            Some("UntilTheEndOfYourNextUntap") => Self::EndOfYourNextUntap,
            Some("UntilTheEndOfYourNextTurn") => Self::EndOfYourNextTurn,
            Some("UntilHostLeavesPlay" | "AsLongAsInPlay") => Self::HostLeaves,
            Some("UntilHostLeavesPlayOrEOT") => Self::HostLeavesOrEndOfTurn,
            Some("UntilHostLeavesPlayOrEndOfCombat") => Self::HostLeavesOrEndOfCombat,
            Some("AsLongAsControl" | "UntilLoseControlOfHost") => Self::HostYours,
            Some("UntilUntaps") => Self::HostUntaps,
            Some(d) => return Err(format!("duration {d}")),
        })
    }

    fn needs_host(self) -> bool {
        matches!(
            self,
            Self::HostLeaves
                | Self::HostLeavesOrEndOfTurn
                | Self::HostLeavesOrEndOfCombat
                | Self::HostYours
                | Self::HostUntaps
        )
    }
}

/// The moment something is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// With the damage, in this turn's cleanup step.
    Cleanup,
    /// In the next cleanup step after this one.
    NextCleanup,
    /// In the cleanup step of this player's turn. `now` is false while the turn has to be a later one.
    CleanupOf {
        player: PlayerId,
        now: bool,
    },
    CombatEnds,
    TurnOf(PlayerId),
    UpkeepOf(PlayerId),
    EndStepOf(PlayerId),
    UntapOver(PlayerId),
    Leaves(Obj),
    Untaps(Obj),
    NotControlledBy(Obj, PlayerId),
}

/// An effect in the command zone and when it goes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Until {
    pub when: When,
    pub effect: CardId,
}

impl Game {
    /// Whether something with this duration can begin at all. Java: `checkValidDuration`.
    pub(crate) fn can_begin(&self, span: Span, ctx: &Ctx) -> bool {
        if !span.needs_host() {
            return true;
        }
        let host = self.card(ctx.source.obj.id);
        self.is_current(ctx.source.obj)
            && matches!(host.zone, Zone::Battlefield | Zone::Stack)
            && (span != Span::HostYours || host.controller == ctx.you)
            && (span != Span::HostUntaps || host.tapped)
    }

    /// Ends an effect when the time has come. Java: `addUntilCommand`.
    pub(crate) fn end_later(&mut self, effect: CardId, span: Span, ctx: &Ctx, you: PlayerId) {
        let host = ctx.source.obj;
        let when: &[When] = match span {
            Span::Forever => &[],
            Span::EndOfTurn => &[When::Cleanup],
            Span::EndOfCombat => &[When::CombatEnds],
            Span::ThisTurnAndNext => &[When::NextCleanup],
            Span::YourNextTurn => &[When::TurnOf(you)],
            Span::YourNextUpkeep => &[When::UpkeepOf(you)],
            Span::YourNextEndStep => &[When::EndStepOf(you)],
            Span::EndOfYourNextUntap => &[When::UntapOver(you)],
            Span::EndOfYourNextTurn => &[When::CleanupOf { player: you, now: self.active != you }],
            Span::HostLeaves => &[When::Leaves(host)],
            Span::HostLeavesOrEndOfTurn => &[When::Leaves(host), When::Cleanup],
            Span::HostLeavesOrEndOfCombat => &[When::Leaves(host), When::CombatEnds],
            Span::HostYours => &[When::Leaves(host), When::NotControlledBy(host, you)],
            Span::HostUntaps => &[When::Leaves(host), When::Untaps(host)],
        };
        self.until.extend(when.iter().map(|when| Until { when: *when, effect }));
    }

    /// This moment has come.
    pub(crate) fn moment(&mut self, now: When) {
        self.moments(|when| when == now);
    }

    fn moments(&mut self, come: impl Fn(When) -> bool) {
        let (over, left) = std::mem::take(&mut self.until).into_iter().partition(|u| come(u.when));
        self.until = left;
        let over: Vec<Until> = over;
        for u in over {
            self.end_effect(u.effect);
        }
    }

    /// Everything that ends in the cleanup step of this player's turn.
    pub(crate) fn cleanup_effects(&mut self, active: PlayerId) {
        self.moments(|when| when == When::Cleanup || when == When::CleanupOf { player: active, now: true });
        for u in &mut self.until {
            match &mut u.when {
                When::CleanupOf { player, now } if *player == active => *now = true,
                when @ When::NextCleanup => *when = When::Cleanup,
                _ => {}
            }
        }
    }

    /// What lasts as long as someone controls a card.
    pub(crate) fn check_control(&mut self) {
        let lost = |u: &Until| matches!(u.when, When::NotControlledBy(o, p) if self.card(o.id).controller != p);
        if self.until.iter().any(lost) {
            let controllers: Vec<_> = self.cards.iter().map(|c| c.controller).collect();
            self.moments(|w| matches!(w, When::NotControlledBy(o, p) if controllers[o.id.0 as usize] != p));
        }
    }

    /// A spell that becomes a permanent is still the same card for what lasts as long as it does.
    pub(crate) fn follow_host(&mut self, old: Obj, new: Obj) {
        for u in &mut self.until {
            match &mut u.when {
                When::Leaves(o) | When::Untaps(o) | When::NotControlledBy(o, _) if *o == old => *o = new,
                _ => {}
            }
        }
    }

    /// Puts an effect into the command zone. Java: `SpellAbilityEffect.createEffect`.
    pub(crate) fn add_effect(&mut self, rules: Arc<CardRules>, you: PlayerId, from: &Arc<Snap>) -> CardId {
        // an ability that something else gave is still the card's own
        let name = rules.name.replace("CARDNAME", &from.rules.name);
        let rules = if name == rules.name { rules } else { Arc::new(CardRules { name, ..CardRules::clone(&rules) }) };
        let id = self.create(rules, you, Zone::Command, false);
        let (time, turn, made_during) = (self.tick(), self.turn, self.resolving);
        let card = self.card_mut(id);
        card.effect_of = Some(Arc::clone(from));
        (card.timestamp, card.entered_turn, card.made_during) = (time, turn, made_during);
        self.player_mut(you).command.push(id);
        id
    }

    /// Takes an effect out of the game. What it remembers stays known to its abilities.
    pub(crate) fn end_effect(&mut self, id: CardId) {
        if self.card(id).zone == Zone::Command && self.card(id).effect_of.is_some() {
            let you = self.card(id).owner;
            self.player_mut(you).command.retain(|c| *c != id);
            self.card_mut(id).zone = Zone::Nowhere;
        }
    }
}
