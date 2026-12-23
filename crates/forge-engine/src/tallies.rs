//! Counts that few cards use. Java: `AbilityUtils.xCount` and `handlePaid`.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::expr::Expr;
use forge_cards::mana::Colors;

use crate::amounts::{Group, Measure, Measured, Over, PlayerStat, Stat};
use crate::annals::PlayerPastStat;
use crate::lower::{Lower, Lowered};
use crate::rules::{Amount, Count, Defined, Filter, Zone};
use crate::state::{CardId, Ctx, Game, Snap, Step, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum Tally {
    /// How many of these find something on the battlefield.
    Kinds(Vec<Filter>),
    /// Whether the number is prime.
    Prime(Amount),
    /// Different mana costs among matching cards in these zones.
    Costs(Vec<Zone>, Filter),
    /// Kinds of counters on matching permanents.
    CounterKinds(Filter),
    /// Card types that the source has in common with any of these.
    TypesShared(Defined),
    /// Those of the things that were attached to what triggered it that are like this. Java: `Count$AttachedTo`.
    WasAttached(Filter),
    /// The chosen colors that each of these has, put together.
    ChosenColors(Defined),
    /// Players with the highest life total.
    TiedForLife,
    /// Everything the spell or ability targets, or only different things.
    Targets {
        distinct: bool,
    },
    CrewSize,
    AttacksEver,
    AttacksThisTurn,
    /// The generic mana in the mana cost of what triggered it.
    GenericOfTrigger,
    /// How often something like this dealt combat damage to something like that this turn.
    CombatHits(Filter, Filter),
    /// The creatures of whoever controls what the source is attached to.
    CreaturesOfHost,
    Regenerated,
    /// How often the planar die was rolled this turn as a special action.
    PlanarRolls,
}

/// What is measured of several cards that few cards measure.
#[derive(Clone, Debug, PartialEq)]
pub enum Odd {
    /// Card types, supertypes and subtypes.
    AllTypes,
    ColorPairs,
    WalkerTypes,
    LandTypes,
    /// The most of them that share a card type with one of them.
    SharingType,
}

impl Lower<'_> {
    /// `None` if this is not one of these.
    pub(crate) fn tally(self, e: &Expr) -> Lowered<Option<Measured>> {
        let body = e.body.trim();
        let missing = || format!("count {}", e.head());
        let of = |d: &str| self.defined(d).map(Group::Of);
        let group = match e.source.as_str() {
            "Count" => {
                return Ok(match self.count_tally(body, missing)? {
                    Some(tally) => Some(Measured::Tally(tally)),
                    None => match body {
                        "OppGreatestLifeTotal" => {
                            Some(Measured::Players(Defined::Opponents, Over::Highest, PlayerStat::Life))
                        }
                        "NumInAllHands" => {
                            Some(Measured::Players(Defined::Players, Over::Sum, PlayerStat::CardsIn(Zone::Hand)))
                        }
                        "BloodthirstAmount" => {
                            let hurt = PlayerStat::Past(PlayerPastStat::DamageToOpponents);
                            Some(Measured::Players(Defined::You, Over::Sum, hurt))
                        }
                        "CardBasePower" => {
                            Some(Measured::Cards(Group::Of(Defined::Source), Measure::Sum(Stat::BasePower)))
                        }
                        "ChromaSource" => Some(Measured::Chroma(Group::Of(Defined::Source), Colors(31))),
                        _ => match body.strip_prefix("TriggeredManaCostDevotion.") {
                            Some(color) => {
                                let color = Colors::from_name(color).ok_or_else(missing)?;
                                Some(Measured::Chroma(Group::Of(Defined::TriggerCard), color))
                            }
                            None => None,
                        },
                    },
                });
            }
            "PlayerCountPlayers" if body == "TiedForHighestLife" => {
                return Ok(Some(Measured::Tally(Tally::TiedForLife)));
            }
            "TargetedObjects" | "TargetedObjectsDistinct" if body == "Amount" => {
                return Ok(Some(Measured::Tally(Tally::Targets { distinct: e.source.ends_with("Distinct") })));
            }
            "TargetedObjects" | "TargetedObjectsDistinct" | "AllTargeted" | "SpellTargeted" => {
                Group::Of(Defined::AllTargets)
            }
            "ThisTargetedPlayer" => {
                return self.player_stat(Defined::Targets, body).ok_or_else(missing)?.map(Some);
            }
            "TriggerRemembered" if self.recalls => Group::Of(Defined::Recalled),
            "ExiledWith" | "OriginalHost" => of(&e.source)?,
            "ReplacedCard" | "ReplacedCardLKI" | "ReplacedSource" => of(&e.source)?,
            "Sacrificed" | "Discarded" | "Returned" | "ExiledCards" | "Exiled" => of(&e.source)?,
            _ => return Ok(None),
        };
        // these are cards as they last were, so what is last known of them is what they are
        let body = body.strip_suffix("LKI").unwrap_or(body);
        Ok(Some(Measured::Cards(group, self.measure(body).ok_or_else(missing)??)))
    }

    fn count_tally(self, body: &str, missing: impl Fn() -> String) -> Lowered<Option<Tally>> {
        let (word, rest) = body.split_once(' ').unwrap_or((body, ""));
        Ok(Some(match word {
            "AbilityYouCtrl" => {
                let own = rest.split(',').map(|kw| self.filter(&format!("Creature.YouCtrl+with{kw}")));
                Tally::Kinds(own.collect::<Lowered<_>>()?)
            }
            "ExactManaCostGraveyard" => Tally::Costs(vec![Zone::Graveyard], self.filter(rest)?),
            "TypesSharedWith" => Tally::TypesShared(self.defined(rest)?),
            "CrewSize" => Tally::CrewSize,
            "CardNumAttacksThisGame" => Tally::AttacksEver,
            "TriggeredManaCostGeneric" => Tally::GenericOfTrigger,
            _ if body.starts_with("NumCombatDamageThisTurn ") => {
                let mut parts = body.split(' ').skip(1);
                let (Some(from), Some(to), None) = (parts.next(), parts.next(), parts.next()) else {
                    return Err(missing());
                };
                Tally::CombatHits(self.filter(from)?, self.filter(to)?)
            }
            "CardNumAttacksThisTurn" => Tally::AttacksThisTurn,
            "EnchantedControllerCreatures" => Tally::CreaturesOfHost,
            "RegeneratedThisTurn" => Tally::Regenerated,
            "PlanarDiceSpecialActionThisTurn" => Tally::PlanarRolls,
            _ if word == "IsPrime" => Tally::Prime(self.amount(rest).map_err(|_| missing())?),
            _ => {
                if let Some(d) = body.strip_prefix("HasNumChosenColors.") {
                    Tally::ChosenColors(self.defined(d)?)
                } else if let Some(f) = body.strip_prefix("DifferentCounterKinds_") {
                    Tally::CounterKinds(self.filter(f)?)
                } else {
                    return Ok(None);
                }
            }
        }))
    }

    /// `UrzaLands.2.1` and `IsPrime X.2.1`, which choose between two amounts.
    pub(crate) fn choosing(self, body: &str) -> Lowered<Option<Count>> {
        let mut parts = body.splitn(3, '.');
        let (Some(test), Some(yes), Some(no)) = (parts.next(), parts.next(), parts.next()) else { return Ok(None) };
        let (tally, least) = if test == "UrzaLands" {
            let all = ["Mine", "Power-Plant", "Tower"];
            let own = all.iter().map(|t| self.filter(&format!("Card.Urza's+{t}+YouCtrl")));
            (Tally::Kinds(own.collect::<Lowered<_>>()?), 3)
        } else if let Some(n) = test.strip_prefix("IsPrime ") {
            (Tally::Prime(self.amount(n)?), 1)
        } else if test == "CardMulticolor" {
            let many = self.filter("Card.MultiColor")?;
            return Ok(Some(Count::SourceIs(many, self.amount(yes)?, self.amount(no)?)));
        } else {
            return Ok(None);
        };
        let tally = Amount::Count(Box::new(Count::Measured(Measured::Tally(tally))));
        Ok(Some(Count::AtLeast(tally, least, self.amount(yes)?, self.amount(no)?)))
    }

    pub(crate) fn odd_measure(text: &str) -> Option<Odd> {
        Some(match text {
            "AllTypes" => Odd::AllTypes,
            "DifferentColorPair" => Odd::ColorPairs,
            "PlaneswalkerType" => Odd::WalkerTypes,
            "LandType" => Odd::LandTypes,
            "SharesCardTypes" => Odd::SharingType,
            _ => return None,
        })
    }

    /// Something else that can be counted of one card. Java: `xCount` with that card in place of the source.
    pub(crate) fn asked_of_card(self, text: &str) -> Lowered<Amount> {
        self.expr(&Expr { scope: None, source: "Count".to_owned(), body: text.to_owned(), operators: Vec::new() })
    }
}

