//! Filters for cards that few cards use: what a card is like, where it lies among others, and what it
//! has done. Java: `CardProperty` and `CardStateProperty`.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::{Colors, ManaSymbol};

use crate::chars::{creature_types, mana_value, shares};
use crate::cost::{Bill, Of};
use crate::lower::{Lower, Lowered, counter_kind};
use crate::rules::{Alt, Amount, Cmp, CounterKind, Defined, Filter, Prop, SaFilter, Shared, Zone};
use crate::state::{Ctx, Game, Obj, PlayerId, Snap, Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Total,
    BasePower,
    BaseToughness,
    Colors,
    Types,
    CreatureTypes,
    /// What it enters with.
    Loyalty,
}

/// Cards to compare the mana value of a card with.
#[derive(Clone, Debug, PartialEq)]
pub enum Among {
    /// On the battlefield, perhaps only those of some players.
    Permanents(Filter, Option<Defined>),
    Remembered,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Land {
    /// More than you do, or at least as many.
    More,
    AsMany,
    Some(Cmp, Amount),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// It has an activated ability like this.
    HasAbility(SaFilter),
    Size(Size, Cmp, Amount),
    /// Its power is not what it says it is.
    PowerChanged,
    PowerRaised,
    /// Turned face up this turn.
    TurnedUp,
    /// Exiled because it was cast with warp.
    Warped,
    /// It matches another filter as well.
    Fits(Filter),
    /// Attacked, blocked or was blocked since your last upkeep.
    FoughtSince([bool; 3]),
    /// It attacks, and something made it do so.
    HadToAttack,
    EnlistedInCombat,
    /// Exiled to cast the source with delve.
    Delved,
    /// Shares a color with the last spell that was cast this turn.
    LikeLastCast,
    /// The source has dealt damage to it in this game.
    HurtBySource,
    /// You have cast a spell with that name this turn.
    NamedLikeCast,
    /// Not in the sector that the source is in, and in the one chosen for the source.
    OtherSector,
    ChosenSector,
    /// Untapped as the turn began.
    BeganUntapped,
    /// The player that the source enchants is not enchanted by anything with that name.
    NewCurse,
    /// It was put into your hand this turn.
    NewInHand,
    /// One of these blocks it now.
    BlockedBy(Defined),
    /// Controlled by whoever the first remembered card attacks.
    DefenderOfRemembered,
    /// Has a chosen color.
    ChosenColorSource,
    AllColors,
    /// Exactly two colors that are enemies.
    Enemies,
    Hybrid,
    Phyrexian,
    /// The mana cost as Java writes it, or one color that is somewhere in it.
    Cost(String),
    CostHas(Colors),
    /// Has one of these subtypes.
    Subtype(Arc<[String]>),
    Nameless,
    /// Has the name of another permanent that you control.
    NamedLikeYours,
    /// It has the name that each player the source remembers has chosen.
    NamedByRemembered,
    /// A spell with a name that was chosen for the source. Java: `SpellAbilityProperty` with `NamedSpell`.
    NamedSpell,
    /// The mana spent on the ability could pay its mana cost. Java: `CardProperty` with `CanPayManaCost`.
    CanPayManaCost,
    /// Its controller could cast it now, if it were not cast by an effect. Java: `SpellAbilityProperty` with
    /// `CouldCastTiming`.
    CouldCastTiming,
    Worthy,
    /// The front or back of a card that another card is cast as.
    Prepared,
    Extreme {
        greatest: bool,
        among: Among,
    },
    GreatestPowerInYard,
    MostCommonType,
    Shares {
        what: Alike,
        with: Option<Defined>,
        all: bool,
        other: bool,
    },
    /// It lies above the source in a graveyard, or right on it.
    Above {
        directly: bool,
    },
    /// One of the last ones in a graveyard, or the first.
    TopOfYard(usize),
    BottomOfYard,
    /// The first or last such card of a library.
    Library {
        bottom: bool,
        card: Option<Filter>,
    },
    /// Blocked by or blocking some creature this turn, right now or not anymore.
    WasBlocked(Met),
    HasBlocked(Met),
    BlockingAlone,
    SharesBlock,
    /// Attacks what the source attacks.
    AttacksWithSource,
    AttacksOneOf(Defined),
    AttacksYouOrWalker,
    /// How many creatures attacked when it did.
    AttackedWith(Cmp, Amount),
    AttackedYou,
    InBandWithSource,
    HurtOpponent,
    /// Has dealt damage, maybe combat damage, since it entered.
    EverDealtDamage {
        combat: bool,
    },
    TookNonCombatDamage,
    Damaged,
    /// Has dealt damage to the source this turn.
    HurtSource,
    Exerted,
    Fought,
    Drawn,
    Activated,
    SecondSpell,
    EnteredSinceYourTurn,
    Equipping,
    NotItsOwners,
    ControllerHas(Filter, Land),
    EnchantedPlayerOwns,
    Copy,
    CastFor(Alt),
    GotCounters {
        kind: Option<CounterKind>,
        by: Filter,
        cmp: Cmp,
        n: Amount,
    },
    /// What is attached to it, or to what it is attached.
    Wears(Filter),
    WornBy(Defined),
    /// The card can be attached to one of these.
    FitsOn(Defined),
    /// The source can be attached to it.
    TakesSource,
    /// It has devoured something.
    Devoured,
    /// The source has exploited it.
    Exploited,
    CanBeSacrificed,
    /// It can make some kind of mana that the source can make.
    MakesSameMana,
    /// Has a creature type of one of your commanders that everybody can see.
    LikeCommander,
    /// Has the color of the first mana that was spent on the ability that asks.
    ColorOfCost,
    /// It is being attacked.
    Attacked,
    /// Nothing is like that.
    Never,
    /// Phased out, and otherwise like that.
    PhasedOut(Option<(bool, Box<Prop>)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alike {
    As(Shared),
    LandType,
    PermanentType,
    AllCardTypes,
    Owner,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Met {
    Anything,
    One(Defined),
    Such(Filter),
}

impl Look {
    /// What else this refers to, if it does.
    pub(crate) fn about(&self) -> Option<&Defined> {
        match self {
            Self::BlockedBy(d)
            | Self::WasBlocked(Met::One(d))
            | Self::HasBlocked(Met::One(d))
            | Self::AttacksOneOf(d)
            | Self::WornBy(d)
            | Self::FitsOn(d)
            | Self::Shares { with: Some(d), .. } => Some(d),
            _ => None,
        }
    }
}

impl Lower<'_> {
    /// `None` if it is not one of these.
    pub(crate) fn look(self, name: &str) -> Lowered<Option<Look>> {
        let of = |text: &str| self.defined(text.trim());
        let met = |text: &str| -> Lowered<Met> {
            let text = text.trim();
            if text.is_empty() {
                return Ok(Met::Anything);
            }
            self.defined(text).map(Met::One).or_else(|_| self.filter(text).map(Met::Such))
        };
        for (prefix, size) in [
            ("totalPT_", Size::Total),
            ("basePower", Size::BasePower),
            ("baseToughness", Size::BaseToughness),
            ("numColors", Size::Colors),
            ("numTypes", Size::Types),
            ("numCreatureTypes", Size::CreatureTypes),
            ("baseLoyalty", Size::Loyalty),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                let (cmp, n) = self.compare(rest)?;
                return Ok(Some(Look::Size(size, cmp, n)));
            }
        }
        for (prefix, all, other, what) in [
            ("sharesAllCardTypesWithOther", false, true, Alike::AllCardTypes),
            ("sharesCardTypeWithOther", false, true, Alike::As(Shared::CardType)),
            ("SharesColorWithOther", false, true, Alike::As(Shared::Color)),
            ("sharesCreatureTypeWithAll", true, false, Alike::As(Shared::CreatureType)),
            ("sharesLandTypeWith", false, false, Alike::LandType),
            ("sharesPermanentTypeWith", false, false, Alike::PermanentType),
            ("sharesOwnerWith", true, false, Alike::Owner),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                let with = if rest.is_empty() { None } else { Some(of(rest)?) };
                return Ok(Some(Look::Shares { what, with, all, other }));
            }
        }
        if let Some(rest) = name.strip_prefix("greatestCMC_") {
            let (kind, of) = match rest.split_once("ControlledBy") {
                Some((kind, who)) => (kind, Some(self.defined(who)?)),
                None => (rest, None),
            };
            let kind = if kind == "NonLandPermanent" { "Permanent.nonLand" } else { kind };
            return Ok(Some(Look::Extreme { greatest: true, among: Among::Permanents(self.filter(kind)?, of) }));
        }
        for (prefix, bottom) in [("TopLibrary_", false), ("BottomLibrary", true)] {
            if let Some(rest) = name.strip_prefix(prefix) {
                let card = Some(rest.trim_start_matches('_')).filter(|f| !f.is_empty());
                return Ok(Some(Look::Library { bottom, card: card.map(|f| self.filter(f)).transpose()? }));
            }
        }
        if let Some(rest) = name.strip_prefix("ControllerControls") {
            let (kind, how) = if let Some(kind) = rest.strip_prefix("More") {
                (kind, Land::More)
            } else if let Some(kind) = rest.strip_prefix("AtLeastAsMany") {
                (kind, Land::AsMany)
            } else {
                let (kind, compare) = rest.split_once('_').unwrap_or((rest, "GE1"));
                let (cmp, n) = self.compare(compare)?;
                (kind, Land::Some(cmp, n))
            };
            return Ok(Some(Look::ControllerHas(self.filter(kind)?, how)));
        }
        if let Some(rest) = name.strip_prefix("countersReceivedThisTurn_") {
            let parts: Vec<_> = rest.split('_').collect();
            let [compare, kind, by] = parts[..] else { return Err(format!("filter {name}")) };
            let (cmp, n) = self.compare(compare)?;
            let kind = if kind == "Any" { None } else { Some(counter_kind(kind)?) };
            return Ok(Some(Look::GotCounters { kind, by: self.filter(by)?, cmp, n }));
        }
        if let Some(rest) = name.strip_prefix("attackedThisCombat ") {
            let (cmp, n) = self.compare(rest)?;
            return Ok(Some(Look::AttackedWith(cmp, n)));
        }
        Ok(Some(match name {
            "powerNOTbasePower" => Look::PowerChanged,
            "powerGTbasePower" => Look::PowerRaised,
            "turnedFaceUpThisTurn" => Look::TurnedUp,
            "attackedOrBlockedSinceYourLastUpkeep" => Look::FoughtSince([true, true, false]),
            "blockedOrBeenBlockedSinceYourLastUpkeep" => Look::FoughtSince([false, true, true]),
            "hadToAttackThisCombat" => Look::HadToAttack,
            "enlistedThisCombat" => Look::EnlistedInCombat,
            "delved" => Look::Delved,
            "warped" => Look::Warped,
            "wasDealtDamageByThisGame" => Look::HurtBySource,
            "sharesNameWith ThisTurnCast" => Look::NamedLikeCast,
            "NamedByRememberedPlayer" => Look::NamedByRemembered,
            "NamedSpell" => Look::NamedSpell,
            "CouldCastTiming" => Look::CouldCastTiming,
            "CanPayManaCost" => Look::CanPayManaCost,
            // nobody has noted anything in a draft
            "NotedGuessPhantasm" => Look::Never,
            _ if name.starts_with("NotedFor") => Look::Never,
            "startedTheTurnUntapped" => Look::BeganUntapped,
            "NameNotEnchantingEnchantedPlayer" => Look::NewCurse,
            "isBlockedByRemembered" => Look::BlockedBy(Defined::Remembered),
            "DefenderCtrlForRemembered" => Look::DefenderOfRemembered,
            "ChosenColorSource" => Look::ChosenColorSource,
            "AllColors" => Look::AllColors,
            "EnemyColor" => Look::Enemies,
            "CostsHybridMana" => Look::Hybrid,
            "CostsPhyrexianMana" => Look::Phyrexian,
            "hasANonBasicLandType" => Look::Subtype(self.types.section("LandTypes").into()),
            "noName" => Look::Nameless,
            "Worthy" => Look::Worthy,
            "prepared" => Look::Prepared,
            "lowestCMC" => {
                let cards = self.filter("Permanent.nonLand")?;
                Look::Extreme { greatest: false, among: Among::Permanents(cards, None) }
            }
            "greatestRememberedCMC" => Look::Extreme { greatest: true, among: Among::Remembered },
            "lowestRememberedCMC" => Look::Extreme { greatest: false, among: Among::Remembered },
            "yardGreatestPower" => Look::GreatestPowerInYard,
            "MostProminentCreatureTypeInLibrary" => Look::MostCommonType,
            "Above" => Look::Above { directly: false },
            "DirectlyAbove" => Look::Above { directly: true },
            "BottomGraveyard" => Look::BottomOfYard,
            "blockedByThisTurn" | "gotBlockedThisTurn" => Look::WasBlocked(Met::Anything),
            "blockedBySourceThisTurn" => Look::WasBlocked(Met::One(Defined::Source)),
            "blockedByRemembered" => Look::WasBlocked(Met::One(Defined::Remembered)),
            "blockedRemembered" => Look::HasBlocked(Met::One(Defined::Remembered)),
            "blockingAlone" => Look::BlockingAlone,
            "sharesBlockingAssignmentWith" => Look::SharesBlock,
            "attackingSame" => Look::AttacksWithSource,
            "attackingYouOrYourPW" => Look::AttacksYouOrWalker,
            "attackersBandedWith" => Look::InBandWithSource,
            "attackedYouThisTurn" => Look::AttackedYou,
            "dealtDamageToOppThisTurn" => Look::HurtOpponent,
            "dealtDamagetoAny" => Look::EverDealtDamage { combat: false },
            "dealtCombatDamagetoAny" => Look::EverDealtDamage { combat: true },
            "wasDealtNonCombatDamageThisTurn" => Look::TookNonCombatDamage,
            "isDamaged" => Look::Damaged,
            "Damaged" => Look::HurtSource,
            "FoughtThisTurn" => Look::Fought,

            "DrawnThisTurn" => Look::Drawn,
            "activated" => Look::Activated,
            "SecondSpellCastThisTurn" => Look::SecondSpell,
            "EnteredSinceYourLastTurn" => Look::EnteredSinceYourTurn,
            "equipping" => Look::Equipping,
            "OwnerDoesntControl" => Look::NotItsOwners,
            // Java looks at whose it is unless it ends in `Ctrl`, so it is not who controls it
            "EnchantedPlayerOwn" | "EnchantedPlayerCtr" => Look::EnchantedPlayerOwns,
            "copiedSpell" => Look::Copy,
            "surged" => Look::CastFor(Alt::Surge),
            "dashed" => Look::CastFor(Alt::Dash),
            "webSlinged" => Look::CastFor(Alt::WebSlinging),
            "FortifiedBy" => Look::WornBy(Defined::Source),
            "CanEnchantSource" => Look::FitsOn(Defined::Source),
            "CanEnchantEquippedBy" => Look::FitsOn(Defined::AttachedTo),
            "CanEnchantRemembered" => Look::FitsOn(Defined::Remembered),
            "CanBeEnchantedBy" => Look::TakesSource,
            "HasDevoured" => Look::Devoured,
            "SharesColorWith ActivationColor" => Look::ColorOfCost,
            "Defending" => Look::Attacked,
            "exploited" => Look::Exploited,
            "CanBeSacrificedBy" => Look::CanBeSacrificed,
            "canProduceSameManaTypeWith" => Look::MakesSameMana,
            "sharesCreatureTypeWith Commander" => Look::LikeCommander,
            // what a player noted during a draft, and nobody has drafted here. Java: `Player.getDraftNotes`
            "NotedNameNobleBanneret" | "NotedNameSmugglerCaptain" | "NotedTypes" | "NotedColor" => Look::Never,
            // Java: `CardProperty` only looks for that if it is not asked by a spell or ability, and then finds
            // that there is none. So Jester's Scepter never counters anything
            "sharesNameWith MovedToGrave" => Look::Never,
            _ => {
                if let Some(n) = name.strip_prefix("TopGraveyard").and_then(|n| n.parse().ok()) {
                    Look::TopOfYard(n)
                } else if let Some(text) = name.strip_prefix("blockedByValidThisTurn ") {
                    Look::WasBlocked(met(text)?)
                } else if let Some(text) = name.strip_prefix("blockedValidThisTurn ") {
                    Look::HasBlocked(met(text)?)
                } else if let Some(rest) = name.strip_prefix("phasedOut") {
                    Look::PhasedOut(if rest.is_empty() {
                        None
                    } else {
                        let (negated, prop) = self.prop(rest)?;
                        Some((negated, Box::new(prop)))
                    })
                } else if let Some(text) = name.strip_prefix("hasAbility ").filter(|t| t.starts_with("Activated")) {
                    Look::HasAbility(self.sa_filter(text)?)
                } else if let Some(text) = name.strip_prefix("attacking ") {
                    Look::AttacksOneOf(of(text)?)
                } else if let Some(text) = name.strip_prefix("EquippedByValid ") {
                    Look::Wears(self.filter(text)?)
                } else if let Some(text) = name.strip_prefix("EquippedBy") {
                    Look::WornBy(of(text)?)
                } else if let Some(color) = name.strip_prefix("ManaCostPartial") {
                    Look::CostHas(Colors::from_name(color).ok_or_else(|| format!("filter {name}"))?)
                } else if let Some(cost) = name.strip_prefix("ManaCost").filter(|c| c.parse::<i32>().is_ok()) {
                    Look::Cost(cost.to_owned())
                } else {
                    return Ok(None);
                }
            }
        }))
    }
}

impl Game {
    pub(crate) fn looks(&self, look: &Look, card: &Snap, ctx: &Ctx) -> bool {
        let source = &ctx.source;
        let types = card.types();
        let attacks = || self.combat.iter().flat_map(|c| &c.attacks);
        let attacked = |o: Obj| attacks().find(|a| a.attacker == o).map(|a| a.defender);
        let mana = card.rules.mana_cost.as_ref();
        let symbols = || mana.into_iter().flat_map(|m| &m.symbols);
        let in_yard = |o: Obj| self.player(card.owner).graveyard.iter().position(|id| *id == o.id);
        match look {
            Look::Size(what, cmp, n) => {
                let size = match what {
                    Size::Total => card.now.power + card.now.toughness,
                    Size::BasePower => card.now.own_size.0,
                    Size::BaseToughness => card.now.own_size.1,
                    Size::Colors => card.rules.colors.count() as i32,
                    Size::Types => types.core.len() as i32,
                    Size::CreatureTypes => creature_types(card).len() as i32,
                    // Java works it out for the card, however it was cast
                    Size::Loyalty => {
                        let n = card.rules.loyalty.as_ref();
                        n.map_or(0, |n| self.amount(n, &self.ctx_of(Arc::new(card.clone())), &[]))
                    }
                };
                cmp.test(size, self.amount(n, ctx, &[]))
            }
            Look::PowerChanged => card.now.power != card.now.own_size.0,
            Look::TurnedUp => self.card(card.obj.id).marks.turned_up,
            Look::Warped => self.card(card.obj.id).warped,
            Look::Fits(f) => self.matches(f, card, ctx),
            Look::FoughtSince(how) => {
                let since = &self.card(card.obj.id).fought_since;
                how.iter().zip(since).any(|(asked, since)| *asked && since.contains(&ctx.you))
            }
            Look::HadToAttack => self.combat.as_ref().is_some_and(|c| c.obliged.contains(&card.obj)),
            Look::EnlistedInCombat => self.card(card.obj.id).enlisted,
            Look::Delved => self.card(ctx.source.obj.id).delved.contains(&card.obj.id),
            Look::LikeLastCast => {
                let last = self.cast_this_turn.last();
                last.is_some_and(|last| last.rules.colors.0 & card.rules.colors.0 != 0)
            }
            Look::HurtBySource => self.annals.ever_hurt.contains(&(ctx.source.obj, card.obj)),
            // Java: `CardProperty`, which asks every player that the source remembers
            Look::NamedByRemembered => self.memory(ctx).iter().all(|t| match t {
                Target::Player(p) => card.rules.is_called(&self.player(*p).named),
                _ => true,
            }),
            Look::NamedLikeCast => {
                let own = self.cast_this_turn.iter().filter(|s| s.controller == ctx.you);
                let mut names = own.map(|s| &s.rules.name);
                names.any(|name| *name == card.rules.name)
            }
            Look::CanPayManaCost => {
                let cost = card.rules.mana_cost.clone().unwrap_or_default();
                let mut shards: Vec<Option<ManaSymbol>> =
                    cost.symbols.iter().copied().filter(|s| *s != ManaSymbol::X).map(Some).collect();
                // Java sorts the symbols first, which changes nothing about whether they can be paid
                shards.extend((0..cost.generic.max(0)).map(|_| None));
                let mut spent: Vec<Option<&crate::state::Mana>> = ctx.spent.iter().map(Some).collect();
                pays_shards(&mut shards, 0, &mut spent)
            }
            // the name of the face that is cast, not of the whole card
            Look::NamedSpell => self.chosen(ctx).names.contains(&card.rules.name),
            // `sourceController` is whoever plays it
            Look::CouldCastTiming => {
                !self.split_second()
                    && (self.sorcery_time(card.controller)
                        || card.rules.is(CoreType::Instant)
                        || card.now.kws.has(crate::rules::Kw::Flash)
                        || self.with_flash(card.controller, &Arc::new(card.clone())))
            }
            Look::OtherSector => card.marks.sector != ctx.source.marks.sector,
            Look::ChosenSector => card.marks.sector == self.card(ctx.source.obj.id).marks.chosen_sector,
            Look::BeganUntapped => self.card(card.obj.id).marks.began_untapped,
            Look::NewCurse => self.card(ctx.source.obj.id).marks.enchants.is_some_and(|p| {
                let same = |id: &crate::state::CardId| {
                    self.card(*id).marks.enchants == Some(p) && self.card(*id).rules.name == card.rules.name
                };
                !self.battlefield.iter().any(same)
            }),
            Look::NewInHand => {
                let mut entered = self.moves.iter().filter(|m| m.to == Zone::Hand);
                card.entered_this_turn
                    && self.card(card.obj.id).owner == ctx.you
                    && entered.any(|m| m.after.obj.id == card.obj.id)
            }
            Look::PowerRaised => card.now.power > card.now.own_size.0,
            Look::BlockedBy(d) => {
                let blockers = attacks().filter(|a| a.attacker == card.obj).flat_map(|a| &a.blockers);
                let these = self.defined_cards(d, ctx, &[]);
                blockers.into_iter().any(|b| these.contains(b))
            }
            Look::DefenderOfRemembered => {
                let first = self.defined_cards(&Defined::Remembered, ctx, &[]).into_iter().next();
                let attacker = first.and_then(|o| self.known(o));
                attacker.and_then(|a| self.defender_of(&a)) == Some(card.controller)
            }
            Look::Never => false,
            Look::ColorOfCost => {
                let kind = ctx.spent.first().map(|m| m.kind).filter(|k| *k < 5);
                kind.is_some_and(|k| card.rules.colors.0 & (1 << k) != 0)
            }
            Look::Attacked => {
                let mut attacks = self.combat.iter().flat_map(|c| &c.attacks);
                attacks.any(|a| a.defender == Target::Card(card.obj) && self.on_battlefield(a.attacker))
            }
            Look::Devoured => !self.card(card.obj.id).marks.devoured.is_empty(),
            Look::Exploited => self.card(ctx.source.obj.id).marks.exploited.contains(&card.obj.id),
            Look::CanBeSacrificed => {
                card.zone == Zone::Battlefield && self.is_current(card.obj) && !self.cant_sacrifice(card.obj.id, None)
            }
            Look::MakesSameMana => self.mana_made_by(card.obj.id) & self.mana_made_by(ctx.source.obj.id) != 0,
            Look::LikeCommander => {
                let own = self.commanders_of(ctx.you);
                own.iter().any(|id| {
                    let seen = !matches!(self.card(*id).zone, Zone::Hand | Zone::Library | Zone::PhasedOut);
                    seen && shares(Shared::CreatureType, card, &self.snap(*id))
                })
            }
            Look::ChosenColorSource => card.rules.colors.0 & self.chosen_colors(ctx).0 != 0,
            Look::AllColors => card.rules.colors.count() == 5,
            Look::Enemies => {
                // neighbors on the wheel are friends
                let colors = card.rules.colors.0;
                card.rules.colors.count() == 2 && (0..5).all(|i| colors != 1 << i | 1 << ((i + 1) % 5))
            }
            Look::Hybrid => symbols().any(|s| s.kinds().count_ones() > 1 || s.mana_value() == 2),
            Look::Phyrexian => symbols().any(|s| s.is_phyrexian()),
            Look::Cost(cost) => mana.is_some_and(|m| m.symbols.is_empty() && m.generic.to_string() == *cost),
            Look::CostHas(colors) => symbols().any(|s| s.colors().intersects(*colors)),
            Look::Subtype(all) => all.iter().any(|t| types.has_subtype(t)),
            Look::Nameless => card.rules.is_nameless() || card.rules.face == crate::rules::Face::FaceDown,
            Look::NamedLikeYours => self.battlefield.iter().any(|id| {
                let other = self.card(*id);
                other.controller == ctx.you && *id != card.obj.id && shares(Shared::Name, card, &self.snap(*id))
            }),
            Look::Worthy => {
                let colors = card.rules.colors;
                types.is(CoreType::Creature)
                    && types.supertypes.contains(&forge_cards::Supertype::Legendary)
                    && !types.has_subtype("Villain")
                    && (colors.intersects(Colors::RED) || colors.intersects(Colors::WHITE))
            }
            Look::Prepared => card.prepared,
            Look::Extreme { greatest, among } => {
                let cards: Vec<Arc<Snap>> = match among {
                    Among::Permanents(f, whose) => {
                        let found = self.find_of(Zone::Battlefield, whose, f, ctx, &[]);
                        found.into_iter().map(|id| self.snap(id)).collect()
                    }
                    Among::Remembered => {
                        let all = self.defined(&Defined::Remembered, ctx, &[]).into_iter();
                        let now = |t| if let Target::Card(o) = t { Some(self.snap(o.id)) } else { None };
                        all.filter_map(now).collect()
                    }
                };
                let own = mana_value(card);
                // the lowest one on the battlefield need not be one of those that it is compared with
                let one_of_them = cards.iter().any(|c| c.obj.id == card.obj.id);
                let needed = *greatest || *among == Among::Remembered;
                (one_of_them || !needed)
                    && cards.iter().all(|c| if *greatest { mana_value(c) <= own } else { mana_value(c) >= own })
            }
            Look::GreatestPowerInYard => {
                let yard = self.player(ctx.you).graveyard.iter().map(|id| self.snap(*id));
                yard.filter(|c| c.types().is(CoreType::Creature)).all(|c| c.now.power <= card.now.power)
            }
            Look::MostCommonType => {
                let cards: Vec<_> = self.player(ctx.you).library.iter().map(|id| self.snap(*id)).collect();
                let mut counts: Vec<(&str, usize)> = Vec::new();
                for t in cards.iter().flat_map(|c| creature_types(c)) {
                    match counts.iter_mut().find(|(name, _)| *name == t) {
                        Some((_, n)) => *n += 1,
                        None => counts.push((t, 1)),
                    }
                }
                let most = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
                // every one of them, if several are equally common
                counts.iter().filter(|(_, n)| *n == most).all(|(t, _)| types.has_subtype(t))
            }
            Look::Shares { what, with, all, other } => {
                let mut cards = match with {
                    None => vec![Arc::clone(source)],
                    Some(d) => self.as_they_were(d, ctx, &[]),
                };
                if *other {
                    cards.retain(|c| c.obj.id != card.obj.id);
                }
                // a card without colors shares none
                let alike = |c: &Arc<Snap>| alike(*what, card, c);
                if *all { cards.iter().all(alike) } else { cards.iter().any(alike) }
            }
            Look::Above { directly } => {
                let (Some(own), below) = (in_yard(card.obj), in_yard(source.obj)) else { return false };
                // Java counts a card that is not there as the one before the first
                let (own, below) = (own as i32, below.map_or(-1, |i| i as i32));
                if *directly { own - below == 1 } else { below < own }
            }
            Look::TopOfYard(n) => {
                let yard = &self.player(card.owner).graveyard;
                in_yard(card.obj).is_some_and(|i| i + n >= yard.len())
            }
            Look::BottomOfYard => in_yard(card.obj) == Some(0),
            Look::Library { bottom, card: which } => {
                let library = self.player(card.owner).library.iter();
                let mut such =
                    library.filter(|id| which.as_ref().is_none_or(|f| self.matches(f, &self.snap(**id), ctx)));
                let found = if *bottom { such.next_back() } else { such.next() };
                found == Some(&card.obj.id)
            }
            Look::WasBlocked(by) => {
                self.blocks_this_turn.iter().any(|[b, a]| a.obj == card.obj && self.is_met(by, b, card, ctx))
            }
            Look::HasBlocked(what) => {
                self.blocks_this_turn.iter().any(|[b, a]| b.obj == card.obj && self.is_met(what, a, card, ctx))
            }
            Look::BlockingAlone => {
                // as things were before whatever just left did
                let blockers = attacks().flat_map(|a| &a.blockers).copied();
                let gone = self.departed.iter().filter(|s| s.blocking).map(|s| s.obj);
                let others = blockers.chain(gone.filter(|_| !self.is_current(card.obj)));
                card.blocking && others.into_iter().all(|o| o == card.obj)
            }
            Look::SharesBlock => attacks().any(|a| a.blockers.contains(&card.obj) && a.blockers.contains(&source.obj)),
            Look::AttacksWithSource => attacked(card.obj).is_some_and(|d| attacked(source.obj) == Some(d)),
            Look::AttacksOneOf(d) => attacked(card.obj).is_some_and(|t| self.defined(d, ctx, &[]).contains(&t)),
            Look::AttacksYouOrWalker => attacked(card.obj).is_some_and(|t| match t {
                Target::Player(p) => p == ctx.you,
                Target::Ability(_) => false,
                Target::Card(o) => {
                    self.known(o).is_some_and(|s| s.types().is(CoreType::Planeswalker) && s.controller == ctx.you)
                }
            }),
            Look::AttackedWith(cmp, n) => {
                let all = attacks().count() as i32;
                let here = attacks().any(|a| a.attacker == card.obj);
                cmp.test(if here { all } else { 0 }, self.amount(n, ctx, &[])) && here
            }
            Look::AttackedYou => {
                let you = Target::Player(ctx.you);
                self.attacked_this_turn.iter().any(|(by, to)| by.obj == card.obj && *to == you)
            }
            Look::InBandWithSource => {
                let band = |o: Obj| attacks().find(|a| a.attacker == o).map(|a| a.band);
                card.obj.id != source.obj.id && band(card.obj).is_some_and(|b| band(source.obj) == Some(b))
            }
            Look::HurtOpponent => self
                .annals
                .damage
                .iter()
                .any(|h| h.by.obj == card.obj && matches!(h.to, Target::Player(p) if p != card.controller)),
            Look::EverDealtDamage { combat } => {
                self.annals.dealers.iter().any(|(o, in_combat)| *o == card.obj && (*in_combat || !combat))
            }
            Look::TookNonCombatDamage => self.annals.damage.iter().any(|h| h.to == Target::Card(card.obj) && !h.combat),
            Look::Damaged => self.is_current(card.obj) && self.card(card.obj.id).damage > 0,
            Look::HurtSource => {
                self.annals.damage.iter().any(|h| h.to == Target::Card(source.obj) && h.by.obj == card.obj)
            }
            Look::Exerted => self.annals.exerted.contains(&card.obj),
            Look::Fought => self.annals.fought.contains(&card.obj),
            Look::Drawn => self.annals.drawn.iter().any(|o| {
                // a spell remembers how its card came to the hand
                o.id == card.obj.id && (*o == card.obj || card.zone == Zone::Stack && o.stay + 1 == card.obj.stay)
            }),
            Look::HasAbility(f) => {
                let own = self.ctx_of(Arc::new(card.clone()));
                card.rules.activated.iter().any(|a| {
                    self.sa_matches(f, &Bill { ctx: &own, payer: own.you, of: Of::Ability(a), steps: None }, ctx)
                })
            }
            Look::Activated => self.annals.used.iter().any(|u| u.source.obj == card.obj),
            Look::SecondSpell => self.cast_this_turn.get(1).is_some_and(|c| c.obj == card.obj),
            Look::EnteredSinceYourTurn => {
                let since = self.past_of(ctx.you).last_turn;
                self.is_current(card.obj) && self.card(card.obj.id).entered_turn > since
            }
            Look::Equipping => card.attached_to.is_some() && types.has_subtype("Equipment"),
            Look::NotItsOwners => card.owner != card.controller,
            Look::ControllerHas(f, how) => {
                let count = |p: PlayerId| {
                    let own = self.battlefield.iter().filter(|id| self.card(**id).controller == p);
                    own.filter(|id| self.matches(f, &self.look(**id), ctx)).count() as i32
                };
                let theirs = count(card.controller);
                match how {
                    Land::More => theirs > count(ctx.you),
                    Land::AsMany => theirs >= count(ctx.you),
                    Land::Some(cmp, n) => cmp.test(theirs, self.amount(n, ctx, &[])),
                }
            }
            Look::EnchantedPlayerOwns => {
                self.defined(&Defined::EnchantedPlayer, ctx, &[]).contains(&Target::Player(card.owner))
            }
            Look::Copy => card.token && card.zone == Zone::Stack,
            Look::CastFor(alt) => card.cast.is_some_and(|c| c.alt == Some(*alt)),
            Look::GotCounters { kind, by, cmp, n } => {
                let added = self.counters_this_turn.iter().filter(|(p, on, k, _)| {
                    on.obj == card.obj && kind.as_ref().is_none_or(|kind| kind == k) && self.player_matches(by, *p, ctx)
                });
                cmp.test(added.map(|(.., n)| n).sum(), self.amount(n, ctx, &[]))
            }
            Look::Wears(f) => {
                let worn = self.battlefield.iter().filter(|id| self.card(**id).attached_to == Some(card.obj.id));
                worn.into_iter().any(|id| self.matches(f, &self.look(*id), ctx))
            }
            Look::WornBy(d) => {
                let cards = self.defined_cards(d, ctx, &[]);
                cards.iter().any(|o| self.card(o.id).attached_to == Some(card.obj.id))
            }
            Look::FitsOn(d) => {
                let hosts = self.defined_cards(d, ctx, &[]);
                // without any, only what was remembered is no hindrance
                (!hosts.is_empty() || *d == Defined::Remembered)
                    && hosts.iter().all(|h| self.can_attach(card.obj.id, h.id, false))
            }
            Look::TakesSource => self.can_attach(source.obj.id, card.obj.id, false),
            Look::PhasedOut(also) => {
                let holds = |(negated, p): &(bool, Box<Prop>)| self.prop_holds(p, card, ctx) != *negated;
                card.zone == Zone::PhasedOut && also.as_ref().is_none_or(holds)
            }
        }
    }

