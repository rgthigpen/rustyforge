//! Reads costs, mana abilities and what changes costs.

use std::sync::Arc;

use rf_cards::ability::{Ability, SVar};
use rf_cards::cost::{Cost as ScriptCost, CostKind, CostPart};
use rf_cards::expr::Amount as ScriptAmount;
use rf_cards::mana::{Colors, ManaCost, ManaSymbol};
use rf_cards::{ApiType, StaticMode, TriggerType};

use super::{Lower, Lowered, Reader, activated, counter_kind, during, list, zone};
use crate::amounts::{Group, Measure, Measured, Stat};
use crate::cost::is_plain;
use crate::rules::{
    ANY_COLOR, Activated, Alt, Amount, COLORLESS_MANA, Change, Cmp, Condition, Cost, Count, Defined, Duration, Effect,
    Event, Extra, Filter, Kinds, KwSet, Like, ManaSpec, More, Op, Owners, Part, Pay, PriceChange, Produced, Prop,
    SaBase, SaFilter, SaProp, SpecialFor, Spent, Stored, Tag, Times, Together, Valid, What, Zone,
};
use crate::tallies::Tally;

const EXILES: &[CostKind] = &[CostKind::Exile, CostKind::ExileFromGrave];

impl Lower<'_> {
    /// What an X in a mana cost is, if the script says how to work it out. Otherwise the player
    /// chooses it.
    pub(crate) fn worked_out_x(self) -> Lowered<Option<Amount>> {
        match self.face.svars.get("X") {
            None => Ok(None),
            Some(SVar::Expr(e)) if e.source == "Count" && e.body == "xPaid" && e.operators.is_empty() => Ok(None),
            Some(SVar::Expr(e)) => {
                let x = self.expr(e).map_err(|e| format!("cost with X from {e}"))?;
                Ok(Some(x).filter(|x| *x != Amount::Count(Box::new(Count::XPaid))))
            }
            Some(_) => Err("cost with a calculated X".to_owned()),
        }
    }

    pub(crate) fn cost(self, c: &ScriptCost) -> Lowered<Cost> {
        let mut out = Cost { mana: c.mana.clone().unwrap_or_default(), ..Cost::default() };
        if out.mana.symbols.contains(&ManaSymbol::X) {
            out.x = self.worked_out_x()?;
        }
        out.mandatory = c.mandatory;
        // how often is announced, and that number is the X
        match c.mana_restriction.as_deref() {
            None => {}
            Some(name) if self.x_names.contains(&name) => out.times_x = Some(std::mem::take(&mut out.mana)),
            // or something counts how often
            Some(name) if self.face.svars.get(name).is_some() => {
                out.times_x = Some(std::mem::take(&mut out.mana));
                out.x = Some(self.amount(name)?);
            }
            // and the mana cost of what this is attached to
            Some("EnchantedCost") => out.mana_of = Some((Defined::AttachedTo, 0)),
            Some("Exiled") => out.mana_of_exiled = true,
            Some(_) => return Err("cost special mana".to_owned()),
        }
        if let Some(water) = &c.waterbend {
            out.waterbend = Some(if water.symbols.is_empty() {
                Amount::Fixed(water.generic)
            } else if water.symbols[..] == [ManaSymbol::X] && water.generic == 0 {
                out.x = self.worked_out_x()?;
                out.x.clone().unwrap_or_else(|| Amount::Count(Box::new(Count::XPaid)))
            } else {
                return Err("cost Waterbend".to_owned());
            });
            out.mana.generic += water.generic;
            out.mana.symbols.extend(&water.symbols);
        }
        let some = c.parts.iter().any(|p| p.arg(0) == Some("X1+"));
        out.x_min = c.x_min.unwrap_or(0).max(i32::from(some));
        let taps = c.has(CostKind::Tap);
        let untaps = c.has(CostKind::Untap);
        for part in &c.parts {
            if let Some(mut lowered) = self.part(part, taps, untaps)? {
                lowered.said = crate::describe::said(part);
                out.parts.push(lowered);
            }
        }
        out.sort();
        Ok(out)
    }

    /// `ReduceCost$` and `RaiseCost$` of a spell or ability itself.
    pub(crate) fn own_changes(self, r: &Reader<'_>, cost: &mut Cost) -> Lowered<()> {
        // the player names a number before anything else, whether or not the mana cost asks for it
        match r.get("Announce") {
            None => {}
            Some("X") => cost.announces = true,
            Some(name) if self.x_names.contains(&name) => {}
            // see `CardRules::announced`
            Some(names) if names.split(',').all(|name| self.announced().contains(&name)) => {}
            Some(_) => return Err(format!("param {} Announce", r.what())),
        }
        if let Some(n) = r.get("XMin") {
            cost.x_min = cost.x_min.max(n.parse().map_err(|_| r.bad("XMin", n))?);
        }
        // Java: `AbilityUtils.getAnnouncementBounds`. A trigger names how often its cost is paid, which is its X
        let most = r.get("XMax").or_else(|| r.get("AnnounceMax").filter(|_| self.announced().is_empty()));
        cost.x_max = most.map(|n| self.amount(n)).transpose()?;
        cost.chosen_only = match r.get("ManaRestriction") {
            None => false,
            Some("ChosenColor") => true,
            Some(other) => return Err(r.bad("ManaRestriction", other)),
        };
        if let Some(color) = r.get("XColor") {
            // Java: `SpellAbility.getXColor`
            let letters: String = color.split(',').map(crate::lower::color_letter).collect();
            cost.x_kind = Some(
                ManaSymbol::parse(&letters)
                    .filter(|s| s.colors().count() as usize == color.split(',').count())
                    .ok_or_else(|| r.bad("XColor", color))?,
            );
        }
        if let Some(text) = r.get("ReduceCost") {
            let mana = match r.get("ReduceAmount") {
                None => None,
                Some(_) => Some(ManaCost::parse(text).map_err(|e| r.bad("ReduceCost", &e))?),
            };
            cost.less.push((self.amount(r.get("ReduceAmount").unwrap_or(text))?, mana));
        }
        if let Some(text) = r.get("RaiseCost") {
            cost.more.push(if self.face.svars.get(text).is_some() {
                More::Generic(self.amount(text)?)
            } else {
                let more = ScriptCost::parse(text).map_err(|e| format!("cost {e}"))?;
                More::Cost(Box::new(self.cost(&more)?))
            });
        }
        Ok(())
    }

    /// About mana that was spent, if this is.
    pub(crate) fn spent(self, body: &str) -> Lowered<Option<Amount>> {
        let count = |c| Amount::Count(Box::new(c));
        let of_kind = |name: &str| {
            let color = Colors::from_name(name).filter(|c| c.count() <= 1)?;
            Some(Spent::OfKind(if color == Colors::NONE { 5 } else { color.0.trailing_zeros() as u8 }))
        };
        if let Some(rest) = body.strip_prefix("Adamant") {
            let missing = || "count Count$Adamant".to_owned();
            let mut fields = rest.split('.');
            let least = match fields.next().and_then(|n| n.strip_prefix('_')) {
                None => 3,
                Some(n) => n.parse().map_err(|_| missing())?,
            };
            let (Some(color), Some(yes), Some(no)) = (fields.next(), fields.next(), fields.next()) else {
                return Err(missing());
            };
            let spent = count(Count::SpentOnThis(of_kind(color).ok_or_else(missing)?));
            return Ok(Some(count(Count::AtLeast(spent, least, self.amount(yes)?, self.amount(no)?))));
        }
        let from = |rest: &str| self.filter(rest).map(Spent::From);
        Ok(Some(count(match body {
            "Converge" => Count::SpentToCast(Spent::Colors),
            "ManaColorsPaid" => Count::SpentOnThis(Spent::Colors),
            "CastTotalManaSpent" => Count::SpentToCast(Spent::All),
            _ => match body.split_once([' ', '.']) {
                Some(("CastTotalManaSpent", rest)) => Count::SpentToCast(from(rest)?),
                Some(("TotalManaSpent", rest)) => Count::SpentOnThis(from(rest)?),
                Some(("EachSpentToCast", color)) => {
                    Count::SpentToCast(of_kind(color).ok_or("count Count$EachSpentToCast")?)
                }
                _ => return Ok(None),
            },
        })))
    }

    /// Whether three mana of one color was spent on the source.
    pub(crate) fn adamant(self, color: &str) -> Lowered<Condition> {
        let spent = |kind: u8| Amount::Count(Box::new(Count::SpentToCast(Spent::OfKind(kind))));
        let colors = Colors::from_name(color).filter(|c| c.count() == 1);
        let value = match (color, colors) {
            ("Any", _) => {
                let (one, none) = (Amount::Fixed(1), Amount::Fixed(0));
                let enough = |kind| Amount::Count(Box::new(Count::AtLeast(spent(kind), 3, one.clone(), none.clone())));
                let all: Vec<_> = (1..5).map(|kind| crate::rules::MathOp::Plus(enough(kind))).collect();
                Amount::Math(Box::new(enough(0)), all)
            }
            (_, Some(c)) => {
                let kind = c.0.trailing_zeros() as u8;
                return Ok(Condition { value: spent(kind), cmp: Cmp::Ge, to: Amount::Fixed(3) });
            }
            _ => return Err(format!("value etbCounter Adamant$ {color}")),
        };
        Ok(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) })
    }

    /// `Condition$` and `Activation$`.
    pub(crate) fn named_condition(self, name: &str) -> Lowered<Condition> {
        let at_least = |c, n| Condition { value: Amount::Count(Box::new(c)), cmp: Cmp::Ge, to: Amount::Fixed(n) };
        let paid = |extra| at_least(Count::Extra(extra), 1);
        Ok(match name {
            "Kicked" => at_least(Count::TimesKicked, 1),
            "Kicked 1" => paid(Extra::Kicker),
            "Kicked 2" => paid(Extra::SecondKicker),
            "Bargain" => paid(Extra::Bargain),
            "Teamwork" => paid(Extra::Teamwork),
            "OptionalCost" => paid(Extra::Generic),
            "Surge" | "Foretold" => {
                let how = if name == "Surge" { Alt::Surge } else { Alt::Foretold };
                let cast = self.filter_with("Card", Prop::CastFor(how))?;
                at_least(Count::SourceIs(cast, Amount::Fixed(1), Amount::Fixed(0)), 1)
            }
            _ => return self.plain_condition(name),
        })
    }

    /// `UnlessCost$`, which can also be a plain amount (Java: `calculateUnlessCost`).
    pub(crate) fn unless_cost(self, text: &str, r: &Reader<'_>) -> Lowered<Cost> {
        if let Some(of) = text.strip_prefix("DefinedCost_") {
            let (card, less) = of.split_once('_').unwrap_or((of, "Minus0"));
            let less = match (less.strip_prefix("Minus"), less.strip_prefix("Plus")) {
                (Some(n), _) => n.parse().ok(),
                (_, Some(n)) => n.parse::<i32>().ok().map(|n| -n),
                _ => None,
            };
            let less = less.ok_or_else(|| r.bad("UnlessCost", text))?;
            return Ok(Cost { mana_of: Some((self.defined(card)?, less)), ..Cost::default() });
        }
        if let Some(of) = text.strip_prefix("DefinedSACost_") {
            // X is what it was for that spell
            return Ok(Cost { mana_of: Some((self.defined(of)?, 0)), with_x: true, ..Cost::default() });
        }
        if text == "LifeTotalHalfUp" {
            return Ok(Cost::of(vec![Part { pay: Pay::HalfLife, amount: Amount::Fixed(1), said: Default::default() }]));
        }
        if text != "X" && self.face.svars.get(text).is_some() {
            let x = self.amount(text).map_err(|e| format!("cost unless {e}"))?;
            let symbol = match r.get("UnlessColor") {
                None => {
                    return Ok(Cost {
                        mana: ManaCost { generic: 0, symbols: vec![ManaSymbol::X] },
                        x: Some(x),
                        ..Cost::default()
                    });
                }
                Some(color) => color,
            };
            let kind = ManaSymbol::parse(crate::lower::color_letter(symbol));
            return Ok(Cost {
                mana: ManaCost { generic: 0, symbols: vec![ManaSymbol::X] },
                x: Some(x),
                x_kind: Some(kind.ok_or_else(|| r.bad("UnlessColor", symbol))?),
                ..Cost::default()
            });
        }
        match ScriptCost::parse(text) {
            Ok(c) => self.cost(&c),
            Err(_) => Err(format!("cost unless {}", text.split('_').next().unwrap_or(text))),
        }
    }

    /// One part of a cost. `taps` and `untaps` say whether the source is tapped or untapped as well.
    fn part(self, part: &CostPart, taps: bool, untaps: bool) -> Lowered<Option<Part>> {
        let missing = || format!("cost {}", part.kind.token());
        let amount = || match part.amount() {
            ScriptAmount::Fixed(n) => Ok(Amount::Fixed(n)),
            // at least one, see below
            // any number of cards that are something together
            ScriptAmount::Named(name) if name == "1+" && part.args.iter().any(|a| a.contains("+withTotal")) => {
                Ok(Amount::Fixed(1))
            }
            ScriptAmount::Named(name) if name == "X1+" => Ok(Amount::Count(Box::new(Count::XPaid))),
            // Java writes the number into the cost of whatever is played
            ScriptAmount::Named(name) if name == "ConvertedManaCost" => {
                Ok(Amount::Count(Box::new(Count::SpellManaValue)))
            }
            ScriptAmount::Named(name) if name == "WholeManaCost" => Ok(Amount::Count(Box::new(Count::PlayedManaValue))),
            ScriptAmount::Named(name) => self.amount(&name).map_err(|e| format!("cost {} of {e}", part.kind.token())),
        };
        // what it is paid with is the second argument, except where there is another number before it
        let type_at = match part.kind {
            CostKind::SubCounter
            | CostKind::RemoveAnyCounter
            | CostKind::AddCounter
            | CostKind::PutCardToLibFromHand
            | CostKind::PutCardToLibFromGrave
            | CostKind::PutCardToLibFromSameGrave
            | CostKind::PutCardToLibFromBattlefield => 2,
            _ => 1,
        };
        let what = || -> Lowered<What> {
            let text = part.arg(type_at).unwrap_or("CARDNAME");
            Ok(match text {
                "CARDNAME" | "NICKNAME" => What::Source,
                "OriginalHost" if matches!(part.kind, CostKind::Exile | CostKind::SubCounter) => {
                    What::This(crate::rules::GIVER.id)
                }
                "SameColor" if part.kind == CostKind::Reveal => What::LikeColored,
                "LastDrawn" if part.kind == CostKind::Discard => What::LastDrawn,
                "All" if matches!(part.kind, CostKind::ExileFromHand | CostKind::ExileFromGrave) => What::All,
                "OriginalHost" | "All" | "LastDrawn" | "SameColor" => {
                    return Err(format!("cost {} {text}", part.kind.token()));
                }
                // the filter is what is left without that
                _ if text.contains("FromTopGrave") && part.kind == CostKind::ExileFromGrave => {
                    let rest = text.replace("+FromTopGrave", "").replace("FromTopGrave+", "");
                    What::OnTop(self.filter(&list(&rest))?)
                }
                _ if text.contains("+withSharedCardType") && part.kind == CostKind::ExileCtrlOrGrave => {
                    What::OneType(self.filter(&list(&text.replace("+withSharedCardType", "")))?)
                }
                _ if matches!(part.kind, CostKind::Discard | CostKind::Sacrifice) && text.contains("+With") => {
                    if let Some(of) = text.strip_suffix("+WithDifferentNames") {
                        What::Named(self.filter(&list(of))?, false)
                    } else if let Some(of) = text.strip_suffix("+WithSameName") {
                        What::Named(self.filter(&list(of))?, true)
                    } else {
                        What::Cards(self.filter(&list(text))?)
                    }
                }
                _ => {
                    for (mark, kinds) in
                        [("+withTypesGE", EXILES), ("+withTotalManaSymbols_", EXILES), ("+withTotalCMCEQ", EXILES)]
                    {
                        let Some((of, n)) = text.split_once(mark).filter(|_| kinds.contains(&part.kind)) else {
                            continue;
                        };
                        let together = match mark {
                            "+withTypesGE" => Together::Types(n.parse().map_err(|_| missing())?),
                            "+withTotalCMCEQ" => Together::ManaValue(self.amount(n)?),
                            _ => {
                                let (color, n) = n.split_once("_GE").ok_or_else(missing)?;
                                let color = Colors::from_name(color).ok_or_else(missing)?;
                                Together::Symbols(color, n.parse().map_err(|_| missing())?)
                            }
                        };
                        return Ok(What::Set(self.filter(&list(of))?, together));
                    }
                    What::Cards(self.filter(&list(text))?)
                }
            })
        };
        let exile = |from: Vec<Zone>, whose| Ok::<_, String>(Pay::Exile { from, whose, what: what()? });
        let library = |from, whose, what| {
            let bottom = match part.arg(1) {
                Some("0") => false,
                Some("-1") => true,
                _ => return Err(missing()),
            };
            Ok(Pay::ToLibrary { from, whose, what, bottom })
        };
        let pay = match part.kind {
            CostKind::Tap => Pay::Tap,
            CostKind::Untap => Pay::Untap,
            CostKind::PayLife => Pay::Life,
            CostKind::PayEnergy => Pay::Energy,
            CostKind::DamageYou => Pay::Damage,
            CostKind::Mill => Pay::Mill,
            CostKind::Draw => Pay::Draw(self.filter(part.arg(1).unwrap_or("You"))?),
            CostKind::GainLife => {
                let players = match part.arg(2) {
                    None => 1,
                    Some("*") => usize::MAX,
                    Some(n) => n.parse().map_err(|_| missing())?,
                };
                Pay::GainLife(self.filter(part.arg(1).unwrap_or_default())?, players)
            }
            CostKind::Sacrifice if part.arg(1) == Some("OriginalHost") => Pay::SacrificeThis(crate::rules::GIVER.id),
            CostKind::Unattach if part.arg(0) == Some("OriginalHost") => Pay::UnattachThis(crate::rules::GIVER.id),
            CostKind::TapType if part.arg(1) == Some("OriginalHost") => Pay::TapThis(crate::rules::GIVER.id),
            CostKind::TapType => {
                let text = part.arg(1).unwrap_or_default();
                if let Some(text) = text.strip_suffix(".sharesCreatureTypeWith") {
                    let pay = Pay::TapAlike { what: self.filter(&list(text))?, source_too: !taps };
                    return Ok(Some(Part { pay, amount: amount()?, said: Default::default() }));
                }
                if let Some((text, power)) = text.split_once("+withTotalPowerGE") {
                    let what = self.filter(&list(text))?;
                    let pay = Pay::TapOthers { what, source_too: !taps, power: true };
                    return Ok(Some(Part {
                        pay,
                        amount: Amount::Fixed(power.parse().map_err(|_| missing())?),
                        said: Default::default(),
                    }));
                }
                Pay::TapOthers { what: self.filter(&list(text))?, source_too: !taps, power: false }
            }
            CostKind::UntapType => {
                Pay::UntapOthers { what: self.filter(&list(part.arg(1).unwrap_or_default()))?, source_too: !untaps }
            }
            CostKind::Sacrifice => {
                if part.arg(0) == Some("All") {
                    let What::Cards(f) = what()? else { return Err("cost Sac All".to_owned()) };
                    return Ok(Some(Part {
                        pay: Pay::SacrificeAll(f),
                        amount: Amount::Fixed(1),
                        said: Default::default(),
                    }));
                }
                Pay::Sacrifice(what()?)
            }
            CostKind::Discard => Pay::Discard(match part.arg(1) {
                Some("Hand") => What::Hand,
                Some("Random") => What::Random,
                _ => what()?,
            }),
            CostKind::Exile => exile(vec![Zone::Battlefield], Owners::Payer)?,
            CostKind::ExileFromHand => exile(vec![Zone::Hand], Owners::Payer)?,
            CostKind::ExileFromGrave if part.arg(1).is_some_and(|t| t.contains("+withTotalCMCGE")) => {
                let (text, least) = part.arg(1).and_then(|t| t.split_once("+withTotalCMCGE")).ok_or_else(missing)?;
                let amount = Amount::Fixed(least.parse().map_err(|_| missing())?);
                return Ok(Some(Part {
                    pay: Pay::ExileWorth(self.filter(&list(text))?),
                    amount,
                    said: Default::default(),
                }));
            }
            CostKind::ExileFromGrave => exile(vec![Zone::Graveyard], Owners::Payer)?,
            CostKind::ExileFromTop => exile(vec![Zone::Library], Owners::Payer)?,
            CostKind::ExileAnyGrave => exile(vec![Zone::Graveyard], Owners::Anyone)?,
            CostKind::ExileSameGrave => exile(vec![Zone::Graveyard], Owners::OnePlayer)?,
            CostKind::ExileFromStack => exile(vec![Zone::Stack], Owners::Anyone)?,
            CostKind::ExileCtrlOrGrave => exile(vec![Zone::Battlefield, Zone::Graveyard], Owners::Payer)?,
            CostKind::Return => Pay::Return(what()?),
            CostKind::GainControl => Pay::GainControl(what()?),
            CostKind::Reveal => {
                Pay::Reveal(vec![Zone::Hand], if part.arg(1) == Some("Hand") { What::Hand } else { what()? })
            }
            CostKind::Forage => Pay::Forage,
            CostKind::ChooseColor => Pay::ChooseColor,
            CostKind::RevealChosen => Pay::RevealChosen { player: part.arg(0) == Some("Player") },
            CostKind::ChooseCreatureType => {
                Pay::Choose(self.scripted_effect(ApiType::ChooseType, "Defined$ You | Type$ Creature")?)
            }
            CostKind::Exert => Pay::Exert(what()?),
            // Java: `CostReveal` from all zones
            CostKind::ChooseCard => {
                let zones = vec![Zone::Battlefield, Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Library];
                Pay::Reveal(zones, what()?)
            }
            CostKind::Behold | CostKind::RevealOrChoose => Pay::Reveal(vec![Zone::Hand, Zone::Battlefield], what()?),
            CostKind::SubCounter if part.args.len() == 5 => {
                // also from what is somewhere else, such as a suspended card
                let What::Cards(f) = what()? else { return Err(missing()) };
                let zones = part.arg(4).unwrap_or_default().split(',').map(zone).collect::<Lowered<_>>()?;
                Pay::Counters(any_counter(part.arg(1))?, What::InZones(zones, f))
            }
            CostKind::SubCounter if part.args.len() <= 4 => {
                let (kind, what) = (any_counter(part.arg(1))?, what()?);
                match part.arg(0) {
                    Some("All") => {
                        let (Some(kind), What::Source | What::This(_)) = (kind, &what) else {
                            return Err("cost SubCounter All".to_owned());
                        };
                        let all = Amount::Count(Box::new(match what {
                            What::Source => Count::SourceCounters(kind.clone()),
                            _ => Count::Measured(Measured::Cards(
                                Group::Of(Defined::OriginalHost),
                                Measure::Sum(Stat::Counters(kind.clone())),
                            )),
                        }));
                        return Ok(Some(Part {
                            pay: Pay::Counters(Some(kind), what),
                            amount: all,
                            said: Default::default(),
                        }));
                    }
                    _ => Pay::Counters(kind, what),
                }
            }
            CostKind::RemoveAnyCounter => Pay::AnyCounters(any_counter(part.arg(1))?, what()?),
            CostKind::AddCounter => Pay::PutCounters(counter_kind(part.arg(1).unwrap_or_default())?, what()?),
            CostKind::Blight => {
                Pay::PutCounters(crate::rules::CounterKind::M1M1, What::Cards(self.filter("Creature.YouCtrl")?))
            }
            CostKind::PutCardToLibFromHand => library(Zone::Hand, Owners::Payer, what()?)?,
            CostKind::PutCardToLibFromGrave => library(Zone::Graveyard, Owners::Payer, what()?)?,
            CostKind::PutCardToLibFromSameGrave => library(Zone::Graveyard, Owners::OnePlayer, what()?)?,
            CostKind::PutCardToLibFromBattlefield => library(Zone::Battlefield, Owners::Payer, what()?)?,
            CostKind::ExiledMoveToGrave => Pay::ExiledToGraveyard(match what()? {
                What::Cards(f) => f,
                _ => return Err(missing()),
            }),
            CostKind::CollectEvidence => Pay::Evidence,
            CostKind::FlipCoin => Pay::Flip,
            CostKind::RollDice => Pay::Roll {
                sides: part.arg(1).and_then(|n| n.parse().ok()).ok_or_else(missing)?,
                name: part.arg(2).ok_or_else(missing)?.to_owned(),
            },
            // the first argument is what happens and not how many
            CostKind::RemoveStoredRoll => {
                let which = match (part.arg(0), part.arg(3), part.arg(4)) {
                    (Some("Remove"), Some("All"), None) => Stored::All,
                    (Some("Remove"), None | Some("1"), None) => Stored::One(None),
                    (Some("Remove"), Some("1"), Some(n)) => Stored::One(Some(n.parse().map_err(|_| missing())?)),
                    (Some("Replace"), None | Some("1"), None) => {
                        Stored::Changed(part.arg(1).and_then(|n| n.parse().ok()).ok_or_else(missing)?)
                    }
                    _ => return Err(missing()),
                };
                let pay = Pay::StoredRoll { which, name: part.arg(2).ok_or_else(missing)?.to_owned() };
                return Ok(Some(Part { pay, amount: Amount::Fixed(1), said: Default::default() }));
            }
            CostKind::AddMana => {
                let kind = Colors::from_name(&crate::lower::color_name(part.arg(1).unwrap_or_default()));
                Pay::AddMana(kind.filter(|c| c.count() == 1).ok_or_else(missing)?.0.trailing_zeros() as usize)
            }
            CostKind::AddCounterYou if part.arg(1) == Some("POISON") => Pay::PlayerCounters(crate::poison::poison()),
            CostKind::BeholdExile => exile(vec![Zone::Hand, Zone::Battlefield], Owners::Payer)?,
            CostKind::Unattach => Pay::Unattach(match part.arg(0) {
                Some("CARDNAME" | "NICKNAME") => What::Source,
                Some(text) => What::Cards(self.filter(&list(text))?),
                None => return Err(missing()),
            }),
            _ => return Err(missing()),
        };
        // `Discard<0/Hand>` and `Discard<1/Hand>` are the same
        Ok(Some(Part { pay, amount: amount()?, said: Default::default() }))
    }

    /// Whether an effect or one that follows it moves a card to or from a library, whatever happens in
    /// the game. Java: `movesCardToOrFromLibrary` of each effect.
    fn touches_library(self, a: &Ability) -> bool {
        use ApiType as A;
        let zone = |key: &str| {
            a.params.get(key).is_some_and(|zones| zones.split(',').any(|z| matches!(z.trim(), "Library" | "All")))
        };
        let here = match a.api {
            A::Draw | A::Mill | A::Dig | A::DigUntil | A::Surveil | A::Explore | A::Discover | A::Connive => true,
            A::Seek | A::Learn | A::Heist => true,
            A::ChangeZone | A::ChangeZoneAll => zone("Origin") || zone("Destination"),
            A::Play => zone("ValidZone"),
            A::Manifest | A::ManifestDread | A::Cloak => a.params.get("ChoiceZone").is_none() || zone("ChoiceZone"),
            _ => false,
        };
        let next = a.params.get("SubAbility").and_then(|name| self.face.svars.get(name));
        here || matches!(next, Some(SVar::Ability(next)) if self.touches_library(next))
    }

    /// An `AB$` line once its effect has been read.
    pub(crate) fn activated_ability(self, a: &Ability, r: &Reader<'_>, effect: Arc<Effect>) -> Lowered<Activated> {
        let mut cost = self.cost(a.cost.as_ref().ok_or("cost none")?)?;
        self.own_changes(r, &mut cost)?;
        let text = self.text(a.params.get("SpellDescription"));
        let (loyalty, power_up) = (r.flag("Planeswalker")?, r.flag("PowerUp")?);
        r.get("Ultimate");
        let from = cost.parts.iter().find_map(|p| match &p.pay {
            Pay::Exile { from, what: What::Source, .. } => Some(from[0]),
            Pay::Discard(What::Source) => Some(Zone::Hand),
            Pay::ToLibrary { from, what: What::Source, .. } => Some(*from),
            _ => None,
        });
        // Java: `SpellAbilityEffect.buildSpellAbility`
        let (forecast, boast) = (r.flag("Forecast")?, r.flag("Boast")?);
        let zone = match r.get("ActivationZone") {
            Some(z) => zone(z)?,
            None if forecast => Zone::Hand,
            None => Zone::Battlefield,
        };
        let known = [Zone::Battlefield, Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Command, Zone::Stack];
        if from.is_some_and(|z| z != zone) || !known.contains(&zone) {
            return Err("param ActivationZone".to_owned());
        }
        // CR 605.1a: any part of it that makes mana is enough, if it has no targets, paying for it does
        // not touch a library, and it is not a loyalty ability
        let library = cost.parts.iter().any(|p| {
            matches!(&p.pay, Pay::Mill | Pay::Draw(_) | Pay::ToLibrary { .. })
                || matches!(&p.pay, Pay::Exile { from, .. } if from.contains(&Zone::Library))
        });
        // Java: `SpellAbility.isManaAbility`, which only looks at the first effect for targets
        let is_mana = !library
            && !loyalty
            && !self.touches_library(a)
            && effect.target.is_none()
            && effect.chain().any(|e| matches!(e.op, Op::Mana(_)));
        Ok(Activated {
            cost_text: a.params.get("Cost").unwrap_or_default().to_owned(),
            zone,
            also: r.get("AdditionalActivationZone").map(super::zone).transpose()?,
            is_mana,
            loyalty,
            power_up,
            exhaust: r.flag("Exhaust")?,
            sorcery_speed: r.flag("SorcerySpeed")? || loyalty,
            your_turn: r.flag("PlayerTurn")? || forecast,
            opponents_turn: r.flag("OpponentTurn")?,
            first_combat: r.flag("ActivationFirstCombat")?,
            boast,
            per_game: match (r.get("GameActivationLimit"), r.flag("Exhaust")?) {
                (None, exhaust) => (exhaust || power_up).then_some(1),
                (Some(n), _) => Some(n.parse().map_err(|_| r.bad("GameActivationLimit", n))?),
            },
            activator: match r.get("Activator") {
                None | Some("You") => None,
                // Java: `Player.isValid` only knows a few names, and nobody is anything else. So what Frogkin
                // Kidnapper has taken never comes back
                Some("RememberedOwner") => Some(Filter(Vec::new())),
                Some(a) => Some(self.filter(a)?),
            },
            not_while_paying: r.flag("InstantSpeed")?,
            with_creatures: r.get("TapCreaturesForMana").is_some(),
            per_turn: match r.get("ActivationLimit") {
                None => forecast.then_some(1),
                Some(n) => n.parse().ok(),
            },
            per_turn_counted: match r.get("ActivationLimit") {
                Some(n) if n.parse::<u32>().is_err() => Some(self.amount(n)?),
                _ => None,
            },
            conditions: {
                let mut all = self.conditions(r, "")?;
                all.extend(forecast.then(|| during("Upkeep")).transpose()?);
                if boast {
                    let attacked = self.filter("Card.attackedThisTurn")?;
                    let value = Amount::Count(Box::new(Count::SourceIs(attacked, Amount::Fixed(1), Amount::Fixed(0))));
                    all.push(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) });
                }
                all.extend(r.get("Activation").map(|name| self.named_condition(name)).transpose()?);
                if let Some(list) = r.get("ActivationGameTypes") {
                    // there is no other kind of game with commanders here
                    if !list.split(',').any(|t| t == "Commander") {
                        return Err(r.bad("ActivationGameTypes", list));
                    }
                    let value = Measured::Rare(crate::rarities::Rare::Commanders);
                    let value = Amount::Count(Box::new(Count::Measured(value)));
                    all.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
                }
                all
            },
            ..activated(cost, effect, text)
        })
    }

    /// `DB$ Mana` and `DB$ ManaReflected`.
    pub(crate) fn produced(self, r: &Reader<'_>, targets: bool) -> Lowered<Produced> {
        let reflects = r.get("ReflectProperty");
        let kinds = match reflects {
            Some(property) => self.reflected(r, property)?,
            None => self.produced_kinds(r.need("Produced")?)?,
        };
        let who = match r.get("Defined") {
            None if targets => Defined::Targets,
            None => Defined::You,
            Some(d) => self.defined(d)?,
        };
        let mut spec =
            ManaSpec { persistent: r.flag("PersistentMana")?, combat: r.flag("CombatMana")?, ..ManaSpec::default() };
        if let Some(text) = r.get("RestrictValid") {
            // Java: `meetsManaRestrictions` says yes to this one, and `meetsManaShardRestrictions` looks at what is paid
            spec.colored_only = text == "CantPayGenericCosts";
            if !spec.colored_only {
                spec.only = text.split(',').map(|one| self.restriction(one)).collect::<Lowered<_>>()?;
            }
        }
        if let Some(text) = r.get("AddsCounters") {
            let mut fields = text.split('_');
            let (Some(valid), Some(kind), Some(n)) = (fields.next(), fields.next(), fields.next()) else {
                return Err(r.bad("AddsCounters", text));
            };
            spec.counters = Some((self.filter(valid)?, counter_kind(kind)?, self.amount(n)?));
            // Java: `GameActionUtil.createETBCountersEffect`
            spec.counters_later = Some(self.recalling().effect_of_lines(&format!(
                "SVar:KwEffect:DB$ Effect | ReplacementEffects$ KwMoved | Duration$ Permanent | ForgetOnMoved$ Stack \
                 | RememberObjects$ DelayTriggerRememberedLKI\n\
                 SVar:KwMoved:Event$ Moved | ValidCard$ Card.IsRemembered | Destination$ Battlefield | ReplaceWith$ KwPut \
                 | ReplacementResult$ Updated | Description$ It enters with counters on it.\n\
                 SVar:KwPut:DB$ PutCounter | Defined$ ReplacedCard | CounterType$ {kind} | ETB$ True | CounterNum$ {n}"
            ))?);
        }
        if let Some(text) = r.get("AddsKeywords") {
            let valid = self.sa_filter(r.need("AddsKeywordsValid")?)?;
            let duration = match r.get("AddsKeywordsUntil") {
                None => Duration::Permanent,
                Some("UntilEOT") => Duration::EndOfTurn,
                Some(d) => return Err(r.bad("AddsKeywordsUntil", d)),
            };
            let granted = self.granted(text)?;
            if granted.hidden != KwSet::EMPTY || granted.switches > 0 {
                return Err(format!("value Mana AddsKeywords$ {text}"));
            }
            let change = crate::rules::AbilityChange { gain: granted.gain, ..Default::default() };
            spec.keywords = Some((valid, Arc::new(change), duration));
        }
        if let Some(name) = r.get("TriggersWhenSpent") {
            let Some(SVar::Trigger(t)) = self.face.svars.get(name) else { return Err(format!("trigger {name}")) };
            let mut trigger = self.recalling().trigger(t)?;
            // only on what the mana was spent on, which the trigger remembers
            match &mut trigger.event {
                Event::SpellCast { card, .. } => {
                    let any = || Filter(vec![crate::lower::alternative(crate::rules::Base::Card)]);
                    for a in &mut card.get_or_insert_with(any).0 {
                        a.props.push((false, Prop::In(Defined::Recalled)));
                    }
                }
                Event::Watched(TriggerType::SpellAbilityCast) => {
                    trigger.tests.push(crate::watched::Test::AboutRecalled);
                }
                _ => return Err("param Mana TriggersWhenSpent on something else".to_owned()),
            }
            spec.trigger = Some(Arc::new(trigger));
        }
        if let Some(text) = r.get("AddsNoCounter") {
            let any = text.eq_ignore_ascii_case("True");
            spec.no_counter = Some(self.filter(if any { "Card" } else { text })?);
        }
        let amount = self.amount(r.get("Amount").unwrap_or("1"))?;
        let spec = (spec != ManaSpec::default()).then(|| Arc::new(spec));
        let each = r.get("Each").map(|n| self.amount(n)).transpose()?;
        if each.is_some() && !matches!(kinds, Kinds::Each(_) | Kinds::Different(_)) {
            return Err("param Mana Each".to_owned());
        }
        let chooser = r.get("Chooser").map(|d| self.defined(d)).transpose()?;
        let firebends = r.get("KwFirebending").is_some();
        Ok(Produced { kinds, amount, each, who, chooser, firebends, spec })
    }

    fn reflected(self, r: &Reader<'_>, property: &str) -> Lowered<Kinds> {
        let colorless = match r.need("ColorOrType")? {
            "Type" => true,
            "Color" => false,
            other => return Err(r.bad("ColorOrType", other)),
        };
        let each = match r.get("Produced") {
            None => false,
            // Java: `AbilityManaPart.isComboMana`
            Some("Combo") => true,
            Some(_) => return Err("param ManaReflected Produced".to_owned()),
        };
        let valid = || {
            let text = r.need("Valid")?;
            Ok::<_, String>(match text.strip_prefix("Defined.") {
                None => Valid::Cards(Zone::Battlefield, self.filter(text)?),
                Some(defined) => match super::count_zone(defined) {
                    Some((zone, filter)) => Valid::Cards(zone, self.filter(filter)?),
                    None => Valid::Defined(self.defined(defined)?),
                },
            })
        };
        let like = match property {
            "Is" if !colorless => Like::ColorOf(valid()?),
            "Produce" => Like::MadeBy { cards: valid()?, colorless },
            "Produced" => Like::Made { colorless },
            other => return Err(r.bad("ReflectProperty", other)),
        };
        Ok(if each { Kinds::LikeEach(like) } else { Kinds::Like(like) })
    }

    /// One alternative of `RestrictValid$` (Java: `AbilityManaPart.meetsManaRestrictions`).
    fn restriction(self, text: &str) -> Lowered<SaFilter> {
        let with = |negated, base, props| SaFilter { negated, base, props };
        let costs = |symbol| Ok(with(false, SaBase::Any, vec![(false, SaProp::CostHas(symbol))]));
        match text {
            "nonSpell" => Ok(with(false, SaBase::NotSpell, Vec::new())),
            "CumulativeUpkeep" => Ok(with(false, SaBase::Upkeep, Vec::new())),
            "CostContainsX" => costs(ManaSymbol::X),
            "CostContainsC" => ManaSymbol::parse("C").map_or_else(|| Err(text.to_owned()), costs),
            "CantCastNonArtifactSpells" => {
                let artifact = SaProp::Card(crate::rules::Prop::Core(rf_cards::CoreType::Artifact));
                Ok(with(true, SaBase::Spell, vec![(true, artifact)]))
            }
            "CantPayGenericCosts" => Err("value Mana RestrictValid$ CantPayGenericCosts".to_owned()),
            _ if text.starts_with("Static.") => {
                let props = text["Static.".len()..].split('+').map(|name| {
                    Ok(match name {
                        "Unlock" => (false, SaProp::Special(SpecialFor::Unlock)),
                        "Foretelling" => (false, SaProp::Special(SpecialFor::Foretell)),
                        "isTurnFaceUp" => (false, SaProp::Special(SpecialFor::TurnUp)),
                        "MorphUp" => (false, SaProp::Special(SpecialFor::MorphUp)),
                        "ManifestUp" => (false, SaProp::Special(SpecialFor::ManifestUp)),
                        _ => {
                            let (not, prop) = self.prop(name)?;
                            if !is_plain(&prop) {
                                return Err(format!("value Mana RestrictValid$ {text}"));
                            }
                            (not, SaProp::Card(prop))
                        }
                    })
                });
                Ok(with(false, SaBase::Special, props.collect::<Lowered<_>>()?))
            }
            _ => match text.strip_prefix("CantCastSpellFrom") {
                Some(z) => Ok(with(true, SaBase::Spell, vec![(false, SaProp::CastFrom(zone(z)?))])),
                None => self.sa_filter(text),
            },
        }
    }

    /// Java: `SpellAbility.isValid`.
    pub(crate) fn sa_filter(self, text: &str) -> Lowered<SaFilter> {
        let (base, props) = text.split_once('.').unwrap_or((text, ""));
        let (negated, base) = base.strip_prefix('!').map_or((false, base), |b| (true, b));
        let base = match base {
            "Spell" => SaBase::Spell,
            "Activated" => SaBase::Activated,
            "SpellAbility" => SaBase::Any,
            "Static" => SaBase::Special,
            other => return Err(format!("filter ability {other}")),
        };
        let props = props.split('+').filter(|p| !p.is_empty()).map(|p| {
            let (negated, name) = p.strip_prefix('!').map_or((false, p), |n| (true, n));
            let prop = match name {
                "ManaAbility" => SaProp::ManaAbility,
                "Foretelling" => SaProp::Special(SpecialFor::Foretell),
                "Plotting" => SaProp::Special(SpecialFor::Plot),
                "Unlock" => SaProp::Special(SpecialFor::Unlock),
                "isTurnFaceUp" => SaProp::Special(SpecialFor::TurnUp),
                "MorphUp" => SaProp::Special(SpecialFor::MorphUp),
                "Loyalty" => SaProp::Loyalty,
                "hasTapCost" => SaProp::Taps,
                "Equip" => SaProp::Tag(Tag::Equip),
                "Cycling" => SaProp::Tag(Tag::Cycling),
                "Boast" => SaProp::Boasts,
                "Exhaust" => SaProp::Exhausts,
                "otherAbility" => SaProp::Other,
                "PowerUp" => SaProp::PowersUp,
                "Crew" => SaProp::Tag(Tag::Crew),
                "Outlast" => SaProp::Tag(Tag::Outlast),
                "Saddle" => SaProp::Tag(Tag::Saddle),
                "Station" => SaProp::Tag(Tag::Station),
                "Ninjutsu" => SaProp::Tag(Tag::Ninjutsu),
                "Unearth" => SaProp::Tag(Tag::Unearth),
                "ClassLevelUp" => SaProp::Tag(Tag::Class),
                "Kicked" => SaProp::Kicked,
                "Buyback" => SaProp::CastFor(Alt::Buyback),
                "Flashback" => SaProp::CastFor(Alt::Flashback),
                "Dash" => SaProp::CastFor(Alt::Dash),
                "Blitz" => SaProp::CastFor(Alt::Blitz),
                "Disturb" => SaProp::CastFor(Alt::Disturb),
                "isCastFaceDown" => SaProp::CastFor(Alt::FaceDown),
                "Bargain" => SaProp::Paid(Extra::Bargain),
                "Teamwork" => SaProp::Paid(Extra::Teamwork),
                "YouCtrl" => SaProp::YouControl,
                "OppCtrl" => SaProp::OpponentControls,
                "ManaAbilityCantPaidFor" => SaProp::CantPayFor,
                _ if name.starts_with("IsTargeting ") => {
                    SaProp::Targeting(self.defined(&name["IsTargeting ".len()..].replace('~', "+"))?)
                }
                "MayPlaySource" => {
                    let (not, prop) = self.prop("CastSa Spell.MayPlaySource")?;
                    return Ok((negated != not, SaProp::Card(prop)));
                }
                _ if name.starts_with("cmc") && base == SaBase::Spell => {
                    let (cmp, to) = self.compare(&name[3..])?;
                    SaProp::ManaValue(cmp, to)
                }
                _ => {
                    let (not, prop) = self.prop(name)?;
                    if !is_plain(&prop) {
                        return Err(format!("filter ability {name}"));
                    }
                    return Ok((negated != not, SaProp::Card(prop)));
                }
            };
            Ok((negated, prop))
        });
        Ok(SaFilter { negated, base, props: props.collect::<Lowered<_>>()? })
    }

    /// `Mode$ ReduceCost`, `RaiseCost` and `SetCost`.
    pub(crate) fn price_change(
        self,
        mode: StaticMode,
        r: &Reader<'_>,
        conditions: Vec<Condition>,
    ) -> Lowered<PriceChange> {
        let amount = r.get("Amount");
        let relative = r.flag("Relative")?;
        let times = |text: &str| -> Lowered<Times> {
            Ok(match text {
                "AffectedX" => {
                    let n = self.amount(text)?;
                    let tally = match &n {
                        Amount::Count(c) => match &**c {
                            Count::Measured(Measured::Tally(tally)) => Some(tally),
                            _ => None,
                        },
                        _ => None,
                    };
                    match tally {
                        // Java takes the types of the card that costs less, but looks for the others from here
                        Some(Tally::TypesShared(d)) => Times::TypesShared(d.clone()),
                        _ => Times::Affected(n),
                    }
                }
                "Undaunted" => Times::Opponents,
                "Strive" => Times::Targets,
                "Escalate" => Times::Modes,
                _ if relative => {
                    let n = self.amount(text)?;
                    let tally = match &n {
                        Amount::Count(c) => match &**c {
                            Count::Measured(Measured::Tally(tally)) => Some(tally),
                            _ => None,
                        },
                        _ => None,
                    };
                    // here that is the card with the spell or ability that costs less
                    let itself = |d: &Defined| *d == Defined::OriginalHost;
                    match tally {
                        Some(Tally::ChosenColors(d)) if itself(d) => Times::ChosenColors,
                        _ if crate::rarities::is_about_target(&n) => Times::AboutTarget(n),
                        _ => Times::Relative(n),
                    }
                }
                _ => {
                    let amount = self.amount(text)?;
                    // such an X is about the spell, which this does not look at
                    if amount == Amount::Count(Box::new(Count::XPaid)) {
                        return Err(r.bad("Amount", text));
                    }
                    Times::Fixed(amount)
                }
            })
        };
        let change = match mode {
            StaticMode::RaiseCost => {
                let cost = ScriptCost::parse(r.get("Cost").unwrap_or("1")).map_err(|e| format!("cost {e}"))?;
                let times = match r.get("ForEachShard") {
                    Some(color) => Times::Symbols(
                        Colors::from_name(color)
                            .filter(|c| c.count() == 1)
                            .ok_or_else(|| r.bad("ForEachShard", color))?
                            .0,
                    ),
                    None => times(amount.unwrap_or("1"))?,
                };
                Change::More(Box::new(self.cost(&cost)?), times)
            }
            StaticMode::ReduceCost => Change::Less {
                by: times(amount.ok_or("param ReduceCost without Amount")?)?,
                mana: r.get("Color").map(|c| ManaCost::parse(c).map_err(|e| r.bad("Color", &e))).transpose()?,
                only_colored: r.flag("IgnoreGeneric")?,
                least: r.get("MinMana").map_or(Ok(0), |n| n.parse().map_err(|_| r.bad("MinMana", n)))?,
            },
            _ => {
                if !r.flag("RaiseTo")? {
                    return Err("param SetCost without RaiseTo".to_owned());
                }
                let n = amount.unwrap_or_default();
                Change::AtLeast(n.parse().map_err(|_| r.bad("Amount", n))?)
            }
        };
        let filter = |key: &str| r.get(key).map(|f| self.filter(f)).transpose();
        Ok(PriceChange {
            change,
            card: filter("ValidCard")?,
            sa: r.get("ValidSpell").map_or(Ok(Vec::new()), |v| v.split(',').map(|f| self.sa_filter(f)).collect())?,
            activator: filter("Activator")?,
            base: match r.get("Type") {
                None => SaBase::Any,
                Some("Spell") => SaBase::Spell,
                Some("Ability") => SaBase::Activated,
                Some("Foretell") => SaBase::Special,
                Some(t) => return Err(r.bad("Type", t)),
            },
            first: match r.get("Type") {
                Some("Spell") => r.flag("OnlyFirstSpell")?,
                Some("Foretell") => r.flag("FirstForetell")?,
                _ => false,
            },
            from: r.get("AffectedZone").map(|z| z.split(',').map(zone).collect()).transpose()?,
            target: filter("ValidTarget")?.map(|f| Ok::<_, String>((f, !r.flag("UnlessValidTarget")?))).transpose()?,
            zones: match r.get("EffectZone") {
                None => vec![Zone::Battlefield],
                Some("All") => Vec::new(),
                Some("Stack") => vec![Zone::Stack],
                Some(z) => z.split(',').map(zone).collect::<Lowered<_>>()?,
            },
            conditions,
        })
    }
}

