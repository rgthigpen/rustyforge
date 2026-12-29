//! Static abilities that forbid, allow or require something. They are asked each time it matters.
//! Java: the `staticability/StaticAbilityCant...` classes and their neighbours.

use std::sync::Arc;

use rf_cards::{StaticMode, TriggerType};

use crate::cost::{Bill, Of};
use crate::events::Happened;
use crate::lower::{Lower, Lowered, Reader, any_zones};
use crate::quirks::Quirk;
use crate::rules::{
    Activated, Amount, Cmp, Condition, Cost, CounterKind, Defined, Event, Extra, Face, Filter, Kw, Part, Pay, Pip,
    SaFilter, SpendAs, Static, TargetLimit, TargetSpec, Trigger, Way, Zone,
};
use crate::state::{AbilityKind, CardId, Cast, Cause, Ctx, Game, MovedTogether, PlayerId, Root, Snap, Step, Target};
use crate::still::{Host, Laws};
use crate::watched::{Key, Test, Thing};

#[derive(Clone, Debug, PartialEq)]
pub struct Law {
    pub rule: Rule,
    pub conditions: Vec<Condition>,
    /// Where its card has to be. `None` is the battlefield.
    pub zones: Option<Vec<Zone>>,
    /// What the controller of the enchanted creature can pay to ignore it. Java: `IgnoreEffectCost`.
    /// What it costs to ignore it for a turn, and which players can do that. `None` is for the controller of what is
    /// enchanted.
    pub ignore: Option<Box<(Cost, Option<Filter>)>>,
}

/// What is done to a die that was rolled.
#[derive(Clone, Debug, PartialEq)]
pub enum Altered {
    Again,
    /// Its result goes up by this much, or down as well.
    By {
        amount: Amount,
        only_up: bool,
    },
    /// Its result becomes what the cost has written down under this name.
    Becomes(String),
}

