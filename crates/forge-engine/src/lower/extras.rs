//! Keywords about costs. Forge turns each of them into ordinary abilities, triggers and statics in
//! `CardFactoryUtil`; the same lines are read here.

use std::sync::Arc;

use forge_cards::ability::{AbilityKind, SVar, StaticAbility};
use forge_cards::compile::{Face, line};
use forge_cards::cost::Cost as ScriptCost;
use forge_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use forge_cards::{CoreType, Keyword};

use super::{Lower, Lowered, Reader, counter_kind, simple};
use crate::replace::Replacement;
use crate::rules::{Amount, CardRules, Cost, Count, CounterKind, Extra, Kw, More, Op, Spent, Tag};
use forge_cards::types::TypeChange;

impl Lower<'_> {
    /// Reads a line as if the card had it, with these SVars besides its own.
    fn made_up(self, text: &str, svars: &[(&str, &str)], tag: Tag, rules: &mut CardRules) -> Lowered<()> {
        let mut face = Face::clone(self.face);
        for (name, value) in svars {
            face.svars.insert(name, line(value));
        }
        let own = Lower { trigger: None, ..self.with_face(&face) };
        match line(text) {
            SVar::Ability(a) if a.kind == AbilityKind::Activated => {
                let r = Reader::new(a.api.name(), &a.params);
                r.get("Cost");
                let effect = own.effect_from(&a, &r)?;
                let mut ability = own.activated_ability(&a, &r, effect)?;
                ability.tag = tag;
                // Forge shows its own words for these, which nobody compares
                r.finish()?;
                rules.activated.push(Arc::new(ability));
            }
            SVar::Trigger(t) => rules.triggers.push(Arc::new(own.trigger(&t)?)),
            SVar::Static(s) => rules.statics.extend(own.static_ability(&s)?.into_iter().map(Arc::new)),
            other => return Err(format!("keyword line {other:?}")),
        }
        Ok(())
    }

    pub(crate) fn extra(self, text: &str) -> Lowered<Cost> {
        self.cost(&ScriptCost::parse(text).map_err(|e| format!("cost {e}"))?)
    }

    /// Whether this was one of the keywords this file knows.
    pub(crate) fn cost_keyword(self, keyword: Keyword, k: &KeywordLine, rules: &mut CardRules) -> Lowered<bool> {
        use Keyword as K;
        // everything after the keyword, separated by colons
        let mut fields = k.details.split(':');
        let mut field = || fields.next().unwrap_or_default();
        match keyword {
            K::Convoke => rules.pays_with.convoke = true,
            K::Improvise => rules.pays_with.improvise = true,
            K::Delve => rules.pays_with.delve = true,
            K::Assist => rules.pays_with.assist = true,
            K::Sunburst => {
                // another card can give this, so it is only known as it enters what it is
                for (what, kind) in
                    [("Creature.Self", CounterKind::P1P1), ("Card.Self+nonCreature", counter_kind("CHARGE")?)]
                {
                    let colors = Amount::Count(Box::new(Count::SpentToCast(Spent::Colors)));
                    let put = simple(Op::Act(crate::effects::enters_with(vec![kind], colors)));
                    let entering = Replacement::entering(self.filter(what)?, put, Vec::new(), "Sunburst".to_owned());
                    rules.replacements.push(Arc::new(entering));
                }
            }
            K::LevelUp => {
                let text = format!("AB$ PutCounter | Cost$ {} | SorcerySpeed$ True | CounterType$ LEVEL", field());
                self.made_up(&text, &[], Tag::Plain, rules)?;
            }
            K::Kicker => match &k.args {
                KeywordArgs::Cost(KeywordCost::Paid(c)) => rules.optional.push((Extra::Kicker, self.cost(c)?)),
                KeywordArgs::Costs(costs) if costs.len() == 2 => {
                    rules.optional.push((Extra::Kicker, self.cost(&costs[0])?));
                    rules.optional.push((Extra::SecondKicker, self.cost(&costs[1])?));
                }
                _ => return Ok(false),
            },
            K::Multikicker => rules.optional.push((Extra::Multikicker, self.extra(field())?)),
            K::Bargain => {
                rules.optional.push((Extra::Bargain, self.extra("Sac<1/Artifact;Enchantment;Card.token>")?));
            }
            // Java: `CostTeamwork`
            K::Teamwork => {
                let cost = format!("tapXType<Any/Creature.YouCtrl+withTotalPowerGE{}>", field());
                rules.optional.push((Extra::Teamwork, self.extra(&cost)?));
            }
            // paying for these works; copying spells and permanents is up to the effects they use
            K::Replicate | K::Conspire | K::Casualty => {
                let (extra, cost) = match keyword {
                    K::Replicate => (Extra::Replicate, field().to_owned()),
                    K::Conspire => (Extra::Conspire, "tapXType<2/Creature.SharesColorWith>".to_owned()),
                    _ => match field() {
                        "X" => (Extra::CasualtyX, "Sac<1/Creature.powerGEKwCasualty>".to_owned()),
                        n => (Extra::Casualty, format!("Sac<1/Creature.powerGE{n}>")),
                    },
                };
                // the number that was named
                let mut face = Face::clone(self.face);
                let named = line(&format!("Count$Paid{}/Minus.1", Extra::CasualtyX.name()));
                face.svars.insert("KwCasualty", named.clone());
                rules.optional.push((extra, self.with_face(&face).extra(&cost)?));
                let more = field().replace("Casualty", "KwCasualty");
                let more =
                    if keyword == K::Casualty && !more.is_empty() { format!(" | {more}") } else { String::new() };
                let copies = if keyword == K::Replicate { " | Amount$ PaidTimes".to_owned() } else { more };
                let effect =
                    format!("DB$ CopySpellAbility | Defined$ TriggeredSpellAbility | MayChooseTarget$ True{copies}");
                // Java: `CardFactoryUtil`, where casualty says nothing
                let words = match keyword {
                    K::Replicate => " | TriggerDescription$ Copy CARDNAME for each time you paid its replicate cost.",
                    K::Conspire => " | TriggerDescription$ Copy CARDNAME if its conspire cost was paid",
                    _ => "",
                };
                let trigger = format!(
                    "Mode$ SpellCast | ValidCard$ Card.Self | TriggerZones$ Stack | CheckSVar$ PaidTimes \
                     | Execute$ KeywordEffect{words}"
                );
                let paid = format!("Count$Paid{}", extra.name());
                let named = format!("Count$Paid{}/Minus.1", Extra::CasualtyX.name());
                let svars = [("KeywordEffect", &effect[..]), ("PaidTimes", &paid), ("KwCasualty", &named)];
                self.made_up(&trigger, &svars, Tag::Plain, rules)?;
            }
            K::Squad | K::Offspring => {
                let (extra, more) = match keyword {
                    K::Squad => (Extra::Squad, " | NumCopies$ PaidTimes"),
                    _ => (Extra::Offspring, " | SetPower$ 1 | SetToughness$ 1"),
                };
                rules.optional.push((extra, self.extra(field())?));
                let effect = format!("DB$ CopyPermanent | Defined$ TriggeredCardLKICopy{more}");
                let trigger = "Mode$ ChangesZone | Origin$ Any | Destination$ Battlefield | ValidCard$ Card.Self \
                               | CheckSVar$ PaidTimes | Execute$ KeywordEffect";
                let paid = format!("Count$Paid{}", extra.name());
                self.made_up(trigger, &[("KeywordEffect", &effect), ("PaidTimes", &paid)], Tag::Plain, rules)?;
            }
            K::Saddle => {
                let text = format!(
                    "AB$ AlterAttribute | Cost$ tapXType<Any/Creature.Other+withTotalPowerGE{}> | Attributes$ Saddle \
                     | Defined$ Self | SorcerySpeed$ True",
                    field()
                );
                self.made_up(&text, &[], Tag::Saddle, rules)?;
            }
            K::Station => {
                let text = "AB$ PutCounter | Cost$ tapXType<1/Creature.Other> | Defined$ Self | CounterType$ CHARGE \
                            | CounterNum$ StationX | SorcerySpeed$ True";
                self.made_up(text, &[("StationX", "TappedCards$TapPowerValue")], Tag::Station, rules)?;
            }
            K::Reconfigure => {
                rules.kws = rules.kws.with(Kw::Reconfigure);
                let mut change = TypeChange::new(self.types);
                change.remove.core.push(CoreType::Creature);
                rules.no_creature = Some(Arc::new(change));
                // Forge offers both once for each cost
                let costs: Vec<_> = k.details.split(':').collect();
                let attach = "AB$ Attach | FromKeyword$ True | ValidTgts$ Creature.YouCtrl+Other";
                let off = "AB$ Unattach | Defined$ Self | IsPresent$ Card.Self+AttachedTo Creature";
                for text in [attach, off] {
                    for cost in &costs {
                        let text = format!("{text} | Cost$ {cost} | SorcerySpeed$ True");
                        self.made_up(&text, &[], Tag::Plain, rules)?;
                    }
                }
            }
            K::Affinity => {
                let what = match field() {
                    "Affinity" => "Permanent.withAffinity",
                    "Outlaw" => "Permanent.Outlaw",
                    "Historic" => "Permanent.Historic",
                    what => what,
                };
                let join = if what.contains('.') { "+" } else { "." };
                let count = format!("Count$Valid {what}{join}YouCtrl");
                let text =
                    "Mode$ ReduceCost | ValidCard$ Card.Self | Type$ Spell | Amount$ AffinityX | EffectZone$ All";
                self.made_up(text, &[("AffinityX", &count)], Tag::Plain, rules)?;
            }
            K::Undaunted => {
                let text =
                    "Mode$ ReduceCost | ValidCard$ Card.Self | Type$ Spell | Amount$ Undaunted | EffectZone$ All";
                self.made_up(text, &[], Tag::Plain, rules)?;
            }
            K::Strive | K::Escalate => {
                let text = format!(
                    "Mode$ RaiseCost | ValidCard$ Card.Self | Type$ Spell | Amount$ {} | Cost$ {} | EffectZone$ All",
                    keyword.name(),
                    field()
                );
                self.made_up(&text, &[], Tag::Plain, rules)?;
            }
            K::Spree | K::Tiered => {
                let charm = self.face.abilities.iter().find_map(|a| a.params.get("Choices"));
                let mut costs = Vec::new();
                for name in charm.unwrap_or_default().split(',') {
                    let Some(SVar::Ability(a)) = self.face.svars.get(name) else {
                        return Err(format!("sub-ability {name}"));
                    };
                    let text = a.params.get("SpellDescription").unwrap_or(name).to_owned();
                    costs.push((text, self.extra(a.params.get("ModeCost").unwrap_or("0"))?));
                }
                rules.extra_cost.more.push(More::Modes(costs));
            }
            K::Cycling => {
                let text = format!("AB$ Draw | Cost$ {} Discard<1/CARDNAME> | ActivationZone$ Hand", field());
                self.made_up(&text, &[], Tag::Cycling, rules)?;
            }
            K::Typecycling => {
                let (what, cost) = (field().to_owned(), field().to_owned());
                // Java: `KeywordWithCostAndType.getValidType`
                let what = if what == "Affinity" { "Card.withAffinity".to_owned() } else { what };
                let text = format!(
                    "AB$ ChangeZone | Cost$ {cost} Discard<1/CARDNAME> | ActivationZone$ Hand | Origin$ Library \
                     | Destination$ Hand | ChangeType$ {what} | SpellDescription$ Search your library for a {what} \
                     card, reveal it, put it into your hand, then shuffle."
                );
                self.made_up(&text, &[], Tag::Cycling, rules)?;
            }
            K::Transmute => {
                let text = format!(
                    "AB$ ChangeZone | Cost$ {} Discard<1/CARDNAME> | ActivationZone$ Hand | Origin$ Library \
                     | Destination$ Hand | ChangeType$ Card.cmcEQTransmuteX | SorcerySpeed$ True",
                    field()
                );
                self.made_up(&text, &[("TransmuteX", "Count$CardManaCost")], Tag::Plain, rules)?;
            }
            K::Transfigure => {
                let text = format!(
                    "AB$ ChangeZone | Cost$ {} Sac<1/CARDNAME> | Origin$ Library | Destination$ Battlefield \
                     | ChangeType$ Creature.cmcEQTransfigureX | SorcerySpeed$ True",
                    field()
                );
                self.made_up(&text, &[("TransfigureX", "Count$CardManaCost")], Tag::Plain, rules)?;
            }
            K::Outlast => {
                let text = format!(
                    "AB$ PutCounter | Cost$ {} T | Defined$ Self | CounterType$ P1P1 | CounterNum$ 1 | SorcerySpeed$ True",
                    field()
                );
                self.made_up(&text, &[], Tag::Outlast, rules)?;
            }
            K::Reinforce => {
                let (n, cost) = (field().to_owned(), field().to_owned());
                let text = format!(
                    "AB$ PutCounter | CounterType$ P1P1 | ActivationZone$ Hand | ValidTgts$ Creature \
                     | Cost$ {cost} Discard<1/CARDNAME> | CounterNum$ {n}"
                );
                let x = [("X", "Count$xPaid")];
                self.made_up(&text, if n == "X" { &x } else { &[] }, Tag::Plain, rules)?;
            }
            K::Equip => {
                let (cost, valid, what, more) = (field().to_owned(), field().to_owned(), field().to_owned(), field());
                let valid = if valid.is_empty() { "Creature.YouCtrl" } else { &valid };
                let other = more.strip_prefix("AlternateCost$ ").map(str::to_owned);
                let more = if other.is_some() { "" } else { more };
                // what Shredder's Armor has there is not a parameter: it lacks a colon, so Java never sees the limit
                let more = if more.contains('$') { more } else { "" };
                let more = if more.is_empty() { String::new() } else { format!(" | {more}") };
                // a card can have one for creatures and one for something else
                let what = if what.is_empty() { "creature" } else { &what };
                let says = format!("SpellDescription$ Attach to target {what} you control. Equip only as a sorcery.");
                let text = format!(
                    "AB$ Attach | FromKeyword$ True | Cost$ {cost} | ValidTgts$ {valid} | SorcerySpeed$ True{more} \
                     | {says}"
                );
                self.made_up(&text, &[], Tag::Equip, rules)?;
                // Forge offers it once for each cost
                if let Some(cost) = other {
                    let text = format!(
                        "AB$ Attach | FromKeyword$ True | Cost$ {cost} | ValidTgts$ {valid} | SorcerySpeed$ True \
                         | {says}"
                    );
                    self.made_up(&text, &[], Tag::Equip, rules)?;
                }
            }
            K::Fortify => {
                let text = format!(
                    "AB$ Attach | FromKeyword$ True | Cost$ {} | ValidTgts$ Land.YouCtrl | SorcerySpeed$ True \
                     | IsPresent$ Fortification.Self+nonCreature",
                    field()
                );
                self.made_up(&text, &[], Tag::Plain, rules)?;
            }
            K::Echo | K::CumulativeUpkeep => {
                let (name, present) = match keyword {
                    K::Echo => ("Echo", "Card.Self+cameUnderControlSinceLastUpkeep"),
                    _ => ("CumulativeUpkeep", "Card.Self"),
                };
                let effect = format!("DB$ Sacrifice | SacValid$ Self | {name}$ {}", field());
                let text = format!(
                    "Mode$ Phase | Phase$ Upkeep | ValidPlayer$ You | TriggerZones$ Battlefield | IsPresent$ {present} \
                     | Execute$ KeywordEffect | TriggerDescription$ {}",
                    k.raw
                );
                self.made_up(&text, &[("KeywordEffect", &effect)], Tag::Plain, rules)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `S:Mode$ OptionalCost`: something that can be paid while casting this very card.
    pub(crate) fn optional_cost(self, s: &StaticAbility, rules: &mut CardRules) -> Lowered<()> {
        let r = Reader::new("OptionalCost", &s.params);
        r.get("Mode");
        if r.get("ValidCard") != Some("Card.Self")
            || r.get("ValidSA") != Some("Spell")
            || r.get("EffectZone") != Some("All")
            || rules.optional.iter().any(|(e, _)| *e == Extra::Generic)
        {
            return Err("static OptionalCost for other cards".to_owned());
        }
        rules.optional.push((Extra::Generic, self.extra(r.need("Cost")?)?));
        r.finish()
    }

    /// `K:AlternateAdditionalCost:Sac<1/Creature>:3 B`
    pub(crate) fn one_of_costs(self, text: &str, rules: &mut CardRules) -> Lowered<()> {
        for cost in text.split(':') {
            rules.one_of.push((cost.to_owned(), self.extra(cost)?));
        }
        Ok(())
    }
}
