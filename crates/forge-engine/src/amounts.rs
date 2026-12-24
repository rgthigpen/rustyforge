//! Amounts that measure a group of cards or ask something of each player.
//!
//! Java: `AbilityUtils.handlePaid`, `playerXCount` and `playerXProperty`.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::expr::Expr;
use forge_cards::mana::Colors;

use crate::annals::{Past, PlayerPastStat};
use crate::chars::{creature_types, mana_value};
use crate::lower::{Lower, Lowered, counter_kind, zone};
use crate::rules::{Amount, Cmp, Count, CounterKind, Defined, Face, Filter, Op, Prop, Zone};
use crate::state::{Ctx, Game, Paid, PlayerId, Root, Snap, Step, Target};
use crate::tallies::{Odd, Tally};

#[derive(Clone, Debug, PartialEq)]
pub enum Measured {
    Cards(Group, Measure),
    Players(Defined, Over, PlayerStat),
    /// Mana symbols of these colours in costs.
    Chroma(Group, Colors),
    /// How many of these creatures have the type that most of them have.
    MostOfAType(Filter),
    /// Cleric, Rogue, Warrior and Wizard, each a different creature you control.
    Party,
    StartingLife,
    /// How often something like this dealt damage to something like that this turn.
    DamageTimes(Filter, Filter),
    /// Abilities like this that players activated this turn.
    Activated(Box<crate::watched::SpellFilter>),
    /// How many of these spells and abilities are like this.
    Spells(Defined, Box<crate::watched::SpellFilter>),
    /// How many modes were chosen for the spell that this is about.
    ModesChosen,
    /// Turns you have begun.
    Turns,
    /// Counters put on such cards this turn by such players.
    CountersAdded {
        kind: Option<CounterKind>,
        by: Filter,
        on: Filter,
    },
    /// Whether you played first.
    First,
    /// Different creatures you attacked with this turn.
    Attackers,
    Past(Past),
    Tally(Tally),
    /// Whether all of the second are among the first, and there are any.
    Includes(Defined, Defined),
    /// Whether these cards all have the same colors, and there are any.
    SameColors(Defined),
    /// Whether the source has chosen this color.
    Chose(Colors),
    /// What static abilities add to devotion.
    MoreDevotion,
    /// Whether blocks were declared in this combat.
    BlocksDeclared,
    /// How often this ability was activated this turn.
    ActivationsOfThis,
    /// What hardly any card asks for.
    Rare(crate::rarities::Rare),
    /// Open doors of your Rooms, or how many names they have.
    Doors {
        distinct: bool,
    },
    /// Any number from one to the other, and another one each time that somebody looks.
    Random(Box<(Amount, Amount)>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Group {
    In(Vec<Zone>, Filter),
    Of(Defined),
    /// What the targets target themselves.
    TargetsOfTargets,
    /// Who has crewed the source this turn.
    Crew,
    Chosen,
    /// Cards that went there this turn, and from where.
    Entered {
        to: Zone,
        from: Option<Zone>,
        filter: Filter,
    },
    Cast(Filter),
    /// Creatures that you attacked with this turn, as often as they did.
    Attacked(Filter),
    /// What the source has devoured.
    Devoured(Filter),
    /// Permanents that were there when the source was cast, or those that are there if there were none.
    WhenCast(Filter),
    /// The same for cards in graveyards.
    BuriedWhenCast(Filter),
    /// Permanents that were there before what enters now does.
    BeforeEntering(Filter),
    /// What its controller had, or revealed for it, when the source was cast.
    PresentWhenCast(Filter),
    /// Cards that left a zone this turn.
    Left(Zone, Filter),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Amount,
    Colors,
    DifferentNames,
    Types {
        permanent: bool,
    },
    CreatureTypes,
    Sum(Stat),
    Least(Stat),
    Greatest(Stat),
    Different(Stat),
    Valid(Filter, Box<Measure>),
    Odd(Odd),
    /// Something that is asked of each card as if it were the source, and then put together.
    Asked(How, Box<Amount>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Sum,
    Least,
    Greatest,
    Different,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stat {
    BasePower,
    Power,
    Toughness,
    Both,
    ManaValue,
    /// With the X that was paid, wherever it is by now.
    ManaValueThen,
    Colors,
    Counters(CounterKind),
    AllCounters,
    /// The numbers that come with a keyword.
    Magnitude(String),
    /// Damage this turn beyond what it took to destroy it.
    Excess,
    /// Damage that it has dealt this turn.
    Dealt,
}

/// How the values of several players become one.
#[derive(Clone, Debug, PartialEq)]
pub enum Over {
    Sum,
    Highest,
    Lowest,
    /// How many players have at least, or at most, ... this many.
    Count(Cmp, Box<Amount>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerStat {
    /// Each player counts once.
    One,
    Valid(Vec<Zone>, Filter),
    CardsIn(Zone),
    Life,
    LifeLost,
    LifeGained,
    Counters(CounterKind),
    AllCounters,
    LandsPlayed,
    Speed,
    Drawn,
    Discarded,
    Sacrificed(Option<Filter>),
    Attackers,
    OpponentsAttacked,
    OpponentsAttackedInCombat,
    Is(Prop),
    Past(PlayerPastStat),
}

/// Java: `AbilityUtils.xCount`. Only looked for on cards whose script has it somewhere.
pub(crate) const LAST_STATE: &str = "LastStateBattlefieldWithFallback ";
pub(crate) const LAST_GRAVES: &str = "LastStateGraveyardWithFallback ";

impl Lower<'_> {
    /// `None` if this is not one of these amounts.
    pub(crate) fn measured(self, e: &Expr) -> Lowered<Option<Measured>> {
        let missing = || format!("count {}", e.head());
        if let Some(past) = self.past(e)? {
            return Ok(Some(Measured::Past(past)));
        }
        if let Some(rare) = self.rare(e)? {
            return Ok(Some(rare));
        }
        if let Some(tally) = self.tally(e)? {
            return Ok(Some(tally));
        }
        let body = e.body.trim();
        let cards =
            |group, measure: &str| Ok(Some(Measured::Cards(group, self.measure(measure).ok_or_else(missing)??)));
        let of = |d: &str| self.defined(d).map(Group::Of);
        match e.source.as_str() {
            "Count" => {
                let (what, measure) = body.split_once('$').unwrap_or((body, "Amount"));
                if let Some(rest) = what.strip_prefix("ThisTurnEntered_") {
                    let parts: Vec<_> = rest.splitn(4, '_').collect();
                    let (to, from, filter) = match parts[..] {
                        [to, "from", from, filter] => (to, Some(zone(from)?), filter.to_owned()),
                        [to, ..] => (to, None, rest[to.len() + 1..].to_owned()),
                        _ => return Err(missing()),
                    };
                    return cards(Group::Entered { to: zone(to)?, from, filter: self.filter(&filter)? }, measure);
                }
                if let Some(filter) = what.strip_prefix("ThisTurnActivated_Activated.") {
                    let filter = self.spell_filter(&format!("Activated.{filter}"))?;
                    return Ok(Some(Measured::Activated(Box::new(filter))));
                }
                if let Some(filter) = what.strip_prefix("CreaturesAttackedThisTurn ") {
                    return cards(Group::Attacked(self.filter(filter)?), measure);
                }
                if let Some((low, high)) = body.strip_prefix("Random.").and_then(|r| r.split_once('.')) {
                    return Ok(Some(Measured::Random(Box::new((self.amount(low)?, self.amount(high)?)))));
                }
                if let Some(filter) = what.strip_prefix("Devoured ") {
                    // Java: `AbilityUtils.xCount` takes the text apart at each dot first, so what comes after one is
                    // lost, and Voracious Dragon counts more than the Goblins of its text
                    let filter = filter.split('.').next().unwrap_or(filter);
                    return cards(Group::Devoured(self.filter(filter)?), measure);
                }
                if let Some(filter) = what.strip_prefix(LAST_STATE) {
                    return cards(Group::WhenCast(self.filter(filter)?), measure);
                }
                if let Some(filter) = what.strip_prefix(LAST_GRAVES) {
                    return cards(Group::BuriedWhenCast(self.filter(filter)?), measure);
                }
                if let Some(filter) = what.strip_prefix("LastStateBattlefield ") {
                    return cards(Group::BeforeEntering(self.filter(filter)?), measure);
                }
                if let Some(filter) = what.strip_prefix("LastStateGraveyard ") {
                    return cards(Group::In(vec![Zone::Graveyard], self.filter(filter)?), measure);
                }
                if body == "UnlockedDoors" || body == "DistinctUnlockedDoors" {
                    return Ok(Some(Measured::Doors { distinct: body != "UnlockedDoors" }));
                }
                if let Some(filter) = what.strip_prefix("ThisTurnCast_") {
                    return cards(Group::Cast(self.filter(filter)?), measure);
                }
                for (word, from) in
                    [("LeftBattlefieldThisTurn ", Zone::Battlefield), ("LeftGraveyardThisTurn ", Zone::Graveyard)]
                {
                    if let Some(filter) = what.strip_prefix(word) {
                        return cards(Group::Left(from, self.filter(filter)?), measure);
                    }
                }
                if let Some(filter) = what.strip_prefix("ValidSelf ") {
                    let itself = Defined::Where(Box::new(Defined::Source), self.filter(filter)?);
                    return cards(Group::Of(itself), measure);
                }
                if let Some(rest) = what.strip_prefix("NumDamageThisTurn ") {
                    let (from, to) = rest.split_once(' ').ok_or_else(missing)?;
                    return Ok(Some(Measured::DamageTimes(self.filter(from)?, self.filter(to)?)));
                }
                if let Some(rest) = what.strip_prefix("Valid") {
                    let (zones, filter) = rest.split_once(' ').ok_or_else(missing)?;
                    let zones = if zones.is_empty() { "Battlefield" } else { zones };
                    let zones = crate::lower::zones(zones)?;
                    return cards(Group::In(zones, self.filter(filter)?), measure);
                }
                if let Some(rest) = what.strip_prefix("CountersAddedThisTurn ") {
                    let parts: Vec<_> = rest.split(' ').collect();
                    let [kind, by, on] = parts[..] else { return Err(missing()) };
                    let kind = if kind == "Any" { None } else { Some(counter_kind(kind)?) };
                    return Ok(Some(Measured::CountersAdded { kind, by: self.filter(by)?, on: self.filter(on)? }));
                }
                let you = |stat| Ok(Some(Measured::Players(Defined::You, Over::Sum, stat)));
                if let Some(filter) = what.strip_prefix("MostProminentCreatureType ") {
                    return Ok(Some(Measured::MostOfAType(self.filter(filter)?)));
                }
                if let Some((word, color)) = what.split_once('.').filter(|(w, _)| w.starts_with("Chroma")) {
                    let color = Colors::from_name(color).ok_or_else(missing)?;
                    let cards = match word {
                        "Chroma" => Group::In(vec![Zone::Battlefield], self.filter("Card.YouCtrl")?),
                        "ChromaInGrave" => Group::In(vec![Zone::Graveyard], self.filter("Card.YouOwn")?),
                        "ChromaSource" => Group::Of(Defined::Source),
                        _ => return Err(missing()),
                    };
                    return Ok(Some(Measured::Chroma(cards, color)));
                }
                if let Some(kind) = what.strip_prefix("YourCounters") {
                    return self.player_stat(Defined::You, &format!("Counters.{kind}")).ok_or_else(missing)?.map(Some);
                }
                match what {
                    "Party" => Ok(Some(Measured::Party)),
                    "YourStartingLife" => Ok(Some(Measured::StartingLife)),
                    "YourTurns" => Ok(Some(Measured::Turns)),
                    "AttackersDeclared" => Ok(Some(Measured::Attackers)),
                    "LifeYouGainedThisTurn" | "LifeYourTeamGainedThisTurn" => you(PlayerStat::LifeGained),
                    "LifeYouLostThisTurn" => you(PlayerStat::LifeLost),
                    "LifeOppsLostThisTurn" => {
                        Ok(Some(Measured::Players(Defined::RegisteredOpponents, Over::Sum, PlayerStat::LifeLost)))
                    }
                    _ => Ok(None),
                }
            }
            "Targeted" => cards(Group::Of(Defined::TargetedCards), body),
            "ParentTargeted" => cards(of("ParentTarget")?, body),
            "Remembered" => cards(Group::Of(Defined::Remembered), body),
            "RememberedLKI" => cards(Group::Of(Defined::RememberedLki), body),
            "ImprintedLKI" => cards(Group::Of(Defined::ImprintedLki), body),
            "ChosenCard" => cards(Group::Chosen, body),
            "Convoked" => cards(Group::Of(Defined::Convoked), body),
            "Enchanted" | "Equipped" => cards(of("Enchanted")?, body),
            name if name.starts_with("PlayerCount") => {
                let who = match &name[11..] {
                    "" | "Players" => Defined::Players,
                    "Opponents" | "Other" => Defined::Opponents,
                    "RegisteredOpponents" => Defined::RegisteredOpponents,
                    "PropertyYou" => Defined::You,
                    "Remembered" => Defined::Remembered,
                    "RememberedPlayer" => Defined::Remembered,
                    "RememberedController" | "RememberedOwner" => self.defined(&name[11..])?,
                    // whoever has lost is not in the game anymore
                    "HasLost" => Defined::All(Vec::new()),
                    "DefinedRegistered" => Defined::Players,
                    who if who.starts_with("Property") => {
                        let like = format!("Player.{}", &who["Property".len()..]);
                        Defined::Where(Box::new(Defined::Players), self.filter(&like)?)
                    }
                    who => match who.strip_prefix("Defined") {
                        Some(d) => self.defined(d)?,
                        None => return Err(missing()),
                    },
                };
                self.player_stat(who, body).ok_or_else(missing)?.map(Some)
            }
            // the objects themselves, not what has become of them
            name if name.starts_with("TriggerObjects") => {
                let objects = format!("Triggered{}", &name[14..]);
                cards(of(&format!("{objects}LKICopy")).or_else(|_| of(&objects))?, body)
            }
            // Java: `SpellAbility.getSATargetingPlayer`, the nearest part that targets a player
            "TargetedPlayer" => self.player_stat(Defined::TargetedPlayers, body).ok_or_else(missing)?.map(Some),
            "TargetedController" => {
                self.player_stat(self.defined("TargetedController")?, body).ok_or_else(missing)?.map(Some)
            }
            name if name.starts_with("Triggered") && self.in_trigger() => {
                let player = ["Player", "Target", "DefendingPlayer", "Activator"].contains(&&name[9..]);
                if let Some(who) = name.strip_prefix("TriggeredPlayers") {
                    let who = self.defined(&format!("Triggered{who}"))?;
                    return self.player_stat(who, body).ok_or_else(missing)?.map(Some);
                }
                if player || name == "TriggeredCardController" {
                    return self.player_stat(self.defined(name)?, body).ok_or_else(missing)?.map(Some);
                }
                if name == "TriggeredSpellAbility" && body == "NumTimesChoseMode" {
                    return Ok(Some(Measured::ModesChosen));
                }
                if name == "TriggeredSpellAbility" {
                    // what is known of the spell is how it was on the stack, so X counts anyway
                    let body = body.strip_suffix("LKI").unwrap_or(body);
                    return cards(Group::Of(Defined::Event(crate::watched::Key::SpellAbility)), body);
                }
                cards(of(&format!("{name}LKICopy"))?, body)
            }
            _ => Ok(None),
        }
    }

    /// A measure of these cards.
    pub(crate) fn measure_of(self, cards: Defined, text: &str) -> Option<Lowered<Amount>> {
        let amount = |m| Amount::Count(Box::new(Count::Measured(Measured::Cards(Group::Of(cards), m))));
        Some(self.measure(text.trim())?.map(amount))
    }

    /// `None` if there is no such measure.
    pub(crate) fn measure(self, text: &str) -> Option<Lowered<Measure>> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("Valid ") {
            let (filter, measure) = rest.split_once('$').unwrap_or((rest, "Amount"));
            let measure = match self.measure(measure)? {
                Ok(m) => m,
                Err(e) => return Some(Err(e)),
            };
            return Some(self.filter(filter).map(|f| Measure::Valid(f, Box::new(measure))));
        }
        let plain = match text {
            "Amount" => Some(Measure::Amount),
            "Colors" => Some(Measure::Colors),
            "DifferentCardNames" => Some(Measure::DifferentNames),
            "CardTypes" => Some(Measure::Types { permanent: false }),
            "CardTypesPermanent" => Some(Measure::Types { permanent: true }),
            "CreatureType" => Some(Measure::CreatureTypes),
            _ => Self::odd_measure(text).map(Measure::Odd),
        };
        if let Some(m) = plain {
            return Some(Ok(m));
        }
        let (make, how, stat): (fn(Stat) -> Measure, _, _) = if let Some(s) = text.strip_prefix("Least") {
            (Measure::Least, How::Least, s)
        } else if let Some(s) = text.strip_prefix("Greatest") {
            (Measure::Greatest, How::Greatest, s)
        } else if let Some(s) = text.strip_prefix("Different") {
            (Measure::Different, How::Different, s)
        } else {
            (Measure::Sum, How::Sum, text)
        };
        let stat = match stat {
            "CardPower" => Stat::Power,
            "CardToughness" => Stat::Toughness,
            "CardSumPT" => Stat::Both,
            "CardManaCost" => Stat::ManaValue,
            "CardManaCostLKI" => Stat::ManaValueThen,
            "CardNumColors" => Stat::Colors,
            "CardCounters.ALL" => Stat::AllCounters,
            "ExcessDamageReceivedThisTurn" => Stat::Excess,
            "TotalDamageDoneByThisTurn" => Stat::Dealt,
            _ if stat.starts_with("TotalValue ") => Stat::Magnitude(stat["TotalValue ".len()..].to_owned()),
            "CardBasePower" => Stat::BasePower,
            _ => match stat.strip_prefix("CardCounters.").map(counter_kind) {
                Some(Ok(kind)) => Stat::Counters(kind),
                Some(Err(e)) => return Some(Err(e)),
                None => {
                    let asked = self.asked_of_card(stat).ok()?;
                    return Some(Ok(Measure::Asked(how, Box::new(asked))));
                }
            },
        };
        Some(Ok(make(stat)))
    }

    pub(crate) fn player_stat(self, who: Defined, text: &str) -> Option<Lowered<Measured>> {
        let text = text.trim();
        if let Some(name) = text.strip_prefix("HasProperty") {
            let prop = self.player_prop(name);
            return Some(prop.map(|p| Measured::Players(who, Over::Sum, PlayerStat::Is(p))));
        }
        let (over, text) = if let Some(s) = text.strip_prefix("Highest") {
            (Over::Highest, s)
        } else if let Some(s) = text.strip_prefix("Lowest") {
            (Over::Lowest, s)
        } else if let Some(s) = text.strip_prefix("Condition") {
            let (compare, rest) = s.split_once(' ')?;
            match self.compare(if compare.is_empty() { "GE1" } else { compare }) {
                Ok((cmp, n)) => (Over::Count(cmp, Box::new(n)), rest),
                Err(e) => return Some(Err(e)),
            }
        } else {
            (Over::Sum, text)
        };
        match self.player_past(text, over != Over::Sum) {
            Ok(None) => {}
            found => {
                let stat = found.transpose()?.map(PlayerStat::Past);
                return Some(stat.map(|s| Measured::Players(who, over, s)));
            }
        }
        let stat = if let Some(rest) = text.strip_prefix("Valid") {
            let (zones, filter) = rest.split_once(' ')?;
            let zones = if zones.is_empty() { "Battlefield" } else { zones };
            zones
                .split(',')
                .map(zone)
                .collect::<Lowered<_>>()
                .and_then(|z| Ok(PlayerStat::Valid(z, self.filter(filter)?)))
        } else if let Some(filter) = text.strip_prefix("SacrificedThisTurn") {
            let filter = Some(filter.trim()).filter(|f| !f.is_empty());
            filter.map(|f| self.filter(f)).transpose().map(PlayerStat::Sacrificed)
        } else if let Some(kind) = text.strip_prefix("Counters.") {
            match kind.to_uppercase().as_str() {
                "ALL" => return Some(Ok(Measured::Players(who, over, PlayerStat::AllCounters))),
                "POISON" => Ok(CounterKind::Named("POISON".into())),
                "ENERGY" => Ok(CounterKind::Named("ENERGY".into())),
                "EXPERIENCE" => Ok(CounterKind::Named("EXPERIENCE".into())),
                "RAD" => Ok(CounterKind::Named("RAD".into())),
                kind => Err(format!("counter {kind}")),
            }
            .map(PlayerStat::Counters)
        } else {
            Ok(match text {
                "Amount" => PlayerStat::One,
                "LifeTotal" => PlayerStat::Life,
                "CardsInHand" => PlayerStat::CardsIn(Zone::Hand),
                "CardsInLibrary" => PlayerStat::CardsIn(Zone::Library),
                "CardsInGraveyard" => PlayerStat::CardsIn(Zone::Graveyard),
                "LifeLostThisTurn" => PlayerStat::LifeLost,
                "LifeGainedThisTurn" => PlayerStat::LifeGained,
                "LandsPlayed" => PlayerStat::LandsPlayed,
                "Speed" => PlayerStat::Speed,
                "CardsDrawn" => PlayerStat::Drawn,
                "CardsDiscardedThisTurn" => PlayerStat::Discarded,
                "AttackersDeclared" => PlayerStat::Attackers,
                "OpponentsAttackedThisTurn" => PlayerStat::OpponentsAttacked,
                "OpponentsAttackedThisCombat" => PlayerStat::OpponentsAttackedInCombat,
                _ => return None,
            })
        };
        Some(stat.map(|s| Measured::Players(who, over, s)))
    }
}

impl Game {
    pub(crate) fn measured_value(&self, m: &Measured, ctx: &Ctx, steps: &[Step]) -> i32 {
        match m {
            Measured::Party => self.party(ctx.you),
            Measured::Rare(rare) => self.rare_value(rare, ctx, steps),
            Measured::Past(past) => self.past_value(past, ctx, steps),
            Measured::Tally(tally) => self.tally(tally, ctx, steps),
            Measured::MoreDevotion => self.odd_sum(crate::quirks::Quirk::MoreDevotion, ctx.you).0,
            Measured::BlocksDeclared => i32::from(self.combat.as_ref().is_some_and(|c| c.blocks_declared)),
            Measured::Includes(all, some) => {
                let all = self.defined_players(all, ctx, steps);
                let some = self.defined_players(some, ctx, steps);
                i32::from(!some.is_empty() && some.iter().all(|p| all.contains(p)))
            }
            Measured::SameColors(d) => {
                let cards = self.as_they_were(d, ctx, steps);
                let first = cards.first().map(|c| c.rules.colors);
                i32::from(first.is_some() && cards.iter().all(|c| Some(c.rules.colors) == first))
            }
            Measured::Chose(color) => i32::from(self.chosen_colors(ctx).0 & color.0 != 0),
            Measured::MostOfAType(f) => {
                let cards: Vec<_> = self.find(Zone::Battlefield, f, ctx).into_iter().map(|id| self.snap(id)).collect();
                let types: Vec<_> = cards.iter().map(|c| creature_types(c)).collect();
                let most = types.iter().flatten().map(|t| types.iter().filter(|l| l.contains(t)).count()).max();
                most.unwrap_or(0) as i32
            }
            Measured::Chroma(group, color) => {
                let cards = self.group_of(group, ctx, steps);
                let symbols = cards.iter().filter_map(|c| c.rules.mana_cost.as_ref()).flat_map(|m| &m.symbols);
                symbols.filter(|s| s.kinds() & color.0 != 0).count() as i32
            }
            Measured::Doors { distinct } => {
                let rooms = self.battlefield.iter().map(|id| self.card(*id));
                let own = rooms.filter(|c| c.controller == ctx.you && c.rules.types.has_subtype("Room"));
                let mut names = Vec::new();
                for c in own {
                    let open = |door| c.rules.face == door || c.rules.face == Face::Original;
                    let doors = [Face::LeftSplit, Face::RightSplit].into_iter().filter(|d| open(*d));
                    names.extend(doors.filter_map(|d| c.whole.face(d)).map(|r| r.name.clone()));
                }
                if *distinct {
                    names.sort_unstable();
                    names.dedup();
                }
                names.len() as i32
            }
            Measured::ActivationsOfThis => {
                let Some(Root::Activated(this)) = &ctx.root else { return 0 };
                let same = |s: &&Arc<crate::watched::Spell>| {
                    s.source.obj == ctx.source.obj
                        && matches!(&s.item.ctx.root, Some(Root::Activated(a)) if Arc::ptr_eq(a, this))
                };
                self.activated_this_turn.iter().filter(same).count() as i32
            }
            Measured::Activated(f) => {
                self.activated_this_turn.iter().filter(|s| self.spell_matches(f, s, ctx)).count() as i32
            }
            Measured::ModesChosen => {
                let spells = ctx.cause.iter().flat_map(|c| c.under(crate::watched::Key::SpellAbility));
                let modes = |t: &crate::watched::Thing| {
                    let crate::watched::Thing::Spell(s) = t else { return 0 };
                    let steps = &s.item.steps;
                    let Some(Op::Charm { modes, .. }) = steps.first().map(|s| &s.effect.op) else { return 0 };
                    steps.iter().filter(|s| modes.iter().any(|(e, _)| Arc::ptr_eq(e, &s.effect))).count() as i32
                };
                spells.map(modes).sum()
            }
            Measured::Spells(d, f) => self.count_spells(d, f, ctx, steps) as i32,
            Measured::DamageTimes(from, to) => {
                let by = |o: &crate::state::Obj| self.known(*o).is_some_and(|s| self.matches(from, &s, ctx));
                // Java: `Game.getDamageDoneThisTurn` has one number for each source, however often that dealt damage
                let hits = self.damage_this_turn.iter();
                let hits = hits.filter(|(s, t, _)| by(s) && self.target_matches(to, *t, ctx));
                hits.map(|(s, ..)| s).collect::<std::collections::HashSet<_>>().len() as i32
            }
            Measured::StartingLife => self.player(ctx.you).starting_life,
            Measured::CountersAdded { kind, by, on } => {
                let added = self.counters_this_turn.iter().filter(|(p, card, k, _)| {
                    kind.as_ref().is_none_or(|kind| kind == k)
                        && self.player_matches(by, *p, ctx)
                        && self.matches(on, card, ctx)
                });
                added.map(|(.., n)| n).sum()
            }
            Measured::Turns => self.player(ctx.you).turns,
            Measured::Random(range) => {
                // Java: `AbilityUtils.xCount`, which asks for another number every time
                let (low, high) = (self.amount(&range.0, ctx, steps), self.amount(&range.1, ctx, steps));
                low + self.roll("Count", usize::try_from(1 + high - low).unwrap_or(1).max(1)) as i32
            }
            Measured::First => i32::from(self.first == Some(ctx.you)),
            Measured::Attackers => {
                let mut seen = Vec::new();
                for s in self.attacked_this_turn.iter().filter(|(s, _)| s.controller == ctx.you) {
                    if !seen.contains(&s.0.obj) {
                        seen.push(s.0.obj);
                    }
                }
                seen.len() as i32
            }
            Measured::Cards(group, measure) => self.measure_cards(&self.group_of(group, ctx, steps), measure, ctx),
            Measured::Players(who, over, stat) => {
                // the player who has lost is the one that it is about
                let players = match stat {
                    PlayerStat::Past(PlayerPastStat::LifeAtTurnStart) => {
                        let all = self.defined(who, ctx, steps).into_iter();
                        all.filter_map(|t| if let Target::Player(p) = t { Some(p) } else { None }).collect()
                    }
                    _ => self.defined_players(who, ctx, steps),
                };
                // a player who has just lost is counted until the planeswalk that follows is over (Veiled Crocodile
                // with that player's empty hand, rec-p6200, game 13)
                let mut players: Vec<_> = players;
                players.extend(self.leaving.filter(|_| matches!(who, Defined::Players)));
                let each = players.into_iter().map(|p| self.player_value(p, stat, ctx));
                match over {
                    Over::Sum => each.sum(),
                    Over::Highest => each.max().unwrap_or(0).max(0),
                    Over::Lowest => each.min().unwrap_or(0),
                    Over::Count(cmp, n) => {
                        let first = self.defined_players(who, ctx, steps).first().map_or(0, |p| i32::from(p.0));
                        let mut asked = ctx.clone();
                        // Java works the number out for the first player and keeps it for the others
                        asked.set(crate::players::ASKED, first);
                        let n = self.amount(n, &asked, steps);
                        each.filter(|v| cmp.test(*v, n)).count() as i32
                    }
                }
            }
        }
    }

    /// Java's way of finding the largest party, which is not always the largest.
    fn party(&self, p: PlayerId) -> i32 {
        // in the order Java's hash map has them, though the last two share a place there
        const ROLES: [&str; 4] = ["Warrior", "Cleric", "Rogue", "Wizard"];
        let mut chosen = [false; 4];
        let mut wild = 0;
        let mut several: [Vec<usize>; 4] = Default::default();
        let mut wizard_first = None;
        let own = self.battlefield.iter().map(|id| self.card(*id)).filter(|c| c.controller == p);
        for (n, c) in own.filter(|c| c.rules.is(CoreType::Creature)).enumerate() {
            let roles: Vec<_> = (0..4).filter(|i| c.rules.types.has_subtype(ROLES[*i])).collect();
            match roles[..] {
                [] => continue,
                [one] => chosen[one] = true,
                [_, _, _, _] => wild += 1,
                _ => {
                    if wizard_first.is_none() && (roles.contains(&2) || roles.contains(&3)) {
                        let named = c.rules.types.subtypes.iter().find(|t| [ROLES[2], ROLES[3]].contains(&t.as_str()));
                        wizard_first = named.map(|t| t == ROLES[3]);
                    }
                    roles.into_iter().for_each(|i| several[i].push(n));
                }
            }
            if chosen.iter().filter(|c| **c).count() + wild >= 4 {
                return 4;
            }
        }
        let mut left: Vec<_> = (0..4).filter(|i| !chosen[*i] && !several[*i].is_empty()).collect();
        if wizard_first == Some(true)
            && let [.., 2, 3] = left[..]
        {
            let n = left.len();
            left.swap(n - 2, n - 1);
        }
        left.sort_by_key(|i| several[*i].len());
        let mut used = Vec::new();
        for i in left {
            if let Some(n) = several[i].iter().find(|n| !used.contains(*n)) {
                chosen[i] = true;
                used.push(*n);
            }
        }
        (chosen.iter().filter(|c| **c).count() + wild).min(4) as i32
    }

    fn group_of(&self, group: &Group, ctx: &Ctx, steps: &[Step]) -> Vec<Arc<Snap>> {
        match group {
            Group::In(zones, f) => {
                let all = zones.iter().flat_map(|z| self.find(*z, f, ctx));
                all.map(|id| self.snap(id)).collect()
            }
            Group::Of(d) => self.as_they_were(d, ctx, steps),
            Group::TargetsOfTargets => self.targets_of_targets(ctx, steps),
            Group::Crew => {
                let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                source.marks.crewed.by.iter().filter_map(|o| self.known(*o)).collect()
            }
            Group::Chosen => self.chosen(ctx).cards.iter().map(|o| self.snap(o.id)).collect(),
            Group::Entered { to, from, filter } => {
                let moves = self.moves.iter().filter(|m| m.to == *to && from.is_none_or(|from| from == m.from));
                // what is on the battlefield as it entered, everything else as it was before
                let cards = moves.map(|m| if m.to == Zone::Battlefield { &m.after } else { &m.before });
                cards.filter(|s| self.matches(filter, s, ctx)).cloned().collect()
            }
            Group::Attacked(f) => {
                let own = self.attacked_this_turn.iter().filter(|(s, _)| s.controller == ctx.you);
                own.map(|(s, _)| s).filter(|s| self.matches(f, s, ctx)).cloned().collect()
            }
            Group::Devoured(f) => {
                let gone = self.card(ctx.source.obj.id).marks.devoured.iter();
                gone.filter_map(|o| self.known(*o)).filter(|s| self.matches(f, s, ctx)).collect()
            }
            Group::WhenCast(f) => {
                let source = ctx.source.obj;
                if self.known(source).is_none_or(|s| s.cast.is_none()) {
                    return Vec::new();
                }
                let then = &self.card(source.id).battlefield_when_cast;
                if then.is_empty() {
                    return self.find(Zone::Battlefield, f, ctx).into_iter().map(|id| self.snap(id)).collect();
                }
                then.iter().filter(|s| self.matches(f, s, ctx)).cloned().collect()
            }
            Group::BuriedWhenCast(f) => {
                let source = ctx.source.obj;
                if self.known(source).is_none_or(|s| s.cast.is_none()) {
                    return Vec::new();
                }
                let then = &self.card(source.id).graveyards_when_cast;
                if then.is_empty() {
                    return self.find(Zone::Graveyard, f, ctx).into_iter().map(|id| self.snap(id)).collect();
                }
                then.iter().filter(|s| self.matches(f, s, ctx)).cloned().collect()
            }
            Group::BeforeEntering(f) => {
                let there = match &self.open_batch {
                    Some(batch) if !batch.field.is_empty() => batch.field.to_vec(),
                    Some(batch) => batch.there.iter().filter_map(|o| self.known(*o)).collect(),
                    None => self.battlefield.iter().map(|id| self.snap(*id)).collect(),
                };
                there.into_iter().filter(|s| self.matches(f, s, ctx)).collect()
            }
            Group::PresentWhenCast(f) => {
                let card = self.card(ctx.source.obj.id);
                if self.known(ctx.source.obj).is_none_or(|s| s.cast.is_none()) {
                    return Vec::new();
                }
                let own = card.battlefield_when_cast.iter().filter(|s| s.controller == ctx.you);
                let shown = card.paid_when_cast.iter().filter(|(how, _)| *how == Paid::Revealed).map(|(_, c)| c);
                own.chain(shown).filter(|s| self.matches(f, s, ctx)).cloned().collect()
            }
            Group::Left(zone, f) => {
                let left = self.moves.iter().filter(|m| m.from == *zone).map(|m| &m.before);
                left.filter(|s| self.matches(f, s, ctx)).cloned().collect()
            }
            Group::Cast(f) => self.cast_this_turn.iter().filter(|s| self.matches(f, s, ctx)).cloned().collect(),
        }
    }

    fn measure_cards(&self, cards: &[Arc<Snap>], measure: &Measure, ctx: &Ctx) -> i32 {
        if cards.is_empty() {
            return 0;
        }
        let stats = |stat: &Stat| cards.iter().map(|c| stat_of(self, c, stat)).collect::<Vec<_>>();
        let distinct = |mut list: Vec<i32>| {
            list.sort_unstable();
            list.dedup();
            list.len() as i32
        };
        match measure {
            Measure::Amount => cards.len() as i32,
            Measure::Colors => cards.iter().fold(0, |all, c| all | c.rules.colors.0).count_ones() as i32,
            Measure::DifferentNames => {
                let mut names: Vec<_> = cards.iter().map(|c| &c.rules.name).collect();
                names.sort_unstable();
                names.dedup();
                names.len() as i32
            }
            Measure::Types { permanent } => {
                use CoreType as T;
                let lasts = |t: &&T| {
                    !permanent
                        || [T::Artifact, T::Battle, T::Creature, T::Enchantment, T::Land, T::Planeswalker].contains(t)
                };
                let present = |t: &&T| cards.iter().any(|c| c.types().is(**t));
                T::ALL.iter().filter(lasts).filter(present).count() as i32
            }
            Measure::CreatureTypes => {
                let mut names: Vec<_> = cards.iter().flat_map(|c| creature_types(c)).collect();
                names.sort_unstable();
                names.dedup();
                names.len() as i32
            }
            Measure::Sum(s) => stats(s).iter().sum(),
            Measure::Least(s) => stats(s).into_iter().min().unwrap_or(0),
            Measure::Greatest(s) => stats(s).into_iter().max().unwrap_or(0),
            Measure::Different(s) => distinct(stats(s)),
            Measure::Odd(odd) => self.odd_measured(odd, cards),
            Measure::Asked(how, n) => {
                let each = cards.iter().map(|c| {
                    let of = Ctx { source: Arc::clone(c), x: c.x_paid, extras: c.extras, ..ctx.clone() };
                    self.amount(n, &of, &[])
                });
                match how {
                    How::Sum => each.sum(),
                    How::Least => each.min().unwrap_or(0),
                    How::Greatest => each.max().unwrap_or(0),
                    How::Different => distinct(each.collect()),
                }
            }
            Measure::Valid(f, m) => {
                let fitting: Vec<_> = cards.iter().filter(|c| self.matches(f, c, ctx)).cloned().collect();
                self.measure_cards(&fitting, m, ctx)
            }
        }
    }

    fn player_value(&self, p: PlayerId, stat: &PlayerStat, ctx: &Ctx) -> i32 {
        let me = self.player(p);
        let as_them = || Ctx { you: p, ..ctx.clone() };
        let size = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        match stat {
            PlayerStat::One => 1,
            PlayerStat::Valid(zones, f) => size(zones.iter().map(|z| self.find(*z, f, &as_them()).len()).sum()),
            PlayerStat::CardsIn(z) => size(self.cards_in(*z).iter().filter(|id| self.card(**id).owner == p).count()),
            PlayerStat::Life => me.life,
            PlayerStat::LifeLost => me.life_lost,
            PlayerStat::LifeGained => me.life_gained_this_turn,
            PlayerStat::AllCounters => me.counters.iter().map(|(_, n)| n).sum(),
            PlayerStat::Counters(kind) => self.count_on(Target::Player(p), kind),
            PlayerStat::LandsPlayed => size(me.lands_played as usize),
            PlayerStat::Drawn => me.drawn,
            PlayerStat::Discarded => size(me.discarded_this_turn.len()),
            PlayerStat::Sacrificed(f) => {
                let ctx = as_them();
                let fits = |s: &&Arc<Snap>| f.as_ref().is_none_or(|f| self.matches(f, s, &ctx));
                size(me.sacrificed_this_turn.iter().filter(fits).count())
            }
            PlayerStat::Attackers => size(self.attacked_this_turn.iter().filter(|(s, _)| s.controller == p).count()),
            PlayerStat::OpponentsAttackedInCombat => {
                let attacked = self.combat.iter().filter(|_| self.active == p).flat_map(|c| &c.attacked);
                size(attacked.collect::<std::collections::BTreeSet<_>>().len())
            }
            PlayerStat::OpponentsAttacked => {
                let own = self.attacked_this_turn.iter().filter(|(s, _)| s.controller == p);
                let mut players: Vec<_> =
                    own.filter_map(|(_, t)| if let Target::Player(q) = t { Some(*q) } else { None }).collect();
                players.sort_unstable();
                players.dedup();
                size(players.len())
            }
            PlayerStat::Speed => self.player(p).standing.speed,
            PlayerStat::Past(stat) => self.player_past_value(p, stat, ctx),
            PlayerStat::Is(prop) => {
                let alternative = crate::rules::Alternative {
                    props: vec![(false, prop.clone())],
                    ..crate::lower::alternative(crate::rules::Base::Player)
                };
                i32::from(self.player_matches(&Filter(vec![alternative]), p, ctx))
            }
        }
    }
}

fn stat_of(g: &Game, c: &Arc<Snap>, stat: &Stat) -> i32 {
    match stat {
        Stat::Magnitude(keyword) => g.magnitude(c, keyword),
        Stat::Dealt => g.damage_this_turn.iter().filter(|(by, ..)| *by == c.obj).map(|(.., n)| n).sum(),
        Stat::Excess => g.excess_this_turn.iter().filter(|(o, _)| *o == c.obj).map(|(_, n)| n).sum(),
        Stat::BasePower => c.now.own_size.0,
        Stat::Power => c.now.power,
        Stat::Toughness => c.now.toughness,
        Stat::Both => c.now.power + c.now.toughness,
        Stat::ManaValue => mana_value(c),
        // Java: `AbilityUtils.xCount`, `CardManaCost` with `LKI`
        Stat::ManaValueThen => {
            let symbols = c.rules.mana_cost.iter().flat_map(|m| &m.symbols);
            let xs = symbols.filter(|s| **s == forge_cards::mana::ManaSymbol::X).count();
            let paid = if c.zone == Zone::Stack { 0 } else { c.x_paid };
            mana_value(c) + paid * i32::try_from(xs).unwrap_or(0)
        }
        Stat::Colors => c.rules.colors.count() as i32,
        Stat::Counters(k) => c.counters(k),
        Stat::AllCounters => c.counters.iter().map(|(_, n)| n).sum(),
    }
}