impl Game {
    pub(crate) fn tally(&self, tally: &Tally, ctx: &Ctx, steps: &[Step]) -> i32 {
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        match tally {
            Tally::Kinds(all) => count(all.iter().filter(|f| !self.find(Zone::Battlefield, f, ctx).is_empty()).count()),
            Tally::Prime(n) => {
                let n = self.amount(n, ctx, steps);
                i32::from(n > 1 && (2..n).take_while(|d| d * d <= n).all(|d| n % d != 0))
            }
            Tally::Costs(zones, f) => {
                let found = zones.iter().flat_map(|z| self.find(*z, f, ctx));
                let mut costs: Vec<_> = Vec::new();
                for cost in found.filter_map(|id| self.card(id).rules.mana_cost.clone()) {
                    if !costs.contains(&cost) {
                        costs.push(cost);
                    }
                }
                count(costs.len())
            }
            Tally::CounterKinds(f) => {
                let mut kinds: Vec<_> = Vec::new();
                for id in self.find(Zone::Battlefield, f, ctx) {
                    for (kind, _) in self.card(id).counters.iter().filter(|(_, n)| *n > 0) {
                        if !kinds.contains(kind) {
                            kinds.push(kind.clone());
                        }
                    }
                }
                count(kinds.len())
            }
            Tally::WasAttached(f) => {
                let was = ctx.cause.iter().filter_map(|c| c.card.as_ref()).flat_map(|c| &c.attached);
                // as they were there
                let then = |id: &CardId| match &self.card(*id).last {
                    Some(last) if self.card(*id).zone != Zone::Battlefield => Arc::clone(last),
                    _ => self.snap(*id),
                };
                was.filter(|id| self.matches(f, &then(id), ctx)).count() as i32
            }
            Tally::TypesShared(d) => {
                let others = self.as_they_were(d, ctx, steps);
                let own = ctx.source.types();
                count(own.core.iter().filter(|t| others.iter().any(|c| c.types().is(**t))).count())
            }
            Tally::ChosenColors(d) => {
                let chosen = self.chosen_colors(ctx).0;
                let cards = self.as_they_were(d, ctx, steps);
                cards.iter().map(|c| (c.rules.colors.0 & chosen).count_ones() as i32).sum()
            }
            Tally::TiedForLife => {
                let lives: Vec<_> = self.alive().into_iter().map(|p| self.player(p).life).collect();
                let most = lives.iter().max();
                count(lives.iter().filter(|l| Some(*l) == most).count())
            }
            Tally::Targets { distinct } => {
                let mut all: Vec<Target> = steps.iter().flat_map(|s| &s.targets).copied().collect();
                if all.is_empty() {
                    all.clone_from(&ctx.targets);
                }
                if *distinct {
                    let mut seen = Vec::new();
                    all.retain(|t| {
                        !seen.contains(t) && {
                            seen.push(*t);
                            true
                        }
                    });
                }
                count(all.len())
            }
            Tally::CrewSize => count(ctx.source.marks.crewed.by.len()),
            Tally::AttacksEver => self.annals.attacks.iter().find(|(o, _)| *o == ctx.source.obj).map_or(0, |(_, n)| *n),
            Tally::CombatHits(from, to) => {
                let fits = |d: &&crate::annals::Dealt| {
                    let hit = match (d.to, &d.snap) {
                        (Target::Player(p), _) => self.player_matches(to, p, ctx),
                        (_, Some(s)) => self.matches(to, s, ctx),
                        _ => false,
                    };
                    d.combat && hit && self.matches(from, &d.by, ctx)
                };
                count(self.annals.damage.iter().filter(fits).count())
            }
            Tally::GenericOfTrigger => {
                let card = ctx.cause.as_ref().and_then(|c| c.card.as_ref());
                card.and_then(|c| c.rules.mana_cost.as_ref()).map_or(0, |m| m.generic)
            }
            Tally::AttacksThisTurn => count(self.card(ctx.source.obj.id).attacks_this_turn as usize),
            Tally::CreaturesOfHost => {
                let host = self.card(ctx.source.obj.id).attached_to.map(|h| self.card(h).controller);
                let creature = |c: &crate::state::Card| c.rules.is(CoreType::Creature);
                let theirs = |id: &&CardId| Some(self.card(**id).controller) == host && creature(self.card(**id));
                count(self.battlefield.iter().filter(theirs).count())
            }
            Tally::PlanarRolls => self.planar_rolls,
            Tally::Regenerated => count(self.annals.regenerated.iter().filter(|o| **o == ctx.source.obj).count()),
        }
    }