impl Altered {
    /// Whether both are used at the same time: dice are rolled again first, then results change, then they are
    /// exchanged.
    pub(crate) fn is_like(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// An ability that lets somebody roll dice again, or change what they show. Java: `StaticAbilityRollDiceMod`.
#[derive(Clone, Debug, PartialEq)]
pub struct RollMod {
    pub how: Altered,
    /// Whose dice.
    pub players: Option<Filter>,
    pub cost: Option<Cost>,
    /// How often in a turn.
    pub limit: Option<i32>,
    /// How often for dice that are rolled together.
    pub per_roll: Option<usize>,
    /// One or more dice at once, and not only one.
    pub many: bool,
    /// All that it can be used for, and its controller has no choice.
    pub every: bool,
    /// Only for dice with this many sides.
    pub sides: Option<Amount>,
    /// Only for a result like this.
    pub result: Option<(Cmp, Amount)>,
    /// Who rolls it again, if not the one who rolled it.
    pub new_roller: Option<Defined>,
}

/// Filters that are left out match everything.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    RollMod(Box<RollMod>),
    CantAttack {
        card: Option<Filter>,
        whom: Option<Filter>,
        /// Not if this describes the defending player.
        unless: Option<Filter>,
        /// Not if it is the next opponent in the chosen direction, or if no direction was chosen.
        unless_nearest: bool,
    },
    CantBlock(Option<Filter>),
    /// Java: a keyword that players have. Nothing can be looked for in libraries, or only in the player's own
    /// one by what that player controls.
    CantSearch {
        who: Option<Filter>,
        own: bool,
    },
    /// Only that many cards on top of a library are searched.
    SearchesTop(Option<Filter>, usize),
    CantBlockBy {
        attacker: Option<Filter>,
        blocker: Option<Filter>,
        /// The attacker as the blocker sees it.
        relative: Option<Filter>,
        defender: Option<Filter>,
        /// The blocker as the attacker sees it.
        blocker_relative: Option<Filter>,
    },
    /// Creatures can be blocked as though they didn't have landwalk.
    IgnoreLandwalk {
        attacker: Option<Filter>,
        blocker: Option<Filter>,
        keyword: Option<String>,
    },
    /// Maybe only certain players.
    MustAttack {
        creature: Option<Filter>,
        whom: Option<Defined>,
    },
    /// It can attack despite defender.
    CanAttack {
        card: Option<Filter>,
        whom: Option<Filter>,
    },
    MinMaxBlockers {
        card: Option<Filter>,
        /// All creatures of the defending player have to block it, or none.
        everyone: bool,
        min: Option<Amount>,
        max: Option<Amount>,
    },
    NoCombatDamage(Option<Filter>),
    /// Creatures that assign damage equal to their toughness.
    DamageByToughness(Option<Filter>),
    CantBeCast {
        card: Option<Filter>,
        who: Option<Filter>,
        from: Option<Vec<Zone>>,
        /// Only when they could not cast a sorcery.
        unless_sorcery_time: bool,
        /// Only once they have cast this many such spells this turn.
        after: Option<usize>,
        /// Only with a larger mana value than they have such permanents, or turns begun.
        above: Option<Above>,
    },
    CantPlayLand {
        card: Option<Filter>,
        who: Option<Filter>,
        from: Option<Vec<Zone>>,
    },
    CastWithFlash {
        card: Option<Filter>,
        who: Option<Filter>,
        /// Activated abilities instead of spells.
        abilities: Vec<SaFilter>,
        /// Only spells that are cast like this.
        only: Option<FlashIf>,
    },
    CantActivate {
        card: Option<Filter>,
        who: Option<Filter>,
        zones: Option<Vec<Zone>>,
        /// One of these, unless there are none.
        abilities: Vec<SaFilter>,
    },
    CantTarget {
        what: Option<Filter>,
        source: Option<Filter>,
        who: Option<Filter>,
        zones: Option<Vec<Zone>>,
        kind: Option<AbilityFilter>,
        /// Only spells and abilities that can target nothing but this, as their script says.
        only: Option<String>,
    },
    /// Abilities of these cards trigger once more.
    TriggersAgain(Box<AboutTriggers>),
    /// Abilities do not trigger.
    NoTriggers(Box<AboutTriggers>),
    /// Permanents that also untap in the untap steps of these players.
    UntapsWithOthers {
        card: Option<Filter>,
        who: Option<Filter>,
    },
    /// It can assign combat damage as though it weren't blocked, or always does.
    AsUnblocked {
        card: Option<Filter>,
        optional: bool,
    },
    MustBlock(Option<Filter>),
    /// Every creature of this kind that can block the source does. Java: the keyword `MustBeBlockedByAll`.
    LuresAll(Filter),
    /// One of this kind blocks the source if able. Java: the keyword `MustBeBlockedBy`.
    LuresOne(Filter),
    CantSacrifice {
        card: Option<Filter>,
        because: Because,
    },
    CantExile {
        card: Option<Filter>,
        because: Because,
    },
    /// Such abilities can be activated for this instead of what they cost.
    AbilityCost {
        ability: SaFilter,
        card: Option<Filter>,
        player: Option<Filter>,
        cost: Box<Cost>,
    },
    /// These can be plotted from where they are.
    PlotZone(Option<Filter>),
    /// Players can foretell cards in the turns of others too.
    ForetellAnyTurn {
        player: Option<Filter>,
        card: Option<Filter>,
    },
    /// These players don't discard because of a spell or ability of one of those that is resolving.
    CantDiscard {
        player: Option<Filter>,
        by: Option<Filter>,
    },
    /// Loyalty abilities of these can be activated twice a turn.
    TwiceLoyal(Option<Filter>),
    /// Or so many times more, with `true` only the one whose effect this is.
    LoyalAgain(Option<Filter>, Amount, bool),
    /// These can't be attached to those.
    CantAttach {
        card: Option<Filter>,
        to: Option<Filter>,
        except: Option<Filter>,
        /// The exception only means that what is attached already stays.
        only_stays: bool,
        /// What cannot be attached, seen from what it would be attached to.
        relative: Option<Filter>,
    },
    /// Nobody else can get control of it.
    CantGainControl(Option<Filter>),
    MaxCounter {
        card: Option<Filter>,
        kind: Option<CounterKind>,
        most: Amount,
    },
    CantPutCounter {
        card: Option<Filter>,
        /// On these instead.
        player: Option<Filter>,
        kind: Option<CounterKind>,
    },
    CantGainLife(Option<Filter>),
    CantVenture(Option<Filter>),
    /// They can't draw more than this many cards in a turn.
    DrawLimit {
        who: Option<Filter>,
        most: i32,
    },
    BlocksShadow {
        attacker: Option<Filter>,
        blocker: Option<Filter>,
    },
    /// No more than this many can attack each combat, or attack such a player or planeswalker.
    AttackLimit {
        defender: Option<Filter>,
        most: Amount,
    },
    /// No more than this many creatures of such a player can block each combat.
    BlockLimit {
        defender: Option<Filter>,
        most: Amount,
    },
    AttacksAsIfHaste {
        card: Option<Filter>,
        whom: Option<Filter>,
    },
    /// If one of these attacks, all of the others do.
    AttackTogether {
        card: Option<Filter>,
        others: Option<Filter>,
    },
    /// Such a player attacks with something, and attacks such a player if that is set.
    PlayerMustAttack {
        who: Option<Filter>,
        whom: Option<Filter>,
    },
    /// Opponents have to target one of these if they can.
    MustTarget(Filter),
    /// Hexproof of this does not stop them.
    IgnoreHexproof {
        what: Option<Filter>,
        who: Option<Filter>,
    },
    /// Damage on these stays in the cleanup step.
    KeepsDamage(Option<Filter>),
    NoLegendRule(Option<Filter>),
    CantLoseLife(Option<Filter>),
    CantPayLife(Option<Filter>, Because),
    CantRegenerate(Option<Filter>),
    CantCrew(Option<Filter>),
    CantBeSuspected(Option<Filter>),
    /// These add something else than their power where creatures are tapped for that.
    TapPower {
        card: Option<Filter>,
        abilities: Vec<SaFilter>,
        value: TapPower,
    },
    /// Something that can be paid in addition while casting one of these.
    OffersExtra {
        card: Option<Filter>,
        player: Option<Filter>,
        extra: Extra,
        cost: Box<Cost>,
    },
    /// Only mana from such cards can be spent to cast the card itself, or only from others.
    ManaFrom {
        source: Filter,
        others: bool,
        /// Only if it is cast for its other cost.
        other_cost: bool,
    },
    /// Mana can be spent as though it were other mana.
    SpendAs {
        player: Option<Filter>,
        card: Option<Filter>,
        abilities: Vec<SaFilter>,
        how: SpendAs,
        /// The player is asked when they cast a spell, and it only counts if they agree.
        optional: bool,
    },
    CantPreventDamage {
        source: Option<Filter>,
        to: Option<Filter>,
        combat: Option<bool>,
    },
    /// What hardly any card says.
    Odd(Box<crate::quirks::Oddity>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TapPower {
    Toughness,
    More(Amount),
}

/// Which triggered abilities something is about, and what they trigger on.
#[derive(Clone, Debug, PartialEq)]
pub struct AboutTriggers {
    /// What was turned face up.
    turned: Option<Filter>,
    pub card: Option<Filter>,
    /// Kinds of events by their script names.
    pub modes: Option<Vec<String>>,
    pub cause: Option<Filter>,
    /// Who casts the spell that it is about.
    pub activator: Option<Filter>,
    /// Only ward.
    pub ward: bool,
    /// What dealt the damage, and whether that has to be combat damage.
    pub source: Option<Filter>,
    pub combat: Option<bool>,
    /// What becomes a target or is dealt damage.
    pub target: Option<Filter>,
    /// Who gains life.
    pub player: Option<Filter>,
    pub from: Option<Vec<Zone>>,
    pub to: Option<Vec<Zone>>,
    /// Where the card with the ability is.
    pub zones: Vec<Zone>,
}

/// When a spell can be cast as though it had flash.
#[derive(Clone, Debug, PartialEq)]
pub enum FlashIf {
    Targets(Filter),
    Paid(crate::rules::Extra),
    UpToX(i32),
}

/// What a mana value is compared with. Java: `cmcGT` in `StaticAbilityCantBeCast`.
#[derive(Clone, Debug, PartialEq)]
pub enum Above {
    Turns,
    Permanents(Filter),
}

/// Which spells and abilities something is about.
#[derive(Clone, Debug, PartialEq)]
pub struct AbilityFilter {
    pub spells: bool,
    pub activated: bool,
    pub triggered: bool,
    pub mana_abilities: bool,
}

impl AbilityFilter {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut out = Self { spells: false, activated: false, triggered: false, mana_abilities: true };
        for part in text.split(',') {
            match part.trim() {
                "Spell" => out.spells = true,
                "Activated" => out.activated = true,
                "Triggered" => out.triggered = true,
                "SpellAbility" => (out.spells, out.activated, out.triggered) = (true, true, true),
                "Activated.!ManaAbility" if !text.contains(',') => (out.activated, out.mana_abilities) = (true, false),
                _ => return None,
            }
        }
        Some(out)
    }

    pub(crate) fn matches(&self, kind: AbilityKind, mana: bool) -> bool {
        let right = match kind {
            AbilityKind::Spell => self.spells,
            AbilityKind::Activated => self.activated,
            AbilityKind::Triggered => self.triggered,
            AbilityKind::None => false,
        };
        right && (self.mana_abilities || !mana)
    }
}

/// What something can't be done because of. Java: `ValidCause$` and `ForCost$`.
#[derive(Clone, Debug, PartialEq)]
pub enum Because {
    Any,
    /// A spell or ability of one of these players that is resolving, or only a triggered one.
    EffectOf(Filter),
    TriggerOf(Filter),
    /// As the cost of such a spell or ability.
    CostOf(Vec<SaFilter>),
}

impl Lower<'_> {
    fn because(self, mode: StaticMode, r: &Reader<'_>) -> Lowered<Because> {
        Ok(match (r.get("ValidCause"), r.get("ForCost")) {
            (None, None) => Because::Any,
            (Some("SpellAbility.OppCtrl"), Some("False")) => Because::EffectOf(self.filter("Opponent")?),
            (Some("Triggered.YouCtrl"), Some("False")) => Because::TriggerOf(self.filter("You")?),
            (Some(causes), Some("True")) => {
                Because::CostOf(causes.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?)
            }
            _ => return Err(format!("param {mode} ValidCause")),
        })
    }

    /// The rules in a static ability, or `None` if one of its modes is something else.
    pub(crate) fn laws(
        self,
        modes: &[StaticMode],
        r: &Reader<'_>,
        conditions: &[Condition],
    ) -> Lowered<Option<Vec<Static>>> {
        use StaticMode as M;
        let filter = |key: &str| r.get(key).map(|f| self.filter(f)).transpose();
        let amount = |key: &str| r.get(key).map(|n| self.amount(n)).transpose();
        let zones = |key: &str| r.get(key).map(any_zones).transpose();
        let kind = || match r.get("ValidSA") {
            None => Ok(None),
            Some(text) => AbilityFilter::parse(text).map(Some).ok_or_else(|| format!("filter ability {text}")),
        };
        let at = match r.get("EffectZone") {
            Some("All") => Some(Vec::new()),
            z => z.map(any_zones).transpose()?,
        };
        let mut out = Vec::new();
        let modes = if *modes == [M::Continuous] {
            let who = filter("Affected");
            out.push(match r.peek("AddKeyword") {
                Some("CantSearchLibrary") => Rule::CantSearch { who: who?, own: false },
                Some("Spells and abilities you control can't cause you to search your library.") => {
                    Rule::CantSearch { who: who?, own: true }
                }
                Some("LimitSearchLibrary") => Rule::SearchesTop(who?, 4),
                Some("You may pay 0 rather than pay the echo cost for permanents you control.") => {
                    Rule::Odd(Box::new(crate::quirks::Oddity {
                        who: who?,
                        ..crate::quirks::Oddity::new(Quirk::FreeEcho)
                    }))
                }
                _ => return Ok(None),
            });
            r.get("AddKeyword");
            &[]
        } else {
            modes
        };
        for mode in modes {
            let rules = match mode {
                M::CantAttack => vec![Rule::CantAttack {
                    card: filter("ValidCard")?,
                    whom: filter("Target")?,
                    unless: r.get("UnlessDefender").map(|p| self.defender_is(p)).transpose()?,
                    unless_nearest: r.get("DefenderNotNearestToYouInChosenDirection").is_some(),
                }],
                M::CantBlock => vec![Rule::CantBlock(filter("ValidCard")?)],
                M::RollDiceReroll | M::RollDiceIncrement | M::RollDiceReplace => {
                    let cost = r.get("Cost").map(|c| self.extra(c)).transpose()?;
                    let every = r.get("Mandatory").is_some();
                    // one that has to be used is used for every die, once
                    if every != r.get("AsManyAsPossible").is_some() || every && r.get("ModsLimitPerEvent").is_none() {
                        return Err("param RollDice Mandatory".to_owned());
                    }
                    let how = match mode {
                        M::RollDiceReroll => Altered::Again,
                        M::RollDiceIncrement => Altered::By {
                            amount: self.amount(r.get("ByAmount").unwrap_or("1"))?,
                            only_up: r.get("CantDecrement").is_some(),
                        },
                        _ => {
                            let name = r.need("NewResult")?;
                            let writes = |p: &Part| matches!(&p.pay, Pay::StoredRoll { name: n, .. } if n == name);
                            if !cost.as_ref().is_some_and(|c| c.parts.iter().any(writes)) {
                                return Err(r.bad("NewResult", name));
                            }
                            Altered::Becomes(name.to_owned())
                        }
                    };
                    vec![Rule::RollMod(Box::new(RollMod {
                        how,
                        players: filter("ValidPlayer")?,
                        cost,
                        limit: r.get("ModsLimit").map(|n| n.parse().map_err(|_| r.bad("ModsLimit", n))).transpose()?,
                        per_roll: r
                            .get("ModsLimitPerEvent")
                            .map(|n| n.parse().map_err(|_| r.bad("ModsLimitPerEvent", n)))
                            .transpose()?,
                        many: r.get("OneOrMore").is_some(),
                        every,
                        sides: amount("Sides")?,
                        result: r.get("ValidResult").map(|t| self.compare(t)).transpose()?,
                        new_roller: r.get("NewRoller").map(|d| self.defined(d)).transpose()?,
                    }))]
                }
                M::CantBlockBy => {
                    // these parts of a filter can be overruled by other abilities
                    let blocker = r.get("ValidBlocker").unwrap_or_default();
                    if blocker.contains("withoutShadow") {
                        return Err("value CantBlockBy ValidBlocker$ withoutShadow".to_owned());
                    }
                    vec![Rule::CantBlockBy {
                        attacker: filter("ValidAttacker")?,
                        blocker: filter("ValidBlocker")?,
                        relative: filter("ValidAttackerRelative")?,
                        defender: filter("ValidDefender")?,
                        blocker_relative: filter("ValidBlockerRelative")?,
                    }]
                }
                M::IgnoreLandwalk => vec![Rule::IgnoreLandwalk {
                    attacker: filter("ValidAttacker")?,
                    blocker: filter("ValidBlocker")?,
                    keyword: r.get("ValidKeyword").map(str::to_owned),
                }],
                M::MustAttack => vec![Rule::MustAttack {
                    creature: filter("ValidCreature")?,
                    // who is attacking cannot be attacked, whether the script says so or not
                    whom: r.get("MustAttack").map(|d| self.defined(d.trim_end_matches(".!Active"))).transpose()?,
                }],
                M::CanAttackDefender => {
                    vec![Rule::CanAttack { card: filter("ValidCard")?, whom: filter("ValidAttacked")? }]
                }
                M::MinMaxBlocker => {
                    let everyone = r.get("Min") == Some("All");
                    vec![Rule::MinMaxBlockers {
                        card: filter("ValidCard")?,
                        everyone,
                        min: if everyone { None } else { amount("Min")? },
                        max: amount("Max")?,
                    }]
                }
                M::AssignNoCombatDamage => vec![Rule::NoCombatDamage(filter("ValidCard")?)],
                M::CombatDamageToughness => vec![Rule::DamageByToughness(filter("ValidCard")?)],
                M::CantBeCast => vec![Rule::CantBeCast {
                    card: filter("ValidCard")?,
                    who: filter("Caster")?,
                    from: zones("Origin")?,
                    unless_sorcery_time: r.get("OnlySorcerySpeed").is_some(),
                    after: match r.get("NumLimitEachTurn") {
                        None => None,
                        Some(n) => Some(n.parse().map_err(|_| r.bad("NumLimitEachTurn", n))?),
                    },
                    above: match r.get("cmcGT") {
                        None => None,
                        Some("Turns") => Some(Above::Turns),
                        Some(kind) => Some(Above::Permanents(self.filter(kind)?)),
                    },
                }],
                M::Panharmonicon | M::DisableTriggers => {
                    let modes = r.get("ValidMode").map(|m| m.split(',').map(str::to_owned).collect::<Vec<_>>());
                    let about = AboutTriggers {
                        turned: filter("ValidTurned")?,
                        card: filter("ValidCard")?,
                        cause: filter("ValidCause")?,
                        source: filter("ValidSource")?,
                        combat: r.get("CombatDamage").map(|v| v.eq_ignore_ascii_case("True")),
                        activator: filter("ValidActivator")?,
                        ward: match r.get("ValidTrigger") {
                            None => false,
                            Some("Triggered.Ward") => true,
                            Some(f) => return Err(r.bad("ValidTrigger", f)),
                        },
                        target: filter("ValidTarget")?,
                        player: filter("ValidPlayer")?,
                        from: zones("Origin")?,
                        to: zones("Destination")?,
                        modes,
                        zones: zones("ValidZone")?.unwrap_or_else(|| vec![Zone::Battlefield]),
                    };
                    if *mode != M::Panharmonicon && about.target.is_some() {
                        return Err("param DisableTriggers ValidTarget".to_owned());
                    }
                    let gains = about.modes.as_ref().is_some_and(|m| m[..] == ["LifeGained"]);
                    if about.player.is_some() && !(gains && *mode == M::Panharmonicon) {
                        return Err("param Panharmonicon ValidPlayer".to_owned());
                    }
                    vec![if *mode == M::Panharmonicon {
                        Rule::TriggersAgain(Box::new(about))
                    } else {
                        Rule::NoTriggers(Box::new(about))
                    }]
                }
                M::UntapOtherPlayer => {
                    vec![Rule::UntapsWithOthers { card: filter("ValidCard")?, who: filter("ValidPlayer")? }]
                }
                M::AssignCombatDamageAsUnblocked => {
                    vec![Rule::AsUnblocked { card: filter("ValidCard")?, optional: r.get("Optional").is_some() }]
                }
                M::CantAttach => vec![Rule::CantAttach {
                    card: filter("ValidCard")?,
                    to: filter("Target")?,
                    except: filter("Exceptions")?,
                    only_stays: r.get("ExceptionSBA").is_some(),
                    relative: filter("ValidCardToTarget")?,
                }],
                M::CantGainControl => vec![Rule::CantGainControl(filter("ValidCard")?)],
                M::MaxCounter => vec![Rule::MaxCounter {
                    card: filter("ValidCard")?,
                    kind: r.get("CounterType").map(crate::lower::counter_kind).transpose()?,
                    most: self.amount(r.need("MaxNum")?)?,
                }],
                M::CantDiscard => {
                    let by = match (r.get("ValidCause"), r.get("ForCost")) {
                        (Some("SpellAbility.OppCtrl"), Some("False")) => Some(self.filter("Opponent")?),
                        _ => return Err("param CantDiscard ValidCause".to_owned()),
                    };
                    vec![Rule::CantDiscard { player: filter("ValidPlayer")?, by }]
                }
                M::CantSacrifice => {
                    vec![Rule::CantSacrifice { card: filter("ValidCard")?, because: self.because(*mode, r)? }]
                }
                M::CantExile => vec![Rule::CantExile { card: filter("ValidCard")?, because: self.because(*mode, r)? }],
                M::CantPayLife => vec![Rule::CantPayLife(filter("ValidPlayer")?, self.because(*mode, r)?)],
                M::NumLoyaltyAct if r.flag("Twice")? => vec![Rule::TwiceLoyal(filter("ValidCard")?)],
                M::NumLoyaltyAct => {
                    let more = self.amount(r.need("Additional")?)?;
                    vec![Rule::LoyalAgain(filter("ValidCard")?, more, r.flag("OnlySourceAbs")?)]
                }
                M::PlotZone => vec![Rule::PlotZone(filter("ValidCard")?)],
                M::ForetellAnyTurn => {
                    vec![Rule::ForetellAnyTurn { player: filter("ValidPlayer")?, card: filter("ValidCard")? }]
                }
                M::CantPutCounter => {
                    let kind = r.get("CounterType").map(crate::lower::any_counter_kind).transpose()?;
                    // Java does not look at that here
                    r.get("AffectedZone");
                    let (card, player) = (filter("ValidCard")?, filter("ValidPlayer")?);
                    // Java: one that names both applies to neither, and one that names none to all
                    if card.is_some() == player.is_some() {
                        return Err("param CantPutCounter ValidPlayer with ValidCard".to_owned());
                    }
                    vec![Rule::CantPutCounter { card, player, kind }]
                }
                M::MustBlock => vec![Rule::MustBlock(filter("ValidCreature")?)],
                M::CastWithFlash => {
                    let (mut card, mut abilities, mut only) = (filter("ValidCard")?, Vec::new(), None);
                    match r.get("ValidSA") {
                        None | Some("Spell") => {}
                        Some(f) if f.starts_with("Activated.") => abilities.push(self.sa_filter(f)?),
                        // what is only about the card. Targets and X are not known yet when this is asked
                        Some(f)
                            if f.starts_with("Spell.")
                                && r.get("ValidCard") == Some("Card")
                                && !f.contains("IsTargeting")
                                && !f.contains("XCost") =>
                        {
                            card = Some(self.filter(&f.replacen("Spell.", "Card.", 1))?);
                        }
                        Some("Spell.Teamwork") => only = Some(FlashIf::Paid(crate::rules::Extra::Teamwork)),
                        Some(f) => {
                            let missing = || "param CastWithFlash ValidSA".to_owned();
                            only = Some(if let Some(f) = f.strip_prefix("Spell.IsTargeting Valid ") {
                                FlashIf::Targets(self.filter(f)?)
                            } else {
                                let n = f.strip_prefix("Spell.XCostLE").and_then(|n| n.parse().ok());
                                FlashIf::UpToX(n.ok_or_else(missing)?)
                            });
                        }
                    }
                    vec![Rule::CastWithFlash { card, who: filter("Caster")?, abilities, only }]
                }
                M::CantPlayLand => {
                    vec![Rule::CantPlayLand {
                        card: filter("ValidCard")?,
                        who: filter("Player")?,
                        from: zones("Origin")?,
                    }]
                }
                M::CantBeActivated => vec![Rule::CantActivate {
                    card: filter("ValidCard")?,
                    who: filter("Activator")?,
                    zones: zones("AffectedZone")?,
                    abilities: match r.get("ValidSA") {
                        None => Vec::new(),
                        Some(list) => list.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?,
                    },
                }],
                M::CantTarget => vec![Rule::CantTarget {
                    what: filter("ValidTarget")?,
                    source: filter("ValidSource")?,
                    who: filter("Activator")?,
                    zones: zones("AffectedZone")?,
                    kind: kind()?,
                    only: r.get("SourceCanOnlyTarget").map(str::to_string),
                }],
                M::CantDraw => {
                    let most = r.get("DrawLimit").unwrap_or("0");
                    let most = most.parse().map_err(|_| r.bad("DrawLimit", most))?;
                    vec![Rule::DrawLimit { who: filter("ValidPlayer")?, most }]
                }
                M::CanBlockIfShadow => {
                    vec![Rule::BlocksShadow { attacker: filter("ValidAttacker")?, blocker: filter("ValidBlocker")? }]
                }
                M::AttackRestrict => {
                    let defender = filter("ValidDefender")?;
                    let most = amount("MaxAttackers")?.unwrap_or(Amount::Fixed(1));
                    vec![Rule::AttackLimit { defender, most }]
                }
                M::BlockRestrict => {
                    let most = amount("MaxBlockers")?.unwrap_or(Amount::Fixed(1));
                    vec![Rule::BlockLimit { defender: filter("ValidDefender")?, most }]
                }
                M::CanAttackIfHaste => {
                    vec![Rule::AttacksAsIfHaste { card: filter("ValidCard")?, whom: filter("ValidTarget")? }]
                }
                M::AttackRequirement => {
                    vec![Rule::AttackTogether { card: filter("ValidCard")?, others: filter("ValidAttacker")? }]
                }
                M::PlayerMustAttack => {
                    vec![Rule::PlayerMustAttack { who: filter("ValidPlayer")?, whom: filter("MustAttack")? }]
                }
                M::MustTarget => {
                    for (key, wanted) in [("ValidSA", "Spell.OppCtrl,Activated.OppCtrl"), ("ValidZone", "Battlefield")]
                    {
                        let value = r.need(key)?;
                        if value != wanted {
                            return Err(r.bad(key, value));
                        }
                    }
                    vec![Rule::MustTarget(self.filter(r.need("ValidTarget")?)?)]
                }
                M::IgnoreHexproof => {
                    vec![Rule::IgnoreHexproof { what: filter("ValidEntity")?, who: filter("Activator")? }]
                }
                M::NoCleanupDamage => vec![Rule::KeepsDamage(filter("ValidCard")?)],
                M::IgnoreLegendRule => vec![Rule::NoLegendRule(filter("ValidCard")?)],
                M::CantGainLife => vec![Rule::CantGainLife(filter("ValidPlayer")?)],
                M::CantVenture => vec![Rule::CantVenture(filter("ValidPlayer")?)],
                M::CantLoseLife => {
                    vec![
                        Rule::CantLoseLife(filter("ValidPlayer")?),
                        Rule::CantPayLife(filter("ValidPlayer")?, Because::Any),
                    ]
                }
                M::CantChangeLife => vec![
                    Rule::CantGainLife(filter("ValidPlayer")?),
                    Rule::CantLoseLife(filter("ValidPlayer")?),
                    Rule::CantPayLife(filter("ValidPlayer")?, Because::Any),
                ],
                M::CantCrew => vec![Rule::CantCrew(filter("ValidCard")?)],
                M::CantBeSuspected => vec![Rule::CantBeSuspected(filter("ValidCard")?)],
                M::TapPowerValue => vec![Rule::TapPower {
                    card: filter("ValidCard")?,
                    abilities: r.need("ValidSA")?.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?,
                    value: match r.need("Value")? {
                        "Toughness" => TapPower::Toughness,
                        n => TapPower::More(self.amount(n)?),
                    },
                }],
                M::OptionalCost => {
                    let extra = match r.get("ReduceColor") {
                        Some("W") => Extra::Reduce(Pip::W),
                        Some("U") => Extra::Reduce(Pip::U),
                        Some("B") => Extra::Reduce(Pip::B),
                        Some("R") => Extra::Reduce(Pip::R),
                        Some("G") => Extra::Reduce(Pip::G),
                        _ => return Err("static OptionalCost for other cards".to_owned()),
                    };
                    if r.get("ValidSA") != Some("Spell") {
                        return Err("static OptionalCost for other cards".to_owned());
                    }
                    let cost = self.extra(r.need("Cost")?)?;
                    vec![Rule::OffersExtra {
                        card: filter("ValidCard")?,
                        player: filter("Activator")?,
                        extra,
                        cost: Box::new(cost),
                    }]
                }
                M::ManaRestriction => vec![Rule::ManaFrom {
                    source: self.filter(r.need("ValidSource")?)?,
                    others: r.flag("InvertValidSource")?,
                    other_cost: false,
                }],
                M::ManaConvert => vec![Rule::SpendAs {
                    player: {
                        // `StaticAbilityManaConvert` never looks at that
                        r.get("AffectedZone");
                        filter("ValidPlayer")?
                    },
                    card: filter("ValidCard")?,
                    abilities: match r.get("ValidSA") {
                        None => Vec::new(),
                        Some(list) => list.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?,
                    },
                    how: {
                        let how = r.need("ManaConversion")?;
                        SpendAs::read(how).ok_or_else(|| r.bad("ManaConversion", how))?
                    },
                    optional: r.get("Optional").is_some(),
                }],
                M::CantRegenerate => vec![Rule::CantRegenerate(filter("ValidCard")?)],
                M::CantPreventDamage => vec![Rule::CantPreventDamage {
                    source: filter("ValidSource")?,
                    to: filter("Affected")?,
                    combat: r.get("IsCombat").map(|v| v == "True"),
                }],
                _ => match self.quirk(*mode, r)? {
                    Some(rule) => vec![rule],
                    None => return Ok(None),
                },
            };
            out.extend(rules);
        }
        let law = |rule| Static::Law(Law { rule, conditions: conditions.to_vec(), zones: at.clone(), ignore: None });
        Ok(Some(out.into_iter().map(law).collect()))
    }
}

impl Law {
    fn works_in(&self, zone: Zone) -> bool {
        match &self.zones {
            None => zone == Zone::Battlefield,
            // an empty list is everywhere
            Some(z) => z.is_empty() || z.contains(&zone),
        }
    }
}

impl Game {
    /// Whether any card has a rule of this kind. Most games have few, so this is asked before anything
    /// that takes longer.
    pub(crate) fn knows(&self, kind: impl Fn(&Rule) -> bool) -> bool {
        let is = |s: &Arc<Static>| matches!(&**s, Static::Law(law) if kind(&law.rule));
        match self.laws_now() {
            Some(laws) => laws.kinds.iter().any(is),
            None => self.cards.iter().any(|c| c.rules.statics.iter().any(is)),
        }
    }