    fn is_met(&self, what: &Met, other: &Snap, card: &Snap, ctx: &Ctx) -> bool {
        match what {
            Met::Anything => true,
            Met::One(d) => self.as_they_were(d, ctx, &[]).iter().any(|c| c.obj.id == other.obj.id),
            // asked as the controller of the card sees it
            Met::Such(f) => self.matches(f, other, &Ctx { you: card.controller, ..ctx.clone() }),
        }
    }
}

fn alike(what: Alike, a: &Snap, b: &Snap) -> bool {
    let (ours, theirs) = (a.types(), b.types());
    match what {
        Alike::As(what) => shares(what, a, b),
        Alike::LandType => {
            let creature = creature_types(a);
            ours.subtypes.iter().any(|t| !creature.contains(&t.as_str()) && theirs.has_subtype(t))
        }
        Alike::PermanentType => {
            let spell = |t: &CoreType| matches!(t, CoreType::Instant | CoreType::Sorcery | CoreType::Kindred);
            ours.core.iter().any(|t| !spell(t) && theirs.is(*t))
        }
        Alike::AllCardTypes => ours.core.iter().all(|t| theirs.is(*t)) && theirs.core.iter().all(|t| ours.is(*t)),
        Alike::Owner => a.owner == b.owner,
    }
}

/// Whether the symbols from `i` on can be paid with what is left of this mana, one each, and `None` is generic mana.
/// Java: `CheckCanPayManaCost.checkShard` in `CardProperty`, which tries every way.
fn pays_shards(shards: &mut Vec<Option<ManaSymbol>>, i: usize, mana: &mut [Option<&crate::state::Mana>]) -> bool {
    let Some(&shard) = shards.get(i) else { return true };
    for m in 0..mana.len() {
        let Some(one) = mana[m] else { continue };
        let fits = shard.is_some_and(|s| s.kinds() & (1 << one.kind) != 0 || s.is_snow() && one.snow);
        if fits {
            mana[m] = None;
            if pays_shards(shards, i + 1, mana) {
                return true;
            }
            mana[m] = Some(one);
        }
        // generic, and a symbol that two generic mana can pay as well, but not snow
        let two = shard.is_some_and(|s| s.mana_value() == 2);
        if shard.is_none_or(|s| two && !s.is_snow()) {
            if two {
                shards.push(None);
            }
            mana[m] = None;
            if pays_shards(shards, i + 1, mana) {
                return true;
            }
            mana[m] = Some(one);
            if two {
                shards.pop();
            }
        }
    }
    false
}
