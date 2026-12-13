//! Static abilities that forbid, allow or require something. They are asked each time it matters.
//! Java: the `staticability/StaticAbilityCant...` classes and their neighbours.

use std::sync::Arc;

use forge_cards::StaticMode;

use crate::cost::{Bill, Of};
use crate::events::Happened;
use crate::lower::{Lower, Lowered, Reader, any_zones, counter_kind};
use crate::rules::{
    ANY_COLOR, Activated, Amount, COLORLESS_MANA, CardRules, Condition, Cost, CounterKind, Defined, Extra, Face,
    Filter, Kw, SaFilter, Static, Trigger, Way, Zone,
};
use crate::state::{AbilityKind, CardId, Cast, Ctx, Game, PlayerId, Snap, Target};
use forge_cards::mana::Colors;

#[derive(Clone, Debug, PartialEq)]
pub struct Law {
    pub rule: Rule,
    pub conditions: Vec<Condition>,
    /// Where its card has to be. `None` is the battlefield.
    pub zones: Option<Vec<Zone>>,
}

/// Filters that are left out match everything.
#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    CantAttack {
        card: Option<Filter>,
        whom: Option<Filter>,
        /// Not if this describes the defending player.
        unless: Option<Filter>,
    },
    CantBlock(Option<Filter>),
    CantBlockBy {
        attacker: Option<Filter>,
        blocker: Option<Filter>,
        defender: Option<Filter>,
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
    },
    CantPlayLand {
        card: Option<Filter>,
        who: Option<Filter>,
    },
    CastWithFlash {
        card: Option<Filter>,
        who: Option<Filter>,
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
    },
    /// Abilities of these cards trigger once more.
    TriggersAgain(AboutTriggers),
    /// Abilities do not trigger.
    NoTriggers(AboutTriggers),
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
    CantSacrifice(Option<Filter>),
    /// These can't be attached to those.
    CantAttach {
        card: Option<Filter>,
        to: Option<Filter>,
        except: Option<Filter>,
        /// The exception only means that what is attached already stays.
        only_stays: bool,
    },
    CantPutCounter {
        card: Option<Filter>,
        kind: Option<CounterKind>,
    },
    CantGainLife(Option<Filter>),
    /// They can't draw more than this many cards in a turn.
    DrawLimit {
        who: Option<Filter>,
        most: i32,
    },
    BlocksShadow {
        attacker: Option<Filter>,
        blocker: Option<Filter>,
    },
    /// Hexproof of this does not stop them.
    IgnoreHexproof {
        what: Option<Filter>,
        who: Option<Filter>,
    },
    /// Damage on these stays in the cleanup step.
    KeepsDamage(Option<Filter>),
    NoLegendRule(Option<Filter>),
    CantLoseLife(Option<Filter>),
    CantPayLife(Option<Filter>),
    /// Mana can or must be spent as though it were other mana.
    SpentAs {
        who: Option<Filter>,
        card: Option<Filter>,
        /// For one of these, unless there are none.
        abilities: Vec<SaFilter>,
        how: Vec<SpentAs>,
    },
    /// These spells can also be cast for this in addition, which makes them cost less.
    OffersExtra {
        card: Option<Filter>,
        spells: Vec<SaFilter>,
        who: Option<Filter>,
        extra: Extra,
        cost: Box<Cost>,
    },
    /// This spell can only be paid for with mana from sources like this, or unlike this.
    ManaFrom {
        source: Filter,
        unlike: bool,
    },
    CantRegenerate(Option<Filter>),
    CantCrew(Option<Filter>),
    CantBeSuspected(Option<Filter>),
    /// These add something else than their power where creatures are tapped for that.
    TapPower {
        card: Option<Filter>,
        abilities: Vec<SaFilter>,
        value: TapPower,
    },
    CantPreventDamage {
        source: Option<Filter>,
        to: Option<Filter>,
        combat: Option<bool>,
    },
}

