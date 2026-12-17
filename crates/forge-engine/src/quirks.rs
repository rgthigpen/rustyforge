//! Static abilities that only one or two cards have. Java: the smaller classes in `staticability`.

use std::cell::Cell;

use forge_cards::StaticMode;

use crate::cost::{Bill, Of};
use crate::lower::{Lower, Lowered, Reader};
use crate::rules::{Activated, Amount, Filter, SaFilter};
use crate::state::{Game, PlayerId, Snap};
use crate::statics::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quirk {
    CantBeCopied,
    CantPhaseIn,
    CantPhaseOut,
    /// Combat damage is the opposite of the power.
    NegatesPower,
    /// Counters stay on it wherever it goes, except to hands and libraries.
    CountersRemain,
    AttacksUntapped,
    BlocksTapped,
    /// Adapts whatever counters there are on it.
    Adapts,
    /// The player's card can block the others as if it had reach.
    ReachesFlyers,
    NeverMonarch,
    /// As a source of damage it has no color.
    ColorlessSource,
    CantTransform,
    MoreDevotion,
    DrawsFromBottom,
    /// Flips twice as many coins and ignores half of them.
    MoreCoins,
    /// Wins flips without a coin.
    WinsFlips,
    IgnoresShroud,
    /// Takes damage as poison counters.
    TakesPoison,
    /// Deals damage to creatures as -1/-1 counters.
    Withers,
    ManaBurns,
    /// Looks at more cards when surveilling, if it wants to.
    SurveilsMore,
    /// Such abilities can be activated more often. Java: `StaticAbilityAdditionalActivations`.
    ActivatesMore,
    /// Can keep permanents with echo without paying.
    FreeEcho,
    /// It stays day, or night.
    StaysDay,
    StaysNight,
    /// Planeswalkers stay without loyalty. Java: `StaticAbilityIgnoreZeroLoyalty`.
    NeedsNoLoyalty,
    /// Radiation gives life instead of taking it.
    LivesOnRadiation,
    /// Java: `StaticAbilityTurnPhaseReversed`.
    PhasesReversed,
    TurnsReversed,
    /// Cannot be returned for "beam me up", or only not if this card has given that.
    StaysWhenBeamed,
    StaysWhenItBeams,
}

/// Filters that are left out match everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Oddity {
    pub quirk: Quirk,
    pub card: Option<Filter>,
    /// A second card that it is about.
    pub other: Option<Filter>,
    pub who: Option<Filter>,
    pub abilities: Vec<SaFilter>,
    /// The limit that it raises to this, and by how much it raises it.
    pub least: Option<Amount>,
    pub more: Option<Amount>,
}

impl Oddity {
    pub fn new(quirk: Quirk) -> Self {
        let abilities = Vec::new();
        Self { quirk, card: None, other: None, who: None, abilities, least: None, more: None }
    }
}

impl Lower<'_> {
    /// `None` if this mode is not one of them.
    pub(crate) fn quirk(self, mode: StaticMode, r: &Reader<'_>) -> Lowered<Option<Rule>> {
        use StaticMode as M;
        let filter = |key: &str| r.get(key).map(|f| self.filter(f)).transpose();
        let amount = |key: &str| r.get(key).map(|n| self.amount(n)).transpose();
        let mut odd = Oddity::new(Quirk::CantBeCopied);
        odd.quirk = match mode {
            M::CantBeCopied => Quirk::CantBeCopied,
            M::CantPhaseIn => Quirk::CantPhaseIn,
            M::CantPhaseOut => Quirk::CantPhaseOut,
            M::CombatDamageNegatePower => Quirk::NegatesPower,
            M::CountersRemain => Quirk::CountersRemain,
            M::AttackVigilance => Quirk::AttacksUntapped,
            M::BlockTapped => Quirk::BlocksTapped,
            M::CanAdapt => Quirk::Adapts,
            M::CanBlockIfReach => Quirk::ReachesFlyers,
            M::CantBecomeMonarch => Quirk::NeverMonarch,
            M::ColorlessDamageSource => Quirk::ColorlessSource,
            M::CantTransform => Quirk::CantTransform,
            M::Devotion => Quirk::MoreDevotion,
            M::DrawFromBottom => Quirk::DrawsFromBottom,
            M::FlipCoinDoubler => Quirk::MoreCoins,
            M::FlipCoinMod => {
                if !r.flag("Result")? {
                    return Err("param FlipCoinMod without Result".to_owned());
                }
                Quirk::WinsFlips
            }
            M::IgnoreShroud => Quirk::IgnoresShroud,
            M::InfectDamage => Quirk::TakesPoison,
            M::WitherDamage => Quirk::Withers,
            M::ManaBurn => Quirk::ManaBurns,
            M::SurveilNum => Quirk::SurveilsMore,
            M::Activations => Quirk::ActivatesMore,
            M::CantChangeDayTime => match r.need("NewTime")? {
                "Night" => Quirk::StaysDay,
                "Day" => Quirk::StaysNight,
                other => return Err(r.bad("NewTime", other)),
            },
            M::IgnorePlaneswalkerZeroLoyaltyRule => Quirk::NeedsNoLoyalty,
            M::GainLifeRadiation => Quirk::LivesOnRadiation,
            M::PhaseReversed => Quirk::PhasesReversed,
            M::TurnReversed => Quirk::TurnsReversed,
            M::CantBeBeamedUp => match r.get("ValidSA") {
                None => Quirk::StaysWhenBeamed,
                Some("Spell.KeywordSource") => Quirk::StaysWhenItBeams,
                Some(sa) => return Err(r.bad("ValidSA", sa)),
            },
            _ => return Ok(None),
        };
        match odd.quirk {
            Quirk::ReachesFlyers => {
                (odd.card, odd.other) = (filter("ValidBlocker")?, filter("ValidAttacker")?);
            }
            Quirk::IgnoresShroud => {
                (odd.card, odd.who) = (filter("ValidEntity")?, filter("Activator")?);
            }
            Quirk::TakesPoison => odd.who = filter("ValidTarget")?,
            Quirk::MoreDevotion => {
                (odd.who, odd.more) = (filter("ValidPlayer")?, amount("Value")?);
            }
            Quirk::SurveilsMore => {
                // nobody has to
                if !r.flag("Optional")? {
                    return Err("param SurveilNum without Optional".to_owned());
                }
                (odd.who, odd.more) = (filter("ValidPlayer")?, Some(self.amount(r.need("Num")?)?));
            }
            Quirk::ActivatesMore => {
                (odd.least, odd.more) = (amount("MinLimit")?, amount("Additional")?);
                (odd.card, odd.who) = (filter("ValidCard")?, filter("ValidPlayer")?);
                let abilities = r.get("ValidSA").into_iter().flat_map(|list| list.split(','));
                odd.abilities = abilities.map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?;
            }
            _ => (odd.card, odd.who) = (filter("ValidCard")?, filter("ValidPlayer")?),
        }
        Ok(Some(Rule::Odd(Box::new(odd))))
    }
}