    /// The rules of all cards, if something is being worked out: see [`Game::at_rest`].
    fn laws_now(&self) -> Option<Arc<Laws>> {
        self.kept_laws(|| {
            let mut laws = Laws::default();
            for (i, c) in self.cards.iter().enumerate() {
                for s in &c.rules.statics {
                    let Static::Law(law) = &**s else { continue };
                    let id = CardId(i as u32);
                    if !laws.kinds.iter().any(|k| Arc::ptr_eq(k, s)) {
                        laws.kinds.push(Arc::clone(s));
                    }
                    if c.zone != Zone::Nowhere && law.works_in(c.zone) && !self.is_ignored(law, id) {
                        laws.all.push((id, Arc::clone(s)));
                    }
                }
            }
            laws
        })
    }

    /// How many cards of a library `p` gets to see when an effect of `you` says to search it. `None` if that is
    /// not possible at all. Java: `Player.getSearchableLibrary`.
    pub(crate) fn searchable(&self, p: PlayerId, whose: PlayerId, you: PlayerId) -> Option<usize> {
        let cant = self.any_law(None, |rule, ctx| {
            matches!(rule, Rule::CantSearch { who, own } if self.fits_player(who, p, ctx)
                && (!own || whose == you)
                && !self.ignores(p, ctx))
        });
        let top = |rule: &Rule, ctx: &Host<'_>| match rule {
            Rule::SearchesTop(who, n) if self.fits_player(who, p, ctx) => Some(*n),
            _ => None,
        };
        (!cant).then(|| self.laws(None, top).unwrap_or(usize::MAX))
    }