fn any_counter(name: Option<&str>) -> Lowered<Option<crate::rules::CounterKind>> {
    match name {
        Some("Any" | "ANY") => Ok(None),
        name => counter_kind(name.unwrap_or_default()).map(Some),
    }
}

impl Lower<'_> {
    /// `G`, `Any`, `Combo R G`, `G U`, ...
    fn produced_kinds(self, text: &str) -> Lowered<Kinds> {
        let bad = || "value Mana Produced".to_owned();
        if let Some(special) = text.strip_prefix("Special ") {
            let (name, of) = special.split_once('_').unwrap_or((special, ""));
            return Ok(match name {
                "EachColorAmong" => Kinds::ColorsOf(match of.strip_prefix("Valid ") {
                    Some(f) => Valid::Cards(Zone::Battlefield, self.filter(f)?),
                    None => Valid::Defined(self.defined(of)?),
                }),
                "EnchantedManaCost" => Kinds::Symbols { of: self.defined("Enchanted")?, generic: true },
                "EachColoredManaSymbol" => Kinds::Symbols { of: self.defined(of)?, generic: false },
                "DoubleManaInPool" => Kinds::Again,
                "LastNotedType" => Kinds::Noted,
                _ => return Err(bad()),
            });
        }
        let words = text.strip_prefix("Combo ").unwrap_or(text);
        if words.split(' ').any(|w| w == "Chosen") {
            let others: Vec<_> = words.split(' ').filter(|w| *w != "Chosen").collect();
            let or = if others.is_empty() { 0 } else { mana_kinds(&others.join(" ")).ok_or_else(bad)? };
            let each = words.len() < text.len();
            // without a choice each time this would be one of each
            return if each || or == 0 { Ok(Kinds::Chosen { or, each }) } else { Err(bad()) };
        }
        let combo = text.strip_prefix("Combo ");
        Ok(match (text, combo) {
            ("Any", _) => Kinds::One(ANY_COLOR),
            (_, Some("Any")) => Kinds::Each(ANY_COLOR),
            (_, Some("ColorIdentity")) => Kinds::Identity,
            (_, Some("AnyDifferent")) => Kinds::Different(ANY_COLOR),
            (_, Some("ColorID")) => Kinds::Marked,
            // colors noted as the card was drafted: there are none without that
            (_, Some("NotedColors")) => Kinds::Each(0),
            (_, Some(list)) => Kinds::Each(mana_kinds(list).ok_or_else(bad)?),
            _ => {
                let kinds = text.split(' ').map(|k| mana_kinds(k).map(|set| set.trailing_zeros() as u8));
                let kinds: Vec<_> = kinds.collect::<Option<_>>().ok_or_else(bad)?;
                if let [one] = kinds[..] { Kinds::One(1 << one) } else { Kinds::Fixed(kinds) }
            }
        })
    }
}

/// A set of kinds of mana given as letters such as `R G C`.
pub(crate) fn mana_kinds(text: &str) -> Option<u8> {
    let letter = |s: &str| {
        let color = Colors::from_name(s).filter(|c| s.len() == 1 && c.count() <= 1)?;
        Some(if color == Colors::NONE { COLORLESS_MANA } else { color.0 })
    };
    text.split(' ').map(letter).try_fold(0, |all, k| Some(all | k?))
}