/// Mana of the kinds `from` can also be spent as the kinds `to`, or only as those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpentAs {
    pub from: u8,
    pub to: u8,
    pub only: bool,
}

impl SpentAs {
    /// `AnyType->AnyColor`, `nonWhite<-C`, ... Java: `AbilityUtils.applyManaColorConversion`.
    pub(crate) fn parse(text: &str) -> Option<Vec<Self>> {
        const ANY: u8 = ANY_COLOR | COLORLESS_MANA;
        let kinds = |text: &str| match text {
            "AnyColor" => Some(ANY_COLOR),
            "AnyType" => Some(ANY),
            _ => {
                let (not, name) = text.strip_prefix("non").map_or((false, text), |t| (true, t));
                let word = Colors::from_name(name).filter(|c| c.count() == 1).map(|c| c.0);
                let set = word.or_else(|| crate::lower::mana_kinds(name))?;
                Some(if not { set ^ ANY } else { set })
            }
        };
        let one = |pair: &str| {
            let (from, to, only) = match pair.split_once("->") {
                Some((from, to)) => (from, to, false),
                None => pair.split_once("<-").map(|(from, to)| (from, to, true))?,
            };
            Some(Self { from: kinds(from)?, to: kinds(to)?, only })
        };
        text.split(' ').map(one).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TapPower {
    Toughness,
    More(Amount),
}

/// Which triggered abilities something is about, and what they trigger on.
#[derive(Clone, Debug, PartialEq)]
pub struct AboutTriggers {
    pub card: Option<Filter>,
    /// Kinds of events by their script names.
    pub modes: Option<Vec<String>>,
    pub cause: Option<Filter>,
    pub from: Option<Vec<Zone>>,
    pub to: Option<Vec<Zone>>,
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

    fn matches(&self, kind: AbilityKind, mana: bool) -> bool {
        let right = match kind {
            AbilityKind::Spell => self.spells,
            AbilityKind::Activated => self.activated,
            AbilityKind::Triggered => self.triggered,
            AbilityKind::None => false,
        };
        right && (self.mana_abilities || !mana)
    }
}

impl Lower<'_> {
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
        for mode in modes {
            let rules = match mode {
                M::CantAttack => vec![Rule::CantAttack {
                    card: filter("ValidCard")?,
                    whom: filter("Target")?,
                    unless: r.get("UnlessDefender").map(|p| self.filter(&format!("Player.{p}"))).transpose()?,
                }],
                M::CantBlock => vec![Rule::CantBlock(filter("ValidCard")?)],
                M::CantBlockBy => {
                    // these parts of a filter can be overruled by other abilities
                    let blocker = r.get("ValidBlocker").unwrap_or_default();
                    if blocker.contains("withoutShadow") {
                        return Err("value CantBlockBy ValidBlocker$ withoutShadow".to_owned());
                    }
                    vec![Rule::CantBlockBy {
                        attacker: filter("ValidAttacker")?,
                        blocker: filter("ValidBlocker")?,
                        defender: filter("ValidDefender")?,
                    }]
                }
                M::IgnoreLandwalk => vec![Rule::IgnoreLandwalk {
                    attacker: filter("ValidAttacker")?,
                    blocker: filter("ValidBlocker")?,
                    keyword: r.get("ValidKeyword").map(str::to_owned),
                }],
                M::MustAttack => vec![Rule::MustAttack {
                    creature: filter("ValidCreature")?,
                    whom: r.get("MustAttack").map(|d| self.defined(d)).transpose()?,
                }],
                M::CanAttackDefender => {
                    vec![Rule::CanAttack { card: filter("ValidCard")?, whom: filter("ValidAttacked")? }]
                }
                M::MinMaxBlocker => {
                    if r.get("Min") == Some("All") {
                        return Err("value MinMaxBlocker Min$ All".to_owned());
                    }
                    vec![Rule::MinMaxBlockers { card: filter("ValidCard")?, min: amount("Min")?, max: amount("Max")? }]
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
                }],
                M::Panharmonicon | M::DisableTriggers => {
                    let modes = r.get("ValidMode").map(|m| m.split(',').map(str::to_owned).collect::<Vec<_>>());
                    let about = AboutTriggers {
                        card: filter("ValidCard")?,
                        cause: filter("ValidCause")?,
                        from: zones("Origin")?,
                        to: zones("Destination")?,
                        modes,
                    };
                    vec![if *mode == M::Panharmonicon { Rule::TriggersAgain(about) } else { Rule::NoTriggers(about) }]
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
                }],
                M::CantSacrifice => vec![Rule::CantSacrifice(filter("ValidCard")?)],
                M::CantPutCounter => {
                    // players do not get counters yet
                    let kind = r.get("CounterType").map(counter_kind).transpose()?;
                    vec![Rule::CantPutCounter { card: Some(self.filter(r.need("ValidCard")?)?), kind }]
                }
                M::MustBlock => vec![Rule::MustBlock(filter("ValidCreature")?)],
                M::CastWithFlash => {
                    if r.get("ValidSA").is_some_and(|v| v != "Spell") {
                        return Err("param CastWithFlash ValidSA".to_owned());
                    }
                    vec![Rule::CastWithFlash { card: filter("ValidCard")?, who: filter("Caster")? }]
                }
                M::CantPlayLand => {
                    vec![Rule::CantPlayLand { card: filter("ValidCard")?, who: filter("Player")? }]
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
                }],
                M::CantDraw => {
                    let most = r.get("DrawLimit").unwrap_or("0");
                    let most = most.parse().map_err(|_| r.bad("DrawLimit", most))?;
                    vec![Rule::DrawLimit { who: filter("ValidPlayer")?, most }]
                }
                M::CanBlockIfShadow => {
                    vec![Rule::BlocksShadow { attacker: filter("ValidAttacker")?, blocker: filter("ValidBlocker")? }]
                }
                M::IgnoreHexproof => {
                    vec![Rule::IgnoreHexproof { what: filter("ValidEntity")?, who: filter("Activator")? }]
                }
                M::NoCleanupDamage => vec![Rule::KeepsDamage(filter("ValidCard")?)],
                M::IgnoreLegendRule => vec![Rule::NoLegendRule(filter("ValidCard")?)],
                M::CantGainLife => vec![Rule::CantGainLife(filter("ValidPlayer")?)],
                M::CantLoseLife => {
                    vec![Rule::CantLoseLife(filter("ValidPlayer")?), Rule::CantPayLife(filter("ValidPlayer")?)]
                }
                M::CantChangeLife => vec![
                    Rule::CantGainLife(filter("ValidPlayer")?),
                    Rule::CantLoseLife(filter("ValidPlayer")?),
                    Rule::CantPayLife(filter("ValidPlayer")?),
                ],
                M::ManaConvert => vec![Rule::SpentAs {
                    who: filter("ValidPlayer")?,
                    card: filter("ValidCard")?,
                    abilities: match r.get("ValidSA") {
                        None => Vec::new(),
                        Some(list) => list.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?,
                    },
                    how: {
                        let text = r.need("ManaConversion")?;
                        SpentAs::parse(text).ok_or_else(|| r.bad("ManaConversion", text))?
                    },
                }],
                // a card's own extra cost is read with its other costs
                M::OptionalCost if r.get("ReduceColor").is_some() => vec![Rule::OffersExtra {
                    card: filter("ValidCard")?,
                    spells: r
                        .get("ValidSA")
                        .map_or(Ok(Vec::new()), |v| v.split(',').map(|f| self.sa_filter(f)).collect::<Lowered<_>>())?,
                    who: filter("Activator")?,
                    extra: {
                        let color = r.need("ReduceColor")?;
                        let known = crate::cost::LESS_COLOR.iter().find(|(_, c)| *c == color);
                        known.ok_or_else(|| r.bad("ReduceColor", color))?.0
                    },
                    cost: Box::new(self.extra(r.need("Cost")?)?),
                }],
                M::ManaRestriction => {
                    if r.get("EffectZone") != Some("All") {
                        return Err("param ManaRestriction EffectZone".to_owned());
                    }
                    vec![Rule::ManaFrom {
                        source: self.filter(r.need("ValidSource")?)?,
                        unlike: r.flag("InvertValidSource")?,
                    }]
                }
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
                M::CantRegenerate => vec![Rule::CantRegenerate(filter("ValidCard")?)],
                M::CantPreventDamage => vec![Rule::CantPreventDamage {
                    source: filter("ValidSource")?,
                    to: filter("Affected")?,
                    combat: r.get("IsCombat").map(|v| v == "True"),
                }],
                _ => return Ok(None),
            };
            out.extend(rules);
        }
        let law = |rule| Static::Law(Law { rule, conditions: conditions.to_vec(), zones: at.clone() });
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
    fn knows(&self, kind: impl Fn(&Rule) -> bool) -> bool {
        self.cards.iter().any(|c| c.rules.statics.iter().any(|s| matches!(&**s, Static::Law(law) if kind(&law.rule))))
    }

    /// Whether any rule that is in effect right now passes the test. `also` is a card whose own rules
    /// count wherever it is.
    fn any_law(&self, also: Option<CardId>, test: impl Fn(&Rule, &Ctx) -> bool) -> bool {
        self.laws(also, |rule, ctx| test(rule, ctx).then_some(())).is_some()
    }

    /// Every rule of this kind that is in effect right now.
    pub(crate) fn each_law(&self, kind: impl Fn(&Rule) -> bool, mut each: impl FnMut(&Rule, &Ctx)) {
        let cards = self.cards.iter().enumerate().filter(|(_, c)| !c.rules.statics.is_empty());
        for (i, c) in cards.filter(|(_, c)| !matches!(c.zone, Zone::Nowhere | Zone::Library | Zone::Hand)) {
            for s in &c.rules.statics {
                let Static::Law(law) = &**s else { continue };
                if !kind(&law.rule) || !law.works_in(c.zone) {
                    continue;
                }
                let ctx = self.ctx(CardId(i as u32));
                if self.all_hold(&law.conditions, &ctx) {
                    each(&law.rule, &ctx);
                }
            }
        }
    }

    fn laws<T>(&self, also: Option<CardId>, test: impl Fn(&Rule, &Ctx) -> Option<T>) -> Option<T> {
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
                if !law.works_in(c.zone) {
                    continue;
                }
                let ctx = self.ctx(id);
                if let Some(found) = test(&law.rule, &ctx)
                    && self.all_hold(&law.conditions, &ctx)
                {
                    return Some(found);
                }
            }
        }
        None
    }

    fn fits(&self, f: &Option<Filter>, card: &Snap, ctx: &Ctx) -> bool {
        f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
    }

    fn fits_player(&self, f: &Option<Filter>, p: PlayerId, ctx: &Ctx) -> bool {
        f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
    }

    fn fits_target(&self, f: &Option<Filter>, t: Target, ctx: &Ctx) -> bool {
        match t {
            Target::Player(p) => self.fits_player(f, p, ctx),
            Target::Card(o) => self.known(o).is_some_and(|s| self.fits(f, &s, ctx)),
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
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantAttack { card: c, whom, unless } => {
                self.fits(c, &card, ctx)
                    && self.fits_target(whom, defender, ctx)
                    && !(unless.is_some() && self.fits_target(unless, defender, ctx))
            }
            _ => false,
        })
    }

    pub(crate) fn must_attack(&self, id: CardId) -> bool {
        let card = self.snap(id);
        // CR 506.2: nobody attacks themselves
        let other = |t: &Target| matches!(t, Target::Player(p) if *p != self.active);
        let wanted = |rule: &Rule, ctx: &Ctx| match rule {
            Rule::MustAttack { creature, whom } => {
                self.fits(creature, &card, ctx)
                    && whom.as_ref().is_none_or(|d| self.defined(d, ctx, &[]).iter().any(other))
            }
            _ => false,
        };
        card.now.kws.has(Kw::MustAttack) || self.any_law(None, wanted)
    }

    pub(crate) fn cant_block(&self, blocker: &Snap) -> bool {
        let forbidden = |rule: &Rule, ctx: &Ctx| matches!(rule, Rule::CantBlock(c) if self.fits(c, blocker, ctx));
        blocker.now.kws.has(Kw::CantBlock) || self.any_law(None, forbidden)
    }

    /// Whether a static ability stops `blocker` from blocking `attacker`.
    pub(crate) fn cant_block_by(&self, attacker: &Snap, blocker: &Snap) -> bool {
        attacker.now.kws.has(Kw::Unblockable)
            || self.guarded_from_blocks(attacker, blocker)
            || self.any_law(None, |rule, ctx| match rule {
                Rule::CantBlockBy { attacker: a, blocker: b, defender } => {
                    self.fits(a, attacker, ctx)
                        && self.fits(b, blocker, ctx)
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
        let card = self.snap(attacker);
        let mut limits = (if card.now.kws.has(Kw::Menace) { 2 } else { 1 }, usize::MAX);
        let found = std::cell::RefCell::new(&mut limits);
        let size = |n: i32| usize::try_from(n).unwrap_or(0);
        self.any_law(None, |rule, ctx| {
            if let Rule::MinMaxBlockers { card: c, min, max } = rule
                && self.fits(c, &card, ctx)
            {
                let mut limits = found.borrow_mut();
                min.iter().for_each(|n| limits.0 = size(self.amount(n, ctx, &[])));
                max.iter().for_each(|n| limits.1 = size(self.amount(n, ctx, &[])));
            }
            false
        });
        limits
    }

    /// How much combat damage a creature assigns.
    pub(crate) fn combat_power(&self, card: &Snap) -> i32 {
        if self.any_law(None, |r, ctx| matches!(r, Rule::NoCombatDamage(c) if self.fits(c, card, ctx))) {
            0
        } else if self.any_law(None, |r, ctx| matches!(r, Rule::DamageByToughness(c) if self.fits(c, card, ctx))) {
            card.now.toughness
        } else {
            card.now.power
        }
    }

    /// Whether a creature assigns its damage as though it weren't blocked: always, or if its
    /// controller likes.
    pub(crate) fn as_unblocked(&self, card: &Snap) -> (bool, bool) {
        let rule = |wanted: bool| {
            self.any_law(None, |rule, ctx| {
                matches!(rule, Rule::AsUnblocked { card: c, optional } if *optional == wanted && self.fits(c, card, ctx))
            })
        };
        (rule(false), rule(true))
    }

    pub(crate) fn has_to_block(&self, blocker: &Snap) -> bool {
        self.any_law(None, |rule, ctx| matches!(rule, Rule::MustBlock(c) if self.fits(c, blocker, ctx)))
    }

    /// `stays` is for something that is attached already.
    pub(crate) fn cant_attach(&self, id: CardId, to: CardId, stays: bool) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantAttach { .. })) {
            return false;
        }
        let (card, host) = (self.snap(id), self.snap(to));
        self.any_law(None, |rule, ctx| {
            let Rule::CantAttach { card: c, to: t, except, only_stays } = rule else { return false };
            let excepted = (stays || !only_stays) && except.as_ref().is_some_and(|f| self.matches(f, &card, ctx));
            self.fits(c, &card, ctx) && self.fits(t, &host, ctx) && !excepted
        })
    }

    pub(crate) fn cant_sacrifice(&self, id: CardId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantSacrifice(_))) {
            return false;
        }
        let card = self.snap(id);
        self.any_law(None, |rule, ctx| matches!(rule, Rule::CantSacrifice(c) if self.fits(c, &card, ctx)))
    }

    pub(crate) fn cant_put_counter(&self, card: &Snap, kind: &CounterKind) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantPutCounter { .. })) {
            return false;
        }
        self.any_law(None, |rule, ctx| match rule {
            Rule::CantPutCounter { card: c, kind: k } => {
                k.as_ref().is_none_or(|k| k == kind) && self.fits(c, card, ctx)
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
    /// battlefield for abilities that look back in time.
    ///
    /// Java has special cases for some kinds of events that are not here yet, such as
    /// `ChangesZoneAll`; they have to be added to `concerns` together with those events.
    pub(crate) fn trigger_count(
        &self,
        trigger: &Trigger,
        source: &Arc<Snap>,
        event: &Happened,
        before: &[Arc<Snap>],
    ) -> Option<usize> {
        let (silent, more) = self.trigger_counts(trigger, source, event, before);
        (!silent).then_some(more)
    }

    /// Whether it does not trigger, and how many more times it does if that is not so.
    pub(crate) fn trigger_counts(
        &self,
        trigger: &Trigger,
        source: &Arc<Snap>,
        event: &Happened,
        before: &[Arc<Snap>],
    ) -> (bool, usize) {
        if !self.knows(|r| matches!(r, Rule::TriggersAgain(_) | Rule::NoTriggers(_))) {
            return (false, 0);
        }
        let concerns = |about: &AboutTriggers, ctx: &Ctx| {
            let mode = trigger.event.mode();
            let cause = |c: &Arc<Snap>| self.fits(&about.cause, c, ctx);
            self.fits(&about.card, source, ctx)
                && about.modes.as_ref().is_none_or(|m| m.iter().any(|m| m == mode))
                && match event {
                    Happened::Moved { from, to, card, .. } => {
                        cause(card)
                            && about.from.as_ref().is_none_or(|z| z.contains(from))
                            && about.to.as_ref().is_none_or(|z| z.contains(to))
                    }
                    Happened::Attacks { card, .. } | Happened::Cast { card, .. } => cause(card),
                    _ => true,
                }
        };
        let (mut silent, mut more) = (false, 0);
        let mut look = |host: &Arc<Snap>| {
            for s in &host.rules.statics {
                let Static::Law(law) = &**s else { continue };
                if !law.works_in(host.zone) {
                    continue;
                }
                let ctx = self.ctx_of(Arc::clone(host));
                match &law.rule {
                    Rule::NoTriggers(about) => silent |= concerns(about, &ctx) && self.all_hold(&law.conditions, &ctx),
                    // Java: ValidZone is the battlefield unless it says otherwise
                    Rule::TriggersAgain(about) if source.zone == Zone::Battlefield => {
                        more += usize::from(concerns(about, &ctx) && self.all_hold(&law.conditions, &ctx));
                    }
                    _ => {}
                }
            }
        };
        let back = trigger.event.looks_back() && !before.is_empty();
        if back {
            before.iter().for_each(&mut look);
        }
        for (i, c) in self.cards.iter().enumerate() {
            let here =
                matches!(c.zone, Zone::Battlefield | Zone::Command | Zone::Graveyard | Zone::Exile | Zone::Stack);
            if here && !c.rules.statics.is_empty() && !(back && c.zone == Zone::Battlefield) {
                look(&self.snap(CardId(i as u32)));
            }
        }
        (silent, more)
    }

    // --- spells and abilities ---

    pub(crate) fn cant_cast(&self, p: PlayerId, spell: &Arc<Snap>, sorcery_time: bool) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantBeCast { .. })) {
            return false;
        }
        // Java has already put it on the stack when it asks
        let cast = Cast { way: Way::default(), alt: None, from: spell.zone, by: p };
        let card = Snap { controller: p, zone: Zone::Stack, cast: Some(cast), ..Snap::clone(spell) };
        self.any_law(Some(spell.obj.id), |rule, ctx| match rule {
            Rule::CantBeCast { card: c, who, from, unless_sorcery_time, after } => {
                let cast = || self.cast_this_turn.iter().filter(|s| s.controller == p && self.fits(c, s, ctx)).count();
                self.fits(c, &card, ctx)
                    && self.fits_player(who, p, ctx)
                    && from.as_ref().is_none_or(|z| z.contains(&spell.zone))
                    && !(*unless_sorcery_time && sorcery_time)
                    && after.is_none_or(|n| cast() >= n)
            }
            _ => false,
        })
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
            Rule::CastWithFlash { card: c, who } => self.fits(c, card, ctx) && self.fits_player(who, p, ctx),
            _ => false,
        })
    }

    /// How many of `n` cards this player can draw. Java: `StaticAbilityCantDraw.canDrawAmount`.
    pub(crate) fn can_draw(&self, p: PlayerId, n: i32) -> i32 {
        if !self.knows(|r| matches!(r, Rule::DrawLimit { .. })) {
            return n;
        }
        let left = std::cell::Cell::new(n);
        self.any_law(None, |rule, ctx| {
            if let Rule::DrawLimit { who, most } = rule
                && self.fits_player(who, p, ctx)
            {
                left.set(left.get().min((most - self.player(p).drawn).max(0)));
            }
            false
        });
        left.get()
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

    /// Java: `StaticAbilityIgnoreHexproofShroud`.
    pub(crate) fn ignores_hexproof(&self, p: PlayerId, what: Target) -> bool {
        self.knows(|r| matches!(r, Rule::IgnoreHexproof { .. }))
            && self.any_law(None, |rule, ctx| {
                let Rule::IgnoreHexproof { what: f, who } = rule else { return false };
                self.fits_player(who, p, ctx)
                    && match what {
                        Target::Card(o) => self.fits(f, &self.snap(o.id), ctx),
                        Target::Player(q) => self.fits_player(f, q, ctx),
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
            Rule::CantPlayLand { card: c, who } => self.fits(c, &card, ctx) && self.fits_player(who, p, ctx),
            _ => false,
        })
    }

    /// What each kind of mana can be spent as to pay for this, if anything changes that.
    pub(crate) fn mana_spent_as(&self, bill: &Bill<'_>) -> Option<[u8; 6]> {
        let mut changes: Vec<SpentAs> = Vec::new();
        if bill.is_spell()
            && let Some(m) = self.may_play(self.card_of(bill).cast.and_then(|c| c.way.permit))
        {
            changes.extend(m.spent_as);
        }
        let known = |r: &Rule| matches!(r, Rule::SpentAs { .. });
        if self.knows(known) {
            let card = self.card_of(bill);
            let effect = matches!(bill.of, Of::Effect | Of::Upkeep);
            self.each_law(known, |rule, ctx| {
                let Rule::SpentAs { who, card: f, abilities, how } = rule else { return };
                let fits = abilities.is_empty() || !effect && abilities.iter().any(|f| self.sa_matches(f, bill, ctx));
                if fits && self.fits_player(who, bill.payer, ctx) && self.fits(f, &card, ctx) {
                    changes.extend(how);
                }
            });
        }
        if changes.is_empty() {
            return None;
        }
        let uses = |k: usize| {
            let about = changes.iter().filter(|c| c.from & (1 << k) != 0);
            let (only, more): (Vec<&SpentAs>, Vec<&SpentAs>) = about.partition(|c| c.only);
            more.iter().fold(1 << k, |set, c| set | c.to) & only.iter().fold(63, |set, c| set & c.to)
        };
        Some(std::array::from_fn(uses))
    }

    /// The rules of a spell that is about to be cast, with what other cards offer to pay in addition.
    pub(crate) fn with_offers(&self, rules: Arc<CardRules>, spell: &Arc<Snap>, p: PlayerId) -> Arc<CardRules> {
        let known = |r: &Rule| matches!(r, Rule::OffersExtra { .. });
        if !self.knows(known) {
            return rules;
        }
        let own = Ctx { you: p, ..self.ctx_of(Arc::clone(spell)) };
        let bill = Bill { ctx: &own, payer: p, of: Of::Spell, steps: None };
        let mut more = Vec::new();
        self.each_law(known, |rule, ctx| {
            let Rule::OffersExtra { card, spells, who, extra, cost } = rule else { return };
            if self.fits(card, spell, ctx)
                && self.fits_player(who, p, ctx)
                && (spells.is_empty() || spells.iter().any(|f| self.sa_matches(f, &bill, ctx)))
                // several can offer the same, and then each can be paid
                && !more.iter().any(|(e, c)| e == extra && *c != **cost)
            {
                more.push((*extra, (**cost).clone()));
            }
        });
        if more.is_empty() {
            return rules;
        }
        let mut rules = Arc::unwrap_or_clone(rules);
        rules.optional.splice(0..0, more);
        Arc::new(rules)
    }

    /// Whether mana from this source can be spent on this at all. Only the spell itself limits that.
    pub(crate) fn takes_mana_from(&self, source: &Arc<Snap>, bill: &Bill<'_>) -> bool {
        if !bill.is_spell() {
            return true;
        }
        let spell = self.card_of(bill);
        spell.rules.statics.iter().all(|s| match &**s {
            Static::Law(Law { rule: Rule::ManaFrom { source: f, unlike }, conditions, .. }) => {
                let ctx = self.ctx_of(Arc::clone(&spell));
                !self.all_hold(conditions, &ctx) || self.matches(f, source, &ctx) != *unlike
            }
            _ => true,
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

    pub(crate) fn cant_target(&self, t: Target, card: Option<&Snap>, by: &Ctx) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantTarget { .. })) {
            return false;
        }
        self.any_law(None, |rule, ctx| {
            let Rule::CantTarget { what, source, who, zones, kind } = rule else { return false };
            let affected = match (t, card) {
                (Target::Player(p), _) => zones.is_none() && self.fits_player(what, p, ctx),
                (Target::Card(_), Some(card)) => {
                    let there = zones.as_ref().map_or(card.zone == Zone::Battlefield, |z| z.contains(&card.zone));
                    there && self.fits(what, card, ctx)
                }
                (Target::Card(_), None) => false,
            };
            affected
                && self.fits(source, &by.source, ctx)
                && self.fits_player(who, by.you, ctx)
                && kind.as_ref().is_none_or(|k| k.matches(by.kind, false))
        })
    }

    // --- players and damage ---

    pub(crate) fn cant_gain_life(&self, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantGainLife(_))) {
            return false;
        }
        self.any_law(None, |r, ctx| matches!(r, Rule::CantGainLife(f) if self.fits_player(f, p, ctx)))
    }

    pub(crate) fn cant_lose_life(&self, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantLoseLife(_))) {
            return false;
        }
        self.any_law(None, |r, ctx| matches!(r, Rule::CantLoseLife(f) if self.fits_player(f, p, ctx)))
    }

    pub(crate) fn cant_pay_life(&self, p: PlayerId) -> bool {
        if !self.knows(|r| matches!(r, Rule::CantPayLife(_))) {
            return false;
        }
        self.any_law(None, |r, ctx| matches!(r, Rule::CantPayLife(f) if self.fits_player(f, p, ctx)))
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
            };
            c.is_none_or(|c| c == combat) && self.fits(source, from, ctx) && hit()
        })
    }
}