    /// Whether any rule that is in effect right now passes the test. `also` is a card whose own rules
    /// count wherever it is.
    pub(crate) fn any_law(&self, also: Option<CardId>, test: impl Fn(&Rule, &Host<'_>) -> bool) -> bool {
        self.laws(also, |rule, ctx| test(rule, ctx).then_some(())).is_some()
    }

    fn is_ignored(&self, law: &Law, of: CardId) -> bool {
        law.ignore.is_some()
            && self.card(of).attached_to.is_some_and(|host| self.ignoring.contains(&(self.obj(of), self.obj(host))))
    }

    /// Whether a player ignores what the source says this turn.
    fn ignores(&self, p: PlayerId, ctx: &Ctx) -> bool {
        self.ignoring_players.contains(&(ctx.source.obj, p))
    }

    /// What `p` can pay to ignore what this Aura does to a creature, or what this permanent does to players.
    pub(crate) fn cost_to_ignore(&self, id: CardId, p: PlayerId) -> Option<&Cost> {
        let ctx = self.ctx(id);
        let controls = || self.card(id).attached_to.is_some_and(|host| self.card(host).controller == p);
        self.card(id).rules.statics.iter().find_map(|s| {
            let Static::Law(law) = &**s else { return None };
            let (cost, who) = law.ignore.as_deref()?;
            let able = match who {
                None => controls() && !self.is_ignored(law, id),
                Some(f) => self.player_matches(f, p, &ctx) && !self.ignores(p, &ctx),
            };
            able.then_some(cost)
        })
    }

    /// Every rule of this kind that is in effect right now.
    pub(crate) fn each_law(&self, kind: impl Fn(&Rule) -> bool, mut each: impl FnMut(&Rule, &Host<'_>)) {
        if let Some(laws) = self.laws_now() {
            for (id, s) in &laws.all {
                let Static::Law(law) = &**s else { continue };
                if matches!(self.card(*id).zone, Zone::Library | Zone::Hand) || !kind(&law.rule) {
                    continue;
                }
                let ctx = Host::new(self, *id);
                if self.all_hold(&law.conditions, &ctx) {
                    crate::seen::worked(law);
                    each(&law.rule, &ctx);
                }
            }
            return;
        }
        let cards = self.cards.iter().enumerate().filter(|(_, c)| !c.rules.statics.is_empty());
        for (i, c) in cards.filter(|(_, c)| !matches!(c.zone, Zone::Nowhere | Zone::Library | Zone::Hand)) {
            for s in &c.rules.statics {
                let Static::Law(law) = &**s else { continue };
                if !kind(&law.rule) || !law.works_in(c.zone) || self.is_ignored(law, CardId(i as u32)) {
                    continue;
                }
                let ctx = Host::new(self, CardId(i as u32));
                if self.all_hold(&law.conditions, &ctx) {
                    crate::seen::worked(law);
                    each(&law.rule, &ctx);
                }
            }
        }
    }

    fn laws<T>(&self, also: Option<CardId>, test: impl Fn(&Rule, &Host<'_>) -> Option<T>) -> Option<T> {
        if let Some(laws) = self.laws_now() {
            return laws.all.iter().find_map(|(id, s)| {
                let Static::Law(law) = &**s else { return None };
                if matches!(self.card(*id).zone, Zone::Library | Zone::Hand) && also != Some(*id) {
                    return None;
                }
                let ctx = Host::new(self, *id);
                let found = test(&law.rule, &ctx).filter(|_| self.all_hold(&law.conditions, &ctx))?;
                crate::seen::worked(law);
                Some(found)
            });
        }
        for (i, c) in self.cards.iter().enumerate() {
            if c.rules.statics.is_empty() || c.zone == Zone::Nowhere {
                continue;
            }
            let id = CardId(i as u32);
            if matches!(c.zone, Zone::Library | Zone::Hand) && also != Some(id) {
                continue;
            }
            for s in &c.rules.statics {
                let Static::Law(law) = &**s else { continue };
                if !law.works_in(c.zone) || self.is_ignored(law, id) {
                    continue;
                }
                let ctx = Host::new(self, id);
                if let Some(found) = test(&law.rule, &ctx)
                    && self.all_hold(&law.conditions, &ctx)
                {
                    crate::seen::worked(law);
                    return Some(found);
                }
            }
        }
        None
    }

    pub(crate) fn fits(&self, f: &Option<Filter>, card: &Snap, ctx: &Ctx) -> bool {
        f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
    }

    pub(crate) fn fits_player(&self, f: &Option<Filter>, p: PlayerId, ctx: &Ctx) -> bool {
        f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
    }

    fn fits_target(&self, f: &Option<Filter>, t: Target, ctx: &Ctx) -> bool {
        match t {
            Target::Player(p) => self.fits_player(f, p, ctx),
            Target::Card(o) => self.known(o).is_some_and(|s| self.fits(f, &s, ctx)),
            Target::Ability(_) => false,
        }
    }

    // --- combat ---

    pub(crate) fn cant_attack(&self, id: CardId, defender: Target) -> bool {
        let card = self.snap(id);
        if card.now.kws.has(Kw::CantAttack) {
            return true;
        }
        let despite = || {
            self.any_law(None, |rule, ctx| match rule {
                Rule::CanAttack { card: c, whom } => self.fits(c, &card, ctx) && self.fits_target(whom, defender, ctx),
                _ => false,
            })
        };
        if card.now.kws.has(Kw::Defender) && !despite() {
            return true;
        }
        // that is always about a player: whose planeswalker it is, or who protects the battle
        let player = self.defending_player(defender).map(Target::Player);
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantAttack { card: c, whom, unless, unless_nearest } => {
                let next = || self.chosen(ctx).left.map(|left| Target::Player(self.next_to(card.controller, left)));
                let battle =
                    matches!(defender, Target::Card(o) if self.card(o.id).rules.is(rf_cards::CoreType::Battle));
                let near = || battle || next().is_none_or(|next| player == Some(next));
                self.fits(c, &card, ctx)
                    && !(*unless_nearest && near())
                    && self.fits_target(whom, defender, ctx)
                    && !(unless.is_some() && player.is_some_and(|p| self.fits_target(unless, p, ctx)))
            }
            _ => false,
        })
    }

    /// How many rules want this creature to attack each of these.
    ///
    /// Java: `AttackRequirement` and `StaticAbilityMustAttack.entitiesMustAttack`.
    pub(crate) fn attack_requirements(&self, id: CardId, whom: &[Target]) -> Vec<usize> {
        let card = self.snap(id);
        let mut anyone = card.now.goaded_by.count_ones() as usize + usize::from(card.now.kws.has(Kw::MustAttack));
        let mut wanted: Vec<Target> = self.card(id).must_attack.map(Target::Player).into_iter().collect();
        self.each_law(
            |r| matches!(r, Rule::MustAttack { .. }),
            |rule, ctx| {
                let Rule::MustAttack { creature, whom } = rule else { return };
                match whom {
                    _ if !self.fits(creature, &card, ctx) => {}
                    None => anyone += 1,
                    Some(d) => wanted.extend(self.defined(d, ctx, &[])),
                }
            },
        );
        whom.iter().map(|d| anyone + wanted.iter().filter(|w| *w == d).count()).collect()
    }

    pub(crate) fn cant_block(&self, blocker: &Snap) -> bool {
        let forbidden = |rule: &Rule, ctx: &Host<'_>| matches!(rule, Rule::CantBlock(c) if self.fits(c, blocker, ctx));
        blocker.now.kws.has(Kw::CantBlock) || self.any_law(None, forbidden)
    }

    /// Whether a static ability stops `blocker` from blocking `attacker`.
    pub(crate) fn cant_block_by(&self, attacker: &Snap, blocker: &Snap) -> bool {
        attacker.now.kws.has(Kw::Unblockable)
            || attacker.marks.diving
            || self.guarded_from_blocks(attacker, blocker)
            || self.any_law(None, |rule, ctx| match rule {
                Rule::CantBlockBy { attacker: a, blocker: b, relative, blocker_relative, defender } => {
                    let to = || self.ctx_of(Arc::new(attacker.clone()));
                    let blocking = || Ctx { source: Arc::new(blocker.clone()), ..Ctx::clone(ctx) };
                    self.fits(a, attacker, ctx)
                        && blocker_relative.as_ref().is_none_or(|f| self.matches(f, blocker, &to()))
                        && self.fits(b, blocker, ctx)
                        && (relative.is_none() || self.fits(relative, attacker, &blocking()))
                        && self.fits_player(defender, blocker.controller, ctx)
                }
                _ => false,
            })
    }

    /// Whether this creature can be blocked by that one as though it didn't have this landwalk.
    pub(crate) fn ignores_landwalk(&self, attacker: &Snap, blocker: &Snap, name: &str) -> bool {
        self.any_law(None, |rule, ctx| match rule {
            Rule::IgnoreLandwalk { attacker: a, blocker: b, keyword } => {
                self.fits(a, attacker, ctx) && self.fits(b, blocker, ctx) && keyword.as_ref().is_none_or(|k| k == name)
            }
            _ => false,
        })
    }

    /// How many creatures have to block an attacker if any does, and how many can.
    pub(crate) fn blocker_limits(&self, attacker: CardId) -> (usize, usize) {
        let attack = self.combat.iter().flat_map(|c| &c.attacks).find(|a| a.attacker.id == attacker);
        self.blocker_limits_for(attacker, attack.and_then(|a| self.defending_player(a.defender)))
    }

    /// The same if this player is the one to block. Java: `getMinMaxBlocker`.
    pub(crate) fn blocker_limits_for(&self, attacker: CardId, defender: Option<PlayerId>) -> (usize, usize) {
        let card = self.snap(attacker);
        let mut limits = (if card.now.kws.has(Kw::Menace) { 2 } else { 1 }, usize::MAX);
        let size = |n: i32| usize::try_from(n).unwrap_or(0);
        self.each_law(
            |r| matches!(r, Rule::MinMaxBlockers { .. }),
            |rule, ctx| {
                if let Rule::MinMaxBlockers { card: c, everyone, min, max } = rule
                    && self.fits(c, &card, ctx)
                {
                    if let Some(p) = defender.filter(|_| *everyone) {
                        limits.0 = self.creatures_of(p);
                    }
                    min.iter().for_each(|n| limits.0 = size(self.amount(n, ctx, &[])));
                    max.iter().for_each(|n| limits.1 = size(self.amount(n, ctx, &[])));
                }
            },
        );
        limits
    }

    /// How much combat damage a creature assigns.
    pub(crate) fn combat_power(&self, card: &Snap) -> i32 {
        if self.knows(|r| matches!(r, Rule::NoCombatDamage(_)))
            && self.any_law(None, |r, ctx| matches!(r, Rule::NoCombatDamage(c) if self.fits(c, card, ctx)))
        {
            0
        } else if self.knows(|r| matches!(r, Rule::DamageByToughness(_)))
            && self.any_law(None, |r, ctx| matches!(r, Rule::DamageByToughness(c) if self.fits(c, card, ctx)))
        {
            card.now.toughness
        } else if self.is_odd(Quirk::NegatesPower, Some(card), None) {
            -card.now.power
        } else {
            card.now.power
        }
    }

    /// Whether a creature assigns its damage as though it weren't blocked: always, or if its
    /// controller likes.
    pub(crate) fn as_unblocked(&self, card: &Snap) -> (bool, bool) {
        if !self.knows(|r| matches!(r, Rule::AsUnblocked { .. })) {
            return (false, false);
        }
        let rule = |wanted: bool| {
            self.any_law(None, |rule, ctx| {
                matches!(rule, Rule::AsUnblocked { card: c, optional } if *optional == wanted && self.fits(c, card, ctx))
            })
        };
        (rule(false), rule(true))
    }

    /// Whether this creature is of a kind that the attacker's own text makes block it.
    /// `blocking` are those that block it already.
    pub(crate) fn is_lured(&self, blocker: &Snap, attacker: CardId, blocking: &[CardId]) -> bool {
        let fits = |f, card: &Snap| self.matches(f, card, &self.ctx(attacker));
        self.card(attacker).rules.statics.iter().any(|s| match &**s {
            Static::Law(Law { rule: Rule::LuresAll(f), .. }) => fits(f, blocker),
            Static::Law(Law { rule: Rule::LuresOne(f), .. }) => {
                fits(f, blocker) && !blocking.iter().any(|id| fits(f, &self.snap(*id)))
            }
            _ => false,
        })
    }

    /// Whether it blocks each combat if able. Java: `StaticAbilityMustBlock.blocksEachCombatIfAble`.
    pub(crate) fn has_to_block(&self, blocker: &Snap) -> bool {
        self.knows(|r| matches!(r, Rule::MustBlock(_)))
            && self.any_law(None, |rule, ctx| matches!(rule, Rule::MustBlock(c) if self.fits(c, blocker, ctx)))
    }

    /// `stays` is for something that is attached already.
    pub(crate) fn cant_attach(&self, id: CardId, to: CardId, stays: bool) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantAttach { .. })) {
            return false;
        }
        let (card, host) = (self.snap(id), self.snap(to));
        self.any_law(None, |rule, ctx| {
            let Rule::CantAttach { card: c, to: t, except, only_stays, relative } = rule else { return false };
            // the filter is about the permanent it would be attached to
            if relative.as_ref().is_some_and(|f| !self.matches(f, &card, &self.ctx(to))) {
                return false;
            }
            let excepted = (stays || !only_stays) && except.as_ref().is_some_and(|f| self.matches(f, &card, ctx));
            self.fits(c, &card, ctx) && self.fits(t, &host, ctx) && !excepted
        })
    }

    /// Whether another loyalty ability of this card can be activated this turn. Java: `SpellAbilityRestriction`.
    pub(crate) fn loyal_enough(&self, id: CardId, a: &Activated, used: i32) -> bool {
        let twice = self.twice_loyal(id);
        if used < 1 + i32::from(twice) {
            return true;
        }
        if !self.knows(|r| matches!(r, Rule::LoyalAgain(..))) {
            return false;
        }
        let card = self.snap(id);
        let mut more = 0;
        self.each_law(
            |r| matches!(r, Rule::LoyalAgain(..)),
            |rule, ctx| {
                let Rule::LoyalAgain(cards, n, own) = rule else { return };
                let maker = self.card(ctx.source.obj.id).made_by.as_ref().and_then(|s| s.ctx.root.as_ref());
                let this = matches!(maker, Some(Root::Activated(b)) if std::ptr::eq(Arc::as_ptr(b), a));
                if self.fits(cards, &card, ctx) && (!own || this) {
                    more += self.amount(n, ctx, &[]);
                }
            },
        );
        // the increased limit only counts if it has been used already
        let spare = i32::from(twice && !self.card(id).loyal_twice);
        used < 1 + i32::from(twice) + more - spare
    }

    /// Java: `Card.canBeControlledBy`.
    pub(crate) fn can_be_controlled(&self, id: CardId, by: PlayerId) -> bool {
        if self.player(by).lost {
            return false;
        }
        let card = self.snap(id);
        card.controller == by
            || !self.knows(|r| matches!(r, Rule::CantGainControl(_)))
            || !self.any_law(None, |rule, ctx| matches!(rule, Rule::CantGainControl(f) if self.fits(f, &card, ctx)))
    }

    /// How many counters of this kind it can have. Java: `StaticAbilityMaxCounter.maxCounter`.
    pub(crate) fn most_counters(&self, id: CardId, kind: &CounterKind) -> Option<i32> {
        if !self.knows(|r| matches!(r, Rule::MaxCounter { .. })) {
            return None;
        }
        let (card, mut least) = (self.snap(id), None::<i32>);
        self.each_law(
            |r| matches!(r, Rule::MaxCounter { .. }),
            |rule, ctx| {
                if let Rule::MaxCounter { card: f, kind: k, most } = rule
                    && self.fits(f, &card, ctx)
                    && k.as_ref().is_none_or(|k| k == kind)
                {
                    let n = self.amount(most, ctx, &[]);
                    least = Some(least.map_or(n, |l| l.min(n)));
                }
            },
        );
        least
    }

    /// Java: `StaticAbilityNumLoyaltyAct.limitIncrease`.
    pub(crate) fn twice_loyal(&self, id: CardId) -> bool {
        if !self.knows(|r| matches!(r, Rule::TwiceLoyal(_))) {
            return false;
        }
        let card = self.snap(id);
        self.any_law(None, |rule, ctx| matches!(rule, Rule::TwiceLoyal(c) if self.fits(c, &card, ctx)))
    }

    pub(crate) fn can_plot_there(&self, id: CardId) -> bool {
        self.knows(|r| matches!(r, Rule::PlotZone(_))) && {
            let card = self.snap(id);
            self.any_law(None, |rule, ctx| matches!(rule, Rule::PlotZone(f) if self.fits(f, &card, ctx)))
        }
    }

    /// Java: `StaticAbilityForetell.canForetellAnyTurn`.
    pub(crate) fn can_foretell_any_turn(&self, p: PlayerId, id: CardId) -> bool {
        let of = |f: &Option<Filter>, ctx: &Ctx| f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx));
        self.any_law(None, |rule, ctx| {
            let Rule::ForetellAnyTurn { player, card } = rule else { return false };
            of(player, ctx) && self.fits(card, &self.snap(id), ctx)
        })
    }

    /// Whether a permanent can't be sacrificed for this cost, or by what is resolving if there is none.
    pub(crate) fn cant_sacrifice(&self, id: CardId, cost: Option<&Bill<'_>>) -> bool {
        self.knows(|r| matches!(r, Rule::CantSacrifice { .. })) && {
            let card = self.snap(id);
            self.any_law(None, |rule, ctx| {
                let Rule::CantSacrifice { card: c, because } = rule else { return false };
                self.fits(c, &card, ctx) && self.is_because(because, cost, ctx)
            })
        }
    }

    /// Java: `Card.canExiledBy`.
    pub(crate) fn cant_exile(&self, id: CardId) -> bool {
        self.knows(|r| matches!(r, Rule::CantExile { .. })) && {
            let card = self.snap(id);
            self.any_law(None, |rule, ctx| {
                let Rule::CantExile { card: c, because } = rule else { return false };
                self.fits(c, &card, ctx) && self.is_because(because, None, ctx)
            })
        }
    }

    fn is_because(&self, because: &Because, cost: Option<&Bill<'_>>, ctx: &Ctx) -> bool {
        // what is paid while something resolves belongs to that
        let cost = cost.filter(|b| matches!(b.of, Of::Spell | Of::Ability(_)));
        let item = self.resolving_item.as_ref().filter(|_| cost.is_none());
        let by = |f: &Filter| item.is_some_and(|i| self.player_matches(f, i.ctx.you, ctx));
        match because {
            Because::Any => true,
            Because::EffectOf(f) => by(f),
            Because::TriggerOf(f) => by(f) && item.is_some_and(|i| i.trigger.is_some()),
            Because::CostOf(these) => cost.is_some_and(|b| these.iter().any(|f| self.sa_matches(f, b, ctx))),
        }
    }

    /// Java: `Player.canDiscardBy` for an effect of `by`.
    pub(crate) fn cant_discard(&self, p: PlayerId, by: PlayerId) -> bool {
        self.knows(|r| matches!(r, Rule::CantDiscard { .. }))
            && self.any_law(None, |rule, ctx| match rule {
                Rule::CantDiscard { player, by: whose } => {
                    whose.as_ref().is_none_or(|f| self.player_matches(f, by, ctx))
                        && player.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
                }
                _ => false,
            })
    }

    pub(crate) fn cant_put_counter(&self, card: &Snap, kind: &CounterKind) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantPutCounter { .. })) {
            return false;
        }
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantPutCounter { card: c, player: None, kind: k } => {
                k.as_ref().is_none_or(|k| k == kind) && self.fits(c, card, ctx)
            }
            _ => false,
        })
    }

    pub(crate) fn cant_give_counter(&self, p: PlayerId, kind: &CounterKind) -> bool {
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantPutCounter { card: None, player, kind: k } => {
                k.as_ref().is_none_or(|k| k == kind) && self.fits_player(player, p, ctx)
            }
            _ => false,
        })
    }

    pub(crate) fn untaps_with(&self, id: CardId, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::UntapsWithOthers { .. })) {
            return false;
        }
        let card = self.snap(id);
        self.any_law(None, |rule, ctx| match rule {
            Rule::UntapsWithOthers { card: c, who } => self.fits(c, &card, ctx) && self.fits_player(who, p, ctx),
            _ => false,
        })
    }

    // --- triggers ---

    /// How many more times an ability triggers, or `None` if it does not at all. `before` is the
    /// battlefield for abilities that look back in time, and `moves` are the cards that moved together
    /// without those that a rule told to ignore. Like in Java, abilities that are asked later go on with
    /// what is left of them.
    ///
    /// Java: `StaticAbilityDisableTriggers.disabled` and `StaticAbilityPanharmonicon.countPanharmonicon`.
    pub(crate) fn trigger_count(
        &self,
        trigger: &Trigger,
        ctx: &Ctx,
        (event, cause): (&Happened, &Cause),
        before: &[Arc<Snap>],
        moves: &mut Option<Vec<MovedTogether>>,
    ) -> Option<usize> {
        // chapters that were skipped. Java: `SpellAbilityProperty`, `ChapterNotLore`
        let source = &ctx.source;
        if let Some(n) = trigger.chapter
            && source.rules.enters.contains(&crate::rules::Enters::ReadAhead)
            && self.card(source.obj.id).entered_turn == self.turn
            && self.snap(source.obj.id).counters(&CounterKind::Lore) != n
        {
            return None;
        }
        let (silent, more) = self.trigger_counts(trigger, ctx, (event, cause), before, moves);
        (!silent).then_some(more)
    }

    /// Whether it does not trigger, and how many more times it does if that is not so.
    pub(crate) fn trigger_counts(
        &self,
        trigger: &Trigger,
        ctx: &Ctx,
        (event, cause): (&Happened, &Cause),
        before: &[Arc<Snap>],
        moves: &mut Option<Vec<MovedTogether>>,
    ) -> (bool, usize) {
        if !self.knows(|r| matches!(r, Rule::TriggersAgain(_) | Rule::NoTriggers(_))) {
            return (false, 0);
        }
        let source = &ctx.source;
        let mode = trigger.event.mode();
        let about_it = |about: &AboutTriggers, own: &Ctx| {
            let ward = || trigger.event == Event::TargetedByOpponent;
            self.fits(&about.card, source, own)
                && (!about.ward || ward())
                && about.modes.as_ref().is_none_or(|m| m.iter().any(|m| m == mode))
        };
        let zones = |about: &AboutTriggers, from: &Zone, to: &Zone| {
            about.from.as_ref().is_none_or(|z| z.contains(from)) && about.to.as_ref().is_none_or(|z| z.contains(to))
        };
        let back = trigger.event.looks_back() && !before.is_empty();
        let others = self.cards.iter().enumerate().filter(|(_, c)| {
            let here =
                matches!(c.zone, Zone::Battlefield | Zone::Command | Zone::Graveyard | Zone::Exile | Zone::Stack);
            here && !c.rules.statics.is_empty() && !(back && c.zone == Zone::Battlefield)
        });
        let others = others.map(|(i, _)| self.snap(CardId(i as u32)));
        let hosts: Vec<_> = before.iter().filter(|_| back).cloned().chain(others).collect();
        let mut laws = Vec::new();
        for host in &hosts {
            for s in &host.rules.statics {
                if let Static::Law(law) = &**s
                    && matches!(law.rule, Rule::TriggersAgain(_) | Rule::NoTriggers(_))
                    && law.works_in(host.zone)
                {
                    let own = self.ctx_of(Arc::clone(host));
                    if self.all_hold(&law.conditions, &own) {
                        laws.push((own, law));
                    }
                }
            }
        }
        let mut never = false;
        for (own, law) in &laws {
            let Rule::NoTriggers(about) = &law.rule else { continue };
            let silent = about_it(about, own)
                && match event {
                    Happened::Moved { from, to, card, .. } => {
                        // something put into a graveyard from anywhere still notices that
                        let anywhere = (Zone::Battlefield, Zone::Graveyard) == (*from, *to)
                            && matches!(&trigger.event, Event::ZoneChange { from: None, card, .. } if *card == Filter::itself());
                        self.fits(&about.cause, card, own) && zones(about, from, to) && !anywhere
                    }
                    Happened::Moves => {
                        let all = moves.as_ref().unwrap_or(&cause.moves);
                        let ignored = |(from, to, _, new): &MovedTogether| {
                            zones(about, from, to) && self.fits(&about.cause, new, own)
                        };
                        let left: Vec<_> = all.iter().filter(|m| !ignored(m)).cloned().collect();
                        if left.len() == all.len() {
                            false
                        } else {
                            let without = Cause { moves: left.clone(), ..cause.clone() };
                            let still = self.passes(&trigger.tests, &without, ctx).is_some();
                            if still {
                                *moves = Some(left);
                            }
                            !still
                        }
                    }
                    Happened::Attacks { card, .. } | Happened::Cast { card, .. } => self.fits(&about.cause, card, own),
                    _ => true,
                };
            if silent {
                crate::seen::worked(*law);
                never = true;
                break;
            }
        }
        let mut more = 0;
        for (own, law) in &laws {
            let Rule::TriggersAgain(about) = &law.rule else { continue };
            // Java: ValidZone is the battlefield unless it says otherwise
            let again = about.zones.contains(&source.zone)
                && about_it(about, own)
                && match event {
                    Happened::Moved { from, to, card, .. } => {
                        self.fits(&about.cause, card, own) && zones(about, from, to)
                    }
                    Happened::Moves => {
                        let all = moves.as_ref().unwrap_or(&cause.moves);
                        // the one that caused this has to be one that the rule is about
                        let both = |m: &MovedTogether| {
                            let only = Cause { moves: vec![m.clone()], ..cause.clone() };
                            let (from, to, old, new) = m;
                            let card = if about.from.is_some() && *from == Zone::Battlefield { old } else { new };
                            zones(about, from, to)
                                && self.fits(&about.cause, card, own)
                                && self.caused_by(&trigger.tests, only, ctx)
                        };
                        all.iter().any(both)
                    }
                    Happened::Watched(TriggerType::AttackersDeclared | TriggerType::AttackersDeclaredOneTarget) => {
                        let fits = |t: &Thing| matches!(t, Thing::Card(c) if self.fits(&about.cause, c, own));
                        about.cause.is_none() || cause.under(Key::Attackers).any(fits)
                    }
                    Happened::TurnedUp { card, .. } => self.fits(&about.turned, card, own),
                    Happened::Attacks { card, .. } => self.fits(&about.cause, card, own),
                    Happened::Cast { card, player } => {
                        self.fits(&about.cause, card, own) && self.fits_player(&about.activator, *player, own)
                    }
                    Happened::LifeGained { player } => self.fits_player(&about.player, *player, own),
                    Happened::Watched(TriggerType::SpellCastOrCopy | TriggerType::SpellCopy) => {
                        let fits = |t: &Thing| {
                            matches!(t, Thing::Spell(s) if self.fits(&about.cause, &s.source, own)
                                && self.fits_player(&about.activator, s.you, own))
                        };
                        cause.under(Key::SpellAbility).any(fits)
                    }
                    Happened::Damage { source, target, combat, .. } => {
                        about.combat.is_none_or(|c| c == *combat)
                            && self.fits(&about.source, source, own)
                            && self.fits_target(&about.target, *target, own)
                    }
                    Happened::Watched(
                        mode @ (TriggerType::DamageDoneOnce | TriggerType::DamageDealtOnce | TriggerType::DamageAll),
                    ) => {
                        // what the trigger itself is about, so that it is the same damage for both
                        let seen = self.passes(&trigger.tests, cause, ctx).unwrap_or_else(|| cause.clone());
                        let mut tests: Vec<_> = about.combat.map(Test::Combat).into_iter().collect();
                        if *mode == TriggerType::DamageAll {
                            tests.push(Test::Damage(about.source.clone(), about.target.clone()));
                        } else {
                            let (from, to) = match mode {
                                TriggerType::DamageDoneOnce => (Key::Sources, Key::Target),
                                _ => (Key::Source, Key::Targets),
                            };
                            for (key, filter) in [(from, &about.source), (to, &about.target)] {
                                let any = |f: &Filter| Test::Any { key, filter: f.clone(), inverted: false };
                                tests.extend(filter.as_ref().map(any));
                            }
                        }
                        self.passes(&tests, &seen, own).is_some()
                    }
                    Happened::Watched(TriggerType::BecomesTarget | TriggerType::BecomesTargetOnce) => {
                        about.target.as_ref().is_none_or(|f| {
                            let mut targets = cause.under(Key::Target).chain(cause.under(Key::Targets));
                            targets.any(|t| self.thing_matches(f, t, own))
                        })
                    }
                    _ => true,
                };
            if again {
                crate::seen::worked(*law);
                more += 1;
            }
        }
        (never, more)
    }

    // --- spells and abilities ---

    pub(crate) fn cant_cast(&self, p: PlayerId, spell: &Arc<Snap>, sorcery_time: bool) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantBeCast { .. })) {
            return false;
        }
        // Java has already put it on the stack when it asks
        let cast = Cast { way: Way::default(), alt: None, from: spell.zone, by: p, copied: false };
        let card = Snap { controller: p, zone: Zone::Stack, cast: Some(cast), ..Snap::clone(spell) };
        let forbids = |rule: &Rule, ctx: &Ctx| match rule {
            Rule::CantBeCast { card: c, who, from, unless_sorcery_time, after, above } => {
                let limit = |above: &Above| match above {
                    Above::Turns => self.player(p).turns,
                    Above::Permanents(f) => {
                        let all = self.present(Zone::Battlefield, f, ctx);
                        i32::try_from(all.iter().filter(|c| c.controller == p).count()).unwrap_or(i32::MAX)
                    }
                };
                let cast = || self.cast_this_turn.iter().filter(|s| s.controller == p && self.fits(c, s, ctx)).count();
                !self.ignores(p, ctx)
                    && self.fits(c, &card, ctx)
                    && self.fits_player(who, p, ctx)
                    && from.as_ref().is_none_or(|z| z.contains(&spell.zone))
                    && !(*unless_sorcery_time && sorcery_time)
                    && after.is_none_or(|n| cast() >= n)
                    && above.as_ref().is_none_or(|a| crate::chars::mana_value(&card) > limit(a))
            }
            _ => false,
        };
        // what it says about itself on the stack counts too, for example that it can't be cast from exile
        let own = || {
            let laws =
                spell.rules.statics.iter().filter_map(|s| if let Static::Law(l) = &**s { Some(l) } else { None });
            let ctx = self.ctx_of(Arc::clone(spell));
            let there = |l: &&Law| l.zones.is_some() && l.works_in(Zone::Stack);
            laws.filter(there).any(|l| forbids(&l.rule, &ctx) && self.all_hold(&l.conditions, &ctx))
        };
        self.any_law(Some(spell.obj.id), |rule, ctx| forbids(rule, ctx)) || own()
    }

    /// Whether something says that `p` can't cast this card at all, whatever it is cast as.
    pub fn barred_from_casting(&self, p: PlayerId, id: CardId) -> bool {
        let face = if self.card(id).whole.face(Face::Backside).is_some() { Face::Backside } else { Face::Original };
        self.cant_cast(p, &self.as_face(id, face), false)
    }

    /// Whether something says that this card can't be cast by `p` from the zone it is in, such as a graveyard.
    pub fn barred_from_zone(&self, p: PlayerId, id: CardId) -> bool {
        // it can be face down there
        let card = self.as_face(id, Face::Original);
        self.any_law(Some(id), |rule, ctx| match rule {
            Rule::CantBeCast { card: c, who, from: Some(from), .. } => {
                from.contains(&card.zone) && self.fits(c, &card, ctx) && self.fits_player(who, p, ctx)
            }
            _ => false,
        })
    }

    /// Whether a spell can be cast as though it had flash.
    pub(crate) fn with_flash(&self, p: PlayerId, card: &Arc<Snap>) -> bool {
        if !self.knows(|r| matches!(r, Rule::CastWithFlash { .. })) {
            return false;
        }
        self.any_law(Some(card.obj.id), |rule, ctx| match rule {
            Rule::CastWithFlash { card: c, who, abilities, only: None } => {
                abilities.is_empty() && self.fits(c, card, ctx) && self.fits_player(who, p, ctx)
            }
            _ => false,
        })
    }

    /// How a spell has to be cast to have flash. Java: `StaticAbilityCastWithFlash.anyWithFlashNeedsInfo`.
    pub(crate) fn flash_if(&self, p: PlayerId, card: &Arc<Snap>) -> Option<FlashIf> {
        if !self.knows(|r| matches!(r, Rule::CastWithFlash { only: Some(_), .. })) {
            return None;
        }
        self.laws(Some(card.obj.id), |rule, ctx| match rule {
            Rule::CastWithFlash { card: c, who, only: Some(only), .. } => {
                (self.fits(c, card, ctx) && self.fits_player(who, p, ctx)).then(|| only.clone())
            }
            _ => None,
        })
    }

    /// Whether this ability can be used whenever an instant could be cast.
    pub(crate) fn used_as_instant(&self, p: PlayerId, id: CardId, a: &Activated) -> bool {
        if !self.knows(|r| matches!(r, Rule::CastWithFlash { abilities, .. } if !abilities.is_empty())) {
            return false;
        }
        let card = self.snap(id);
        let own = Ctx { you: p, kind: AbilityKind::Activated, ..self.ctx(id) };
        let bill = Bill { ctx: &own, payer: p, of: Of::Ability(a), steps: None };
        self.any_law(Some(id), |rule, ctx| match rule {
            Rule::CastWithFlash { card: c, who, abilities, .. } => {
                abilities.iter().any(|f| self.sa_matches(f, &bill, ctx))
                    && self.fits(c, &card, ctx)
                    && self.fits_player(who, p, ctx)
            }
            _ => false,
        })
    }

    /// How many of `n` cards this player can draw. Java: `StaticAbilityCantDraw.canDrawAmount`.
    pub(crate) fn can_draw(&self, p: PlayerId, n: i32) -> i32 {
        if !self.knows(|r| matches!(r, Rule::DrawLimit { .. })) {
            return n;
        }
        let mut left = n;
        self.each_law(
            |r| matches!(r, Rule::DrawLimit { .. }),
            |rule, ctx| {
                if let Rule::DrawLimit { who, most } = rule
                    && self.fits_player(who, p, ctx)
                {
                    left = left.min((most - self.player(p).drawn).max(0));
                }
            },
        );
        left
    }

    pub(crate) fn blocks_shadow(&self, attacker: &Snap, blocker: &Snap) -> bool {
        self.knows(|r| matches!(r, Rule::BlocksShadow { .. }))
            && self.any_law(None, |rule, ctx| match rule {
                Rule::BlocksShadow { attacker: a, blocker: b } => {
                    self.fits(a, attacker, ctx) && self.fits(b, blocker, ctx)
                }
                _ => false,
            })
    }

    /// How many creatures can attack, or how many can attack this player or planeswalker. Java: `StaticAbilityAttackRestrict`.
    pub(crate) fn attack_limit(&self, whom: Option<Target>) -> Option<usize> {
        let mut limit: Option<usize> = None;
        let mut note = |rule: &Rule, ctx: &Host<'_>| {
            let Rule::AttackLimit { defender, most } = rule else { return };
            let counts = match (defender, whom) {
                (None, None) => true,
                (Some(_), Some(t)) => self.fits_target(defender, t, ctx),
                _ => false,
            };
            if counts {
                let most = usize::try_from(self.amount(most, ctx, &[])).unwrap_or(0);
                limit = Some(limit.map_or(most, |n| n.min(most)));
            }
        };
        if self.knows(|r| matches!(r, Rule::AttackLimit { .. })) {
            self.each_law(|r| matches!(r, Rule::AttackLimit { .. }), &mut note);
        }
        limit
    }

    /// How many creatures of this player can block. Java: `StaticAbilityBlockRestrict`.
    pub(crate) fn block_limit(&self, p: PlayerId) -> usize {
        let mut limit = usize::MAX;
        if self.knows(|r| matches!(r, Rule::BlockLimit { .. })) {
            self.each_law(
                |r| matches!(r, Rule::BlockLimit { .. }),
                |rule, ctx| {
                    if let Rule::BlockLimit { defender, most } = rule
                        && self.fits_player(defender, p, ctx)
                    {
                        limit = limit.min(usize::try_from(self.amount(most, ctx, &[])).unwrap_or(0));
                    }
                },
            );
        }
        limit
    }

    /// Java: `StaticAbilityCantAttackBlock.canAttackHaste`.
    pub(crate) fn attacks_as_if_haste(&self, attacker: CardId, whom: Target) -> bool {
        self.knows(|r| matches!(r, Rule::AttacksAsIfHaste { .. })) && {
            let attacker = self.snap(attacker);
            self.any_law(None, |rule, ctx| match rule {
                Rule::AttacksAsIfHaste { card, whom: f } => {
                    self.fits(card, &attacker, ctx) && self.fits_target(f, whom, ctx)
                }
                _ => false,
            })
        }
    }

    /// Which of these have to attack because of those that do. Java: `StaticAbilityMustAttack.getAttackRequirements`.
    pub(crate) fn attack_along(&self, attacking: &[CardId], able: &[CardId]) -> Vec<CardId> {
        let mut out = Vec::new();
        if self.knows(|r| matches!(r, Rule::AttackTogether { .. })) {
            self.each_law(
                |r| matches!(r, Rule::AttackTogether { .. }),
                |rule, ctx| {
                    let Rule::AttackTogether { card, others } = rule else { return };
                    let starts = |a: &CardId| self.fits(card, &self.snap(*a), ctx);
                    let follows = |b: &CardId| {
                        self.fits(others, &self.snap(*b), ctx) && attacking.iter().any(|a| a != b && starts(a))
                    };
                    out.extend(able.iter().copied().filter(|b| !attacking.contains(b) && follows(b)));
                },
            );
        }
        out
    }

    /// Which of the others have to attack if this creature does, and how many rules say so. Java: the same.
    pub(crate) fn attack_causes(&self, id: CardId, others: &[CardId]) -> Vec<(CardId, usize)> {
        let mut out: Vec<(CardId, usize)> = Vec::new();
        if self.knows(|r| matches!(r, Rule::AttackTogether { .. })) {
            let card = self.snap(id);
            self.each_law(
                |r| matches!(r, Rule::AttackTogether { .. }),
                |rule, ctx| {
                    let Rule::AttackTogether { card: c, others: f } = rule else { return };
                    if !self.fits(c, &card, ctx) {
                        return;
                    }
                    for other in others.iter().filter(|o| self.fits(f, &self.snap(**o), ctx)) {
                        match out.iter_mut().find(|(o, _)| o == other) {
                            Some((_, n)) => *n += 1,
                            None => out.push((*other, 1)),
                        }
                    }
                },
            );
        }
        out
    }

    /// For each rule that makes this player attack, whom. Java: `StaticAbilityMustAttack.mustAttackSpecific`.
    pub(crate) fn player_must_attack(&self, p: PlayerId, defenders: &[Target]) -> Vec<Vec<Target>> {
        let mut out = Vec::new();
        if self.knows(|r| matches!(r, Rule::PlayerMustAttack { .. })) {
            self.each_law(
                |r| matches!(r, Rule::PlayerMustAttack { .. }),
                |rule, ctx| {
                    if let Rule::PlayerMustAttack { who, whom } = rule
                        && self.fits_player(who, p, ctx)
                    {
                        out.push(defenders.iter().copied().filter(|d| self.fits_target(whom, *d, ctx)).collect());
                    }
                },
            );
        }
        out
    }

    /// What this spell or ability has to target if it can. Java: `StaticAbilityMustTarget`.
    pub(crate) fn must_target(&self, of: &Ctx) -> Vec<Filter> {
        let mut out: Vec<Filter> = Vec::new();
        let copied = of.kind == AbilityKind::Spell && self.card(of.source.obj.id).token;
        if matches!(of.kind, AbilityKind::Spell | AbilityKind::Activated)
            && !copied
            && self.knows(|r| matches!(r, Rule::MustTarget(_)))
        {
            self.each_law(
                |r| matches!(r, Rule::MustTarget(_)),
                |rule, ctx| {
                    if let Rule::MustTarget(f) = rule
                        && ctx.you != of.you
                        && !out.contains(f)
                    {
                        out.push(f.clone());
                    }
                },
            );
        }
        out
    }

    /// Java: `StaticAbilityIgnoreHexproofShroud`.
    pub(crate) fn ignores_hexproof(&self, p: PlayerId, what: Target) -> bool {
        self.knows(|r| matches!(r, Rule::IgnoreHexproof { .. }))
            && self.any_law(None, |rule, ctx| {
                let Rule::IgnoreHexproof { what: f, who } = rule else { return false };
                self.fits_player(who, p, ctx)
                    && match what {
                        Target::Card(o) => self.fits(f, &self.snap(o.id), ctx),
                        Target::Player(q) => self.fits_player(f, q, ctx),
                        Target::Ability(_) => false,
                    }
            })
    }

    pub(crate) fn keeps_damage(&self, id: CardId) -> bool {
        self.knows(|r| matches!(r, Rule::KeepsDamage(_)))
            && self.any_law(None, |rule, ctx| matches!(rule, Rule::KeepsDamage(f) if self.fits(f, &self.snap(id), ctx)))
    }

    pub(crate) fn no_legend_rule(&self, id: CardId) -> bool {
        self.knows(|r| matches!(r, Rule::NoLegendRule(_)))
            && self
                .any_law(None, |rule, ctx| matches!(rule, Rule::NoLegendRule(f) if self.fits(f, &self.snap(id), ctx)))
    }

    pub(crate) fn cant_play_land(&self, p: PlayerId, id: CardId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantPlayLand { .. })) {
            return false;
        }
        let card = self.snap(id);
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantPlayLand { card: c, who, from } => {
                !self.ignores(p, ctx)
                    && self.fits(c, &card, ctx)
                    && self.fits_player(who, p, ctx)
                    && from.as_ref().is_none_or(|zones| zones.contains(&card.zone))
            }
            _ => false,
        })
    }

    pub(crate) fn cant_crew(&self, id: CardId) -> bool {
        self.knows(|r| matches!(r, Rule::CantCrew(_)))
            && self.any_law(None, |r, ctx| matches!(r, Rule::CantCrew(f) if self.fits(f, &self.snap(id), ctx)))
    }

    pub(crate) fn cant_be_suspected(&self, id: CardId) -> bool {
        self.any_law(None, |r, ctx| matches!(r, Rule::CantBeSuspected(f) if self.fits(f, &self.snap(id), ctx)))
    }

    /// Java: `StaticAbilityCantBeCast.cantBeActivatedAbility`.
    pub(crate) fn cant_activate(&self, p: PlayerId, id: CardId, a: &Activated) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantActivate { .. })) {
            return false;
        }
        let card = self.snap(id);
        let own = self.ctx(id);
        let bill = Bill { ctx: &own, payer: p, of: Of::Ability(a), steps: None };
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantActivate { card: c, who, zones, abilities } => {
                self.fits(c, &card, ctx)
                    && self.fits_player(who, p, ctx)
                    && zones.as_ref().is_none_or(|z| z.contains(&card.zone))
                    && (abilities.is_empty() || abilities.iter().any(|f| self.sa_matches(f, &bill, ctx)))
            }
            _ => false,
        })
    }

    pub(crate) fn cant_target(
        &self,
        t: Target,
        card: Option<&Snap>,
        by: &Ctx,
        spec: &TargetSpec,
        steps: &[Step],
    ) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantTarget { .. })) {
            return false;
        }
        self.any_law(None, |rule, ctx| {
            let Rule::CantTarget { what, source, who, zones, kind, only } = rule else { return false };
            let affected = match (t, card) {
                (Target::Player(p), _) => zones.is_none() && self.fits_player(what, p, ctx),
                (Target::Card(_), Some(card)) => {
                    let there = zones.as_ref().map_or(card.zone == Zone::Battlefield, |z| z.contains(&card.zone));
                    there && self.fits(what, card, ctx)
                }
                (Target::Card(_), None) | (Target::Ability(_), _) => false,
            };
            affected
                && self.fits(source, &by.source, ctx)
                && self.fits_player(who, by.you, ctx)
                && kind.as_ref().is_none_or(|k| k.matches(by.kind, false))
                && only.as_ref().is_none_or(|only| {
                    // Java: every targeting part of the root ability, and its sub-abilities, names only this. Only
                    // the parts up to this one are known here; no script has a later part that targets nothing else.
                    let written = |s: &TargetSpec| {
                        s.limits.iter().any(|l| {
                            matches!(l, TargetLimit::Written(w)
                                if w.contains(only.as_str()) && !w.contains(',') && !w.contains(&format!("non{only}")))
                        })
                    };
                    written(spec) && steps.iter().filter_map(|s| s.effect.target.as_ref()).all(written)
                })
        })
    }

    // --- players and damage ---

    pub(crate) fn cant_gain_life(&self, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantGainLife(_))) {
            return false;
        }
        self.any_law(None, |r, ctx| matches!(r, Rule::CantGainLife(f) if self.fits_player(f, p, ctx)))
    }

    pub(crate) fn cant_venture(&self, p: PlayerId) -> bool {
        self.any_law(None, |r, ctx| matches!(r, Rule::CantVenture(f) if self.fits_player(f, p, ctx)))
    }

    pub(crate) fn cant_lose_life(&self, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantLoseLife(_))) {
            return false;
        }
        self.any_law(None, |r, ctx| matches!(r, Rule::CantLoseLife(f) if self.fits_player(f, p, ctx)))
    }

    pub(crate) fn cant_pay_life(&self, bill: &Bill<'_>) -> bool {
        self.knows(|r| matches!(r, Rule::CantPayLife(..)))
            && self.any_law(None, |r, ctx| {
                let Rule::CantPayLife(f, because) = r else { return false };
                self.fits_player(f, bill.payer, ctx) && self.is_because(because, Some(bill), ctx)
            })
    }

    pub(crate) fn cant_regenerate(&self, card: &Snap) -> bool {
        self.any_law(None, |r, ctx| matches!(r, Rule::CantRegenerate(f) if self.fits(f, card, ctx)))
    }

    pub(crate) fn cant_prevent_damage(&self, from: &Snap, to: Target, combat: bool) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantPreventDamage { .. })) {
            return false;
        }
        self.any_law(Some(from.obj.id), |rule, ctx| {
            let Rule::CantPreventDamage { source, to: whom, combat: c } = rule else { return false };
            let hit = || match to {
                Target::Player(p) => self.fits_player(whom, p, ctx),
                Target::Card(o) => self.fits(whom, &self.snap(o.id), ctx),
                Target::Ability(_) => false,
            };
            c.is_none_or(|c| c == combat) && self.fits(source, from, ctx) && hit()
        })
    }
}