impl Game {
    /// Whether an ability like that is about this card and this player.
    pub(crate) fn is_odd(&self, quirk: Quirk, card: Option<&Snap>, who: Option<PlayerId>) -> bool {
        self.is_odd_towards(quirk, card, None, who)
    }

    /// The card may say it itself, wherever it is.
    pub(crate) fn is_odd_towards(
        &self,
        quirk: Quirk,
        card: Option<&Snap>,
        other: Option<&Snap>,
        who: Option<PlayerId>,
    ) -> bool {
        let kind = |r: &Rule| matches!(r, Rule::Odd(odd) if odd.quirk == quirk);
        self.knows(kind)
            && self.any_law(card.map(|c| c.obj.id), |rule, ctx| {
                let Rule::Odd(odd) = rule else { return false };
                odd.quirk == quirk
                    && card.is_none_or(|c| self.fits(&odd.card, c, ctx))
                    && other.is_none_or(|c| self.fits(&odd.other, c, ctx))
                    && who.is_none_or(|p| self.fits_player(&odd.who, p, ctx))
            })
    }

    /// Everything that abilities like that add for this player, and how many there are.
    pub(crate) fn odd_sum(&self, quirk: Quirk, p: PlayerId) -> (i32, i32) {
        let (mut sum, mut count) = (0, 0);
        self.each_law(
            |r| matches!(r, Rule::Odd(odd) if odd.quirk == quirk),
            |rule, ctx| {
                if let Rule::Odd(odd) = rule
                    && self.fits_player(&odd.who, p, ctx)
                {
                    sum += odd.more.as_ref().map_or(1, |n| self.amount(n, ctx, &[]));
                    count += 1;
                }
            },
        );
        (sum, count)
    }

    /// How often an ability can be activated that has a limit of this many times.
    pub(crate) fn activation_limit(&self, p: PlayerId, card: &Snap, a: &Activated, limit: u32) -> u32 {
        let kind = |r: &Rule| matches!(r, Rule::Odd(odd) if odd.quirk == Quirk::ActivatesMore);
        if !self.knows(kind) {
            return limit;
        }
        let own = self.ctx(card.obj.id);
        let bill = Bill { ctx: &own, payer: p, of: Of::Ability(a), steps: None };
        let (mut least, mut more) = (i32::try_from(limit).unwrap_or(i32::MAX), 0);
        let endless = Cell::new(false);
        self.each_law(kind, |rule, ctx| {
            let Rule::Odd(odd) = rule else { return };
            let about = self.fits(&odd.card, card, ctx)
                && self.fits_player(&odd.who, p, ctx)
                && (odd.abilities.is_empty() || odd.abilities.iter().any(|f| self.sa_matches(f, &bill, ctx)));
            if !about {
                return;
            }
            if let Some(n) = &odd.least {
                let n = self.amount(n, ctx, &[]);
                endless.set(endless.get() || n == -1);
                least = least.max(n);
            }
            more += odd.more.as_ref().map_or(0, |n| self.amount(n, ctx, &[]));
        });
        if endless.get() { u32::MAX } else { u32::try_from(least + more).unwrap_or(0) }
    }
}