    pub(crate) fn odd_measured(&self, odd: &Odd, cards: &[Arc<Snap>]) -> i32 {
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        match odd {
            Odd::AllTypes => {
                let mut names: Vec<String> = Vec::new();
                for c in cards {
                    let types = c.types();
                    names.extend(types.core.iter().map(|t| t.name().to_owned()));
                    names.extend(types.supertypes.iter().map(|t| t.name().to_owned()));
                    names.extend(types.subtypes.iter().cloned());
                    names.extend(types.every_creature.iter().flat_map(|all| all.iter().cloned()));
                }
                names.sort_unstable();
                names.dedup();
                count(names.len())
            }
            Odd::ColorPairs => {
                let pairs = cards.iter().map(|c| c.rules.colors).filter(|c| c.count() == 2);
                let mut pairs: Vec<_> = pairs.map(|c| c.0).collect();
                pairs.sort_unstable();
                pairs.dedup();
                count(pairs.len())
            }
            Odd::WalkerTypes => {
                let walkers = cards.iter().filter(|c| c.types().is(CoreType::Planeswalker));
                let mut types: Vec<_> = walkers.flat_map(|c| &c.types().subtypes).collect();
                types.sort_unstable();
                types.dedup();
                count(types.len())
            }
            Odd::LandTypes => {
                let lands = cards.iter().filter(|c| c.types().is(CoreType::Land));
                let mut types: Vec<_> = lands.flat_map(|c| &c.types().subtypes).collect();
                types.sort_unstable();
                types.dedup();
                count(types.len())
            }
            Odd::SharingType => {
                let alike = |a: &Arc<Snap>, b: &Arc<Snap>| a.types().core.iter().any(|t| b.types().is(*t));
                let each = cards.iter().map(|a| cards.iter().filter(|b| a.obj.id == b.obj.id || alike(a, b)).count());
                count(each.max().unwrap_or(0))
            }
        }
    }
}
