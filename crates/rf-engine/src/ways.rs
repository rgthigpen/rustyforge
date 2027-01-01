//! Keywords that let a card be cast in another way: Java's `AlternativeCost`.

use std::sync::Arc;

use rf_cards::ability::{Ability, AbilityKind, StaticAbility};
use rf_cards::cost::Cost as ScriptCost;
use rf_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use rf_cards::mana::{Colors, ManaCost, ManaSymbol};
use rf_cards::{ApiType, CoreType, Keyword};

use crate::cost::{Bill, Of};
use crate::decide::Agent;
use crate::effects::play::{Price, Terms};
use crate::log::Kind;
use crate::lower::{Lower, Lowered, Reader, activated, simple};
use crate::rules::{
    ALL_MODES, Activated, Alt, AltCast, Amount, Base, CardRules, Cmp, Condition, Cost, Count, CounterKind, Defined,
    Effect, Event, Face, Kw, MayPlay, Mummy, Op, Pay, Pays, Permit, Permitted, Phase, Prop, Special, SpendAs, Static,
    Tag, TargetSpec, Trigger, Viewer, What, Zone,
};
use crate::state::{AbilityRef, CardId, Ctx, Game, Moved, PlayerId, Snap};
use crate::statics::{Law, Rule};
use crate::turn::Stop;

/// What filters ask for with `withFlashback` and the like.
pub(crate) const KEYWORDS: &[&str] = &[
    "Affinity",
    "Augment",
    "Awaken",
    "Blitz",
    "Cascade",
    "Cumulative upkeep",
    "Decayed",
    "Disturb",
    "Embalm",
    "Flanking",
    "Flashback",
    "Foretell",
    "Madness",
    "Megamorph",
    "Morph",
    "Mutate",
    "Rampage",
    "Suspend",
    "Unearth",
    "Warp",
];

/// Reads a keyword, or says `false` if it is not one of these.
pub(crate) fn keyword(l: Lower<'_>, k: &KeywordLine, rules: &mut CardRules) -> Lowered<bool> {
    let Some(keyword) = k.keyword else { return Ok(false) };
    // "flashback" alone is for the mana cost
    let own_cost =
        matches!(keyword, Keyword::Flashback | Keyword::Harmonize | Keyword::BeamMeUp) && k.details.is_empty();
    let cost = || match (&k.args, k.details.split_once(':')) {
        _ if own_cost => Ok(Cost::default()),
        (KeywordArgs::Cost(KeywordCost::Paid(c)), None) => l.cost(c),
        // its own mana cost, perhaps less of it. Java: `PlayCost$ ManaCost` and `PlayReduceCost$`
        _ if matches!(keyword, Keyword::Madness | Keyword::Miracle) && k.details.starts_with("ManaCost") => {
            let less = k.details["ManaCost".len()..].strip_prefix(':').map(|n| l.amount(n)).transpose()?;
            Ok(Cost { own_mana: true, less: less.map(|n| (n, None)).into_iter().collect(), ..Cost::default() })
        }
        // as much as it would cost otherwise, but generic
        (_, Some((x, "XAlternative$ Number$ConvertedManaCost"))) if keyword == Keyword::Encore => {
            Ok(Cost { x: Some(Amount::Count(Box::new(Count::SourceManaValue))), ..l.cost(&paid(x, keyword)?)? })
        }
        // Java asks that again before it is paid for (`ValidAfterStack`). It is what decides who is given this, so it
        // is always true then.
        (_, Some((first, "Spell.Legendary+nonColorless"))) if keyword == Keyword::WebSlinging => {
            l.cost(&paid(first, keyword)?)
        }
        // only how to describe it, or a hint for the AI
        (_, Some((first, _))) if matches!(keyword, Keyword::Craft | Keyword::Bestow) => l.cost(&paid(first, keyword)?),
        _ => Err(format!("keyword {keyword} with parameters")),
    };
    let way = |alt, cost, pays, from| AltCast {
        alt,
        cost,
        pays,
        from,
        face: None,
        instead: None,
        with_help: None,
        conditions: Vec::new(),
    };
    let way = match keyword {
        Keyword::Flashback => {
            let mut fields = k.details.splitn(3, ':');
            let (first, params) = (fields.next().unwrap_or_default(), fields.next().unwrap_or_default());
            if params.is_empty() {
                let pays = if own_cost { Pays::Same } else { Pays::WithExtras };
                let cost = if own_cost { Cost::default() } else { l.cost(&paid(first, keyword)?)? };
                way(Alt::Flashback, cost, pays, Zone::Graveyard)
            } else {
                let n = params.strip_prefix("ReduceCost$ ").ok_or("keyword Flashback with parameters")?;
                let mut cost = l.cost(&paid(first, keyword)?)?;
                cost.less.push((l.amount(n)?, None));
                way(Alt::Flashback, cost, Pays::WithExtras, Zone::Graveyard)
            }
        }
        Keyword::BeamMeUp => {
            let back = Cost::default().with(Pay::Return(What::Cards(l.filter("Creature.YouCtrl+canBeBeamedUp")?)), 1);
            let pays = if own_cost { Pays::Same } else { Pays::WithExtras };
            way(Alt::BeamMeUp, cost()?.and(&back), pays, Zone::Graveyard)
        }
        Keyword::Escape => way(Alt::Escape, cost()?, Pays::WithExtras, Zone::Graveyard),
        Keyword::Evoke => {
            rules.triggers.push(Arc::new(Trigger::new(
                Event::ZoneChange {
                    from: None,
                    to: Some(vec![Zone::Battlefield]),
                    card: l.filter_with("Card.Self", Prop::CastFor(Alt::Evoke))?,
                },
                simple(Op::SacrificeSource),
                "Evoke".to_owned(),
            )));
            way(Alt::Evoke, cost()?, Pays::WithExtras, Zone::Hand)
        }
        Keyword::Disturb => {
            AltCast { face: Some(Face::Backside), ..way(Alt::Disturb, cost()?, Pays::Only, Zone::Graveyard) }
        }
        Keyword::Overload => {
            AltCast { instead: Some(overload(l)?), ..way(Alt::Overload, cost()?, Pays::Only, Zone::Hand) }
        }
        Keyword::Bestow => AltCast { face: Some(Face::Bestowed), ..way(Alt::Bestow, cost()?, Pays::Only, Zone::Hand) },
        Keyword::Morph | Keyword::Megamorph | Keyword::Disguise => {
            let mut fields = k.details.split(':');
            let cost = match (fields.next(), fields.next()) {
                // Java: `ReduceCost` of the ability that turns it up
                (Some(first), Some(less)) if keyword == Keyword::Disguise => {
                    let mut cost = l.cost(&paid(first, keyword)?)?;
                    cost.less.push((l.amount(less)?, None));
                    cost
                }
                _ => cost()?,
            };
            rules.turn_up = Some((cost, keyword == Keyword::Megamorph));
            let three = Cost { mana: ManaCost { generic: 3, symbols: Vec::new() }, ..Cost::default() };
            let face = if keyword == Keyword::Disguise { Face::Cloaked } else { Face::FaceDown };
            AltCast { face: Some(face), ..way(Alt::FaceDown, three, Pays::Only, Zone::Hand) }
        }
        // given without a cost, and then it costs two less than its mana cost. Java: `Card.setForetoldCostByEffect`
        Keyword::Foretell if k.details.is_empty() => {
            rules.foretell = true;
            return Ok(true);
        }
        Keyword::Foretell => {
            rules.foretell = true;
            way(Alt::Foretold, cost()?, Pays::Only, Zone::Exile)
        }
        Keyword::Plot => {
            rules.plot = Some(cost()?);
            plotted()
        }
        Keyword::JumpStart | Keyword::Retrace => {
            let (alt, what) =
                if keyword == Keyword::Retrace { (Alt::Retrace, "Land") } else { (Alt::JumpStart, "Card") };
            let discard = Cost::default().with(Pay::Discard(What::Cards(l.filter(what)?)), 1);
            way(alt, discard, Pays::Adds, Zone::Graveyard)
        }
        Keyword::Embalm | Keyword::Eternalize | Keyword::Encore => {
            let kind = match keyword {
                Keyword::Embalm => Mummy::Embalm,
                Keyword::Eternalize => Mummy::Eternalize,
                _ => Mummy::Encore,
            };
            rules.mummy = Some((cost()?, kind));
            return Ok(true);
        }
        Keyword::Ninjutsu => {
            // Java: `CardFactoryUtil.addSpellAbility` makes another one for the command zone
            let price = k.details.strip_suffix(":Commander");
            let cost = l
                .cost(&paid(price.unwrap_or(&k.details), keyword)?)?
                .with(Pay::Return(What::Cards(l.filter("Creature.attacking+unblocked")?)), 1);
            let effect = simple(Op::Act(Arc::new(crate::effects::play::Ninjutsu)));
            let cost_text =
                format!("{} Return<1/Creature.attacking+unblocked/unblocked attacker>", price.unwrap_or(&k.details));
            let ninjutsu = Activated {
                tag: Tag::Ninjutsu,
                cost_text,
                ..activated(cost, effect, format!("Ninjutsu {}", k.details))
            };
            if price.is_some() {
                rules.activated.push(Arc::new(Activated { zone: Zone::Command, ..ninjutsu.clone() }));
            }
            rules.activated.push(Arc::new(Activated { zone: Zone::Hand, ..ninjutsu }));
            return Ok(true);
        }
        Keyword::Sneak => {
            let cost = cost()?.with(Pay::Return(What::Cards(l.filter("Creature.attacking+unblocked")?)), 1);
            way(Alt::Sneak, cost, Pays::WithExtras, Zone::Hand)
        }
        Keyword::Miracle => {
            rules.miracle.push(cost()?);
            return Ok(true);
        }
        Keyword::Buyback | Keyword::Entwine | Keyword::Mayflashcost => {
            let alt = match keyword {
                Keyword::Buyback => Alt::Buyback,
                Keyword::Entwine => Alt::Entwine,
                _ => Alt::MayFlash,
            };
            let instead = if alt == Alt::Entwine { Some(entwined(l)?) } else { None };
            AltCast { instead, ..way(alt, cost()?, Pays::Adds, Zone::Hand) }
        }
        Keyword::Awaken => {
            let KeywordArgs::AmountAndCost(_, c) = &k.args else {
                return Err("keyword Awaken with parameters".to_owned());
            };
            let counters = k.details.split(':').next().unwrap_or_default();
            let spell = rules.spell.clone().or_else(|| l.own_spell()).ok_or("keyword Awaken without a spell")?;
            let awaken = l.effect_of_lines(&format!(
                "SVar:KwEffect:DB$ PutCounter | CounterType$ P1P1 | CounterNum$ {counters} | ValidTgts$ Land.YouCtrl \
                 | SubAbility$ KwAnimate\n\
                 SVar:KwAnimate:DB$ Animate | Defined$ ParentTarget | Power$ 0 | Toughness$ 0 \
                 | Types$ Creature,Elemental | Duration$ Permanent | Keywords$ Haste"
            ))?;
            let cost = l.cost(c)?;
            AltCast { instead: Some(spell.then(&awaken)), ..way(Alt::Awaken, cost, Pays::Only, Zone::Hand) }
        }
        Keyword::Mayflashsac => {
            rules.statics.push(Arc::new(flash_for_a_sacrifice(l)?));
            return Ok(true);
        }
        Keyword::Mutate => {
            let target = TargetSpec {
                filter: l.filter("Creature.sharesOwnerWith+nonHuman")?,
                zones: vec![Zone::Battlefield],
                min: Amount::Fixed(1),
                max: Amount::Fixed(1),
                at_first: None,
                unique: false,
                divide: None,
                chooser: None,
                at_random: false,
                random_number: false,
                radiance: false,
                targeting: None,
                spells: None,
                any_ability: false,
                limits: Vec::new(),
            };
            let mutate =
                Effect { target: Some(target), ..Effect::new(Op::Act(Arc::new(crate::effects::merge::Mutate))) };
            AltCast { instead: Some(Arc::new(mutate)), ..way(Alt::Mutate, cost()?, Pays::Only, Zone::Hand) }
        }
        Keyword::Amplify => {
            let n = k.details.parse().map_err(|_| format!("value Amplify {}", k.details))?;
            rules.enters.push(crate::rules::Enters::Amplify(n));
            return Ok(true);
        }
        Keyword::Ripple => {
            let effect = l.effect_of_lines(&format!(
                "SVar:KwEffect:DB$ PeekAndReveal | PeekAmount$ {} | RememberRevealed$ True | SubAbility$ KwCast\n\
                 SVar:KwCast:DB$ Play | Valid$ Card.IsRemembered+sameName | ValidSA$ Spell | ValidZone$ Library \
                 | WithoutManaCost$ True | Optional$ True | Amount$ All | SubAbility$ KwBottom\n\
                 SVar:KwBottom:DB$ ChangeZoneAll | ChangeType$ Card.IsRemembered | Origin$ Library \
                 | Destination$ Library | LibraryPosition$ -1 | SubAbility$ KwCleanup\n\
                 SVar:KwCleanup:DB$ Cleanup | ClearRemembered$ True",
                k.details
            ))?;
            let text = format!("Ripple {} - {}", k.details, l.script().name);
            // it is put in line by hand
            let event = Event::Phase {
                phases: vec![Phase::Upkeep],
                player: l.filter("You")?,
                second_main: false,
                first_ever: false,
            };
            rules.when_cast.push(Arc::new(Trigger {
                optional: Some(Defined::You),
                zones: None,
                ..Trigger::new(event, effect, text)
            }));
            return Ok(true);
        }
        // added to the spell once that has been read
        Keyword::Epic | Keyword::Paradigm => return Ok(true),
        Keyword::Companion => {
            rules.companion = Some(crate::companion::lower(l, k)?);
            return Ok(true);
        }
        Keyword::Emerge => {
            let (c, what) = k.details.split_once(':').unwrap_or((&k.details, "Creature"));
            let cost = l.cost(&ScriptCost::parse(c).map_err(|_| "keyword Emerge".to_owned())?)?;
            let what = l.filter(&format!("{what}.YouCtrl"))?;
            AltCast { with_help: Some(what), ..way(Alt::Emerge, cost, Pays::Only, Zone::Hand) }
        }
        Keyword::Offering => {
            let what = l.filter(&format!("{}.YouCtrl", k.details))?;
            AltCast { with_help: Some(what), ..way(Alt::Offering, Cost::default(), Pays::Same, Zone::Hand) }
        }
        Keyword::Harmonize => {
            let pays = if own_cost { Pays::Same } else { Pays::WithExtras };
            let creature = l.filter("Creature.YouCtrl")?;
            AltCast { with_help: Some(creature), ..way(Alt::Harmonize, cost()?, pays, Zone::Graveyard) }
        }
        Keyword::Freerunning => way(Alt::Freerunning, cost()?, Pays::Only, Zone::Hand),
        Keyword::Prowl => way(Alt::Prowl, cost()?, Pays::Only, Zone::Hand),
        Keyword::Impending => {
            let KeywordArgs::AmountAndCost(_, c) = &k.args else {
                return Err("keyword Impending with parameters".to_owned());
            };
            l.scripted_keyword(k, rules)?;
            way(Alt::Impending, l.cost(c)?, Pays::Only, Zone::Hand)
        }
        Keyword::Spectacle => way(Alt::Spectacle, cost()?, Pays::Only, Zone::Hand),
        Keyword::Surge => way(Alt::Surge, cost()?, Pays::Only, Zone::Hand),
        // on a land, which is played and not cast
        Keyword::Mayhem if k.details.is_empty() && rules.is(CoreType::Land) => {
            way(Alt::Mayhem, Cost::default(), Pays::Only, Zone::Graveyard)
        }
        Keyword::Mayhem if !k.details.is_empty() => way(Alt::Mayhem, cost()?, Pays::WithExtras, Zone::Graveyard),
        Keyword::WebSlinging => {
            let cost = cost()?.with(Pay::Return(What::Cards(l.filter("Creature.tapped")?)), 1);
            way(Alt::WebSlinging, cost, Pays::WithExtras, Zone::Hand)
        }
        Keyword::MoreThanMeetsTheEye => {
            AltCast { face: Some(Face::Backside), ..way(Alt::MTMtE, cost()?, Pays::Only, Zone::Hand) }
        }
        Keyword::Prototype => {
            let [mana, power, toughness] = k.details.split(':').collect::<Vec<_>>()[..] else {
                return Err("keyword Prototype with parameters".to_owned());
            };
            let mana = ManaCost::parse(mana).map_err(|_| "keyword Prototype".to_owned())?;
            let number = |text: &str| text.parse().map_err(|_| "keyword Prototype".to_owned());
            rules.prototype = Some((mana.clone(), number(power)?, number(toughness)?));
            let cost = Cost { mana, ..Cost::default() };
            AltCast { face: Some(Face::Prototype), ..way(Alt::Prototype, cost, Pays::Only, Zone::Hand) }
        }
        Keyword::Craft => {
            let cost = cost()?;
            if cost.mana.symbols.contains(&ManaSymbol::X) {
                return Err("keyword Craft with X".to_owned());
            }
            let back = simple(Op::Act(Arc::new(crate::effects::set_state::Craft)));
            let craft = activated(cost.with(Pay::exile_source(Zone::Battlefield), 1), back, "Craft".to_owned());
            let told = k.details.split(':').next().unwrap_or_default();
            let cost_text = format!("Exile<1/CARDNAME> {told}");
            rules.activated.push(Arc::new(Activated { sorcery_speed: true, cost_text, ..craft }));
            return Ok(true);
        }
        Keyword::Dash => way(Alt::Dash, cost()?, Pays::Only, Zone::Hand),
        Keyword::Warp => way(Alt::Warp, cost()?, Pays::Only, Zone::Hand),
        Keyword::Blitz => {
            // only for a creature spell, which is what such a card is, or one that costs so much. Java looks at that
            // once it is on the stack
            let (price, only) = k.details.split_once(':').unwrap_or((&k.details, ""));
            // "+wasCastFromYourHand" is what the way is anyway: it is cast from the hand
            let only = only.strip_suffix("+wasCastFromYourHand").unwrap_or(only);
            let least = only.strip_prefix("Spell.Creature").and_then(|rest| match rest {
                "" => Some(0),
                rest => rest.strip_prefix("+cmcGE")?.parse().ok(),
            });
            let cost = if least.is_some() { l.cost(&paid(price, keyword)?)? } else { cost()? };
            rules.triggers.push(Arc::new(Trigger::new(
                Event::ZoneChange {
                    from: Some(vec![Zone::Battlefield]),
                    to: Some(vec![Zone::Graveyard]),
                    card: l.filter_with("Card.Self", Prop::CastFor(Alt::Blitz))?,
                },
                simple(Op::Draw { who: Defined::You, amount: Amount::Fixed(1) }),
                "When this creature dies, draw a card.".to_owned(),
            )));
            let dear = least.filter(|n| *n > 0).map(|n| Condition {
                value: Amount::Count(Box::new(Count::SourceManaValue)),
                cmp: Cmp::Ge,
                to: Amount::Fixed(n),
            });
            AltCast { conditions: dear.into_iter().collect(), ..way(Alt::Blitz, cost, Pays::WithExtras, Zone::Hand) }
        }
        Keyword::Unearth => {
            let effect = simple(Op::Act(Arc::new(crate::effects::play::Unearth)));
            let unearth =
                Activated { tag: Tag::Unearth, ..activated(cost()?, effect, format!("Unearth {}", k.details)) };
            rules.activated.push(Arc::new(Activated { zone: Zone::Graveyard, sorcery_speed: true, ..unearth }));
            return Ok(true);
        }
        Keyword::Scavenge => {
            let target = TargetSpec {
                filter: l.filter("Creature")?,
                zones: vec![Zone::Battlefield],
                min: Amount::Fixed(1),
                max: Amount::Fixed(1),
                at_first: None,
                unique: false,
                limits: Vec::new(),
                divide: None,
                chooser: None,
                at_random: false,
                random_number: false,
                radiance: false,
                targeting: None,
                spells: None,
                any_ability: false,
            };
            let counters = Op::PutCounters {
                what: Defined::Targets,
                kind: CounterKind::P1P1,
                amount: Amount::Count(Box::new(Count::SourcePower)),
            };
            let effect = Arc::new(Effect { target: Some(target), ..Effect::clone(&simple(counters)) });
            let cost = cost()?.with(Pay::exile_source(Zone::Graveyard), 1);
            let scavenge = activated(cost, effect, format!("Scavenge {}", k.details));
            rules.activated.push(Arc::new(Activated { zone: Zone::Graveyard, sorcery_speed: true, ..scavenge }));
            return Ok(true);
        }
        Keyword::Madness => {
            rules.madness = Some(cost()?);
            return Ok(true);
        }
        Keyword::Suspend => {
            rules.has_suspend = true;
            if k.details.is_empty() {
                return Ok(true);
            }
            let KeywordArgs::AmountAndCost(_, c) = &k.args else {
                return Err("keyword Suspend without cost".to_owned());
            };
            let mut fields = k.details.split(':');
            let counters = l.amount(fields.next().unwrap_or_default())?;
            let cost = l.cost(c)?;
            if fields.count() > 1 {
                return Err("keyword Suspend with parameters".to_owned());
            }
            rules.suspend = Some((counters, cost));
            return Ok(true);
        }
        _ => return Ok(false),
    };
    rules.ways.push(Arc::new(way));
    Ok(true)
}

fn paid(text: &str, keyword: Keyword) -> Lowered<ScriptCost> {
    ScriptCost::parse(text).map_err(|_| format!("keyword {keyword} with parameters"))
}

/// Casting a card on a later turn that something else has foretold, for this.
pub(crate) fn foretold(mana: ManaCost) -> AltCast {
    AltCast { alt: Alt::Foretold, cost: Cost { mana, ..Cost::default() }, ..plotted() }
}

/// Casting a plotted card on a later turn.
pub(crate) fn plotted() -> AltCast {
    AltCast {
        alt: Alt::Plotted,
        cost: Cost::default(),
        pays: Pays::WithExtras,
        from: Zone::Exile,
        face: None,
        instead: None,
        with_help: None,
        conditions: Vec::new(),
    }
}

/// A static ability with which a card offers another cost for itself. Java:
/// `StaticAbilityAlternativeCost`.
pub(crate) fn alternative_cost(l: Lower<'_>, s: &StaticAbility) -> Lowered<AltCast> {
    let r = Reader::new("AlternativeCost", &s.params);
    r.get("Mode");
    let own = matches!(
        (r.get("ValidSA"), r.get("ValidCard"), r.get("ValidPlayer")),
        (Some("Spell.Self"), None, None | Some("You")) | (Some("Spell"), Some("Card.Self"), None | Some("You"))
    );
    if !own {
        return Err("static AlternativeCost for other cards".to_owned());
    }
    let from = match r.need("EffectZone")? {
        "All" => Zone::Hand,
        "Graveyard" => Zone::Graveyard,
        z => return Err(r.bad("EffectZone", z)),
    };
    let conditions = l.static_conditions(&r)?;
    let text = r.need("Cost")?;
    let mut cost = l.cost(&ScriptCost::parse(text).map_err(|_| format!("value AlternativeCost Cost$ {text}"))?)?;
    cost.announces = match r.get("Announce") {
        None => false,
        Some("X") => true,
        Some(a) => return Err(r.bad("Announce", a)),
    };
    r.get("StackDescription");
    // read with the rest of the card
    r.get("ManaRestriction");
    r.finish()?;
    Ok(AltCast {
        alt: Alt::AltCost,
        cost,
        pays: Pays::WithExtras,
        from,
        face: None,
        instead: None,
        with_help: None,
        conditions,
    })
}

/// A second spell that the card has. Java: `NonBasicSpell`.
pub(crate) fn cleave(cost: Cost, effect: Arc<Effect>) -> AltCast {
    AltCast {
        alt: Alt::Cleave,
        cost,
        pays: Pays::WithExtras,
        from: Zone::Hand,
        face: None,
        instead: Some(effect),
        with_help: None,
        conditions: Vec::new(),
    }
}

/// Whether a static ability offers another cost only for the card it is on.
pub(crate) fn is_own_cost(s: &StaticAbility) -> bool {
    let ability = s.params.get("ValidSA").is_some_and(|sa| sa.starts_with("Activated"));
    !ability && (s.params.get("ValidSA") == Some("Spell.Self") || s.params.get("ValidCard") == Some("Card.Self"))
}

/// Another cost for spells of other cards, or for abilities.
pub(crate) fn cost_for_others(l: Lower<'_>, r: &Reader<'_>, conditions: Vec<Condition>) -> Lowered<Static> {
    let spells = r.need("ValidSA")?;
    // Highway Reaver gives itself this while it is on the battlefield, and it only works in a graveyard. So it never
    // does anything
    if l.giving > 0 && spells == "Activated.Unearth" && r.get("EffectZone") == Some("Graveyard") {
        r.get("AffectedZone");
        r.get("ValidPlayer");
        r.get("Cost");
        let nothing = Some(crate::rules::Filter(Vec::new()));
        let rule = Rule::CantPutCounter { card: nothing, player: None, kind: None };
        return Ok(Static::Law(Law { rule, conditions, zones: None, ignore: None }));
    }
    if spells.starts_with("Activated") {
        let text = r.need("Cost")?;
        let cost = l.cost(&ScriptCost::parse(text).map_err(|_| format!("value AlternativeCost Cost$ {text}"))?)?;
        r.get("CostDesc");
        let filter = |key: &str| r.get(key).map(|f| l.filter(f)).transpose();
        let rule = Rule::AbilityCost {
            ability: l.sa_filter(spells)?,
            card: filter("ValidCard")?,
            player: filter("ValidPlayer")?,
            cost: Box::new(cost),
        };
        return Ok(Static::Law(Law { rule, conditions, zones: None, ignore: None }));
    }
    let who = match r.get("ValidPlayer") {
        Some("You") => Permitted::You,
        None => Permitted::Anyone,
        Some(_) => return Err("static AlternativeCost for other cards".to_owned()),
    };
    if !spells.starts_with("Spell") {
        return Err("static AlternativeCost for other cards".to_owned());
    }
    if r.get("EffectZone").is_some_and(|z| z != "Battlefield") {
        return Err("param AlternativeCost EffectZone".to_owned());
    }
    let text = r.need("Cost")?;
    let mut cost = l.cost(&ScriptCost::parse(text).map_err(|_| format!("value AlternativeCost Cost$ {text}"))?)?;
    if let Some(x) = r.get("XAlternative") {
        // nobody chooses this X
        if x != "Count$CardManaCost" {
            return Err(r.bad("XAlternative", x));
        }
        cost.x = Some(Amount::Count(Box::new(Count::PlayedManaValue)));
    }
    Ok(Static::MayPlay(Box::new(MayPlay {
        affected: l.filter(r.get("ValidCard").unwrap_or("Card"))?,
        // wherever something else lets it be cast from
        zones: vec![Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Library, Zone::Command],
        active: Some(Zone::Battlefield),
        who,
        untimely: false,
        elsewhere: false,
        conditions,
        limit: None,
        free: false,
        cost: Some(cost),
        raise: None,
        flash: false,
        spend_as: None,
        only: None,
        spell: if spells == "Spell" { None } else { Some(l.filter(spells)?) },
        exile: false,
        look: None,
        instead_of_mana: true,
        itself: false,
    })))
}

/// Who is shown hidden cards.
fn looker(r: &Reader<'_>) -> Lowered<Option<Viewer>> {
    match r.get("MayLookAt") {
        None => Ok(None),
        Some("You" | "True") => Ok(Some(Viewer::You)),
        Some("Player") => Ok(Some(Viewer::Everyone)),
        Some("EffectSourceController") => Ok(Some(Viewer::ControllerOfSource)),
        Some(who) => Err(r.bad("MayLookAt", who)),
    }
}

/// Permission to look at cards that would be hidden.
pub(crate) fn may_look(l: Lower<'_>, r: &Reader<'_>, conditions: Vec<Condition>) -> Lowered<Static> {
    // a plane is in the command zone, as an effect is
    let plane = l.face.types.core.contains(&CoreType::Plane);
    if r.get("EffectZone").is_some_and(|z| z != "Battlefield" && !((l.in_effect || plane) && z == "Command")) {
        return Err("param Continuous EffectZone".to_owned());
    }
    Ok(Static::Look {
        affected: l.filter(r.get("Affected").unwrap_or("Card"))?,
        zones: r
            .get("AffectedZone")
            .unwrap_or("Battlefield")
            .split(',')
            .map(crate::lower::zone)
            .collect::<Lowered<_>>()?,
        to: looker(r)?.unwrap_or(Viewer::You),
        conditions,
    })
}

/// `MayFlashSac`: as if it had flash, but then it only stays until the next cleanup step.
pub(crate) fn flash_for_a_sacrifice(l: Lower<'_>) -> Lowered<Static> {
    Ok(Static::MayPlay(Box::new(MayPlay {
        affected: l.filter("Card.Self")?,
        zones: vec![Zone::Exile, Zone::Graveyard, Zone::Hand, Zone::Library],
        active: None,
        who: Permitted::You,
        untimely: true,
        elsewhere: false,
        conditions: Vec::new(),
        limit: None,
        free: false,
        cost: None,
        raise: None,
        flash: true,
        spend_as: None,
        spell: None,
        only: None,
        exile: false,
        look: None,
        instead_of_mana: false,
        itself: false,
    })))
}

/// Permission to play cards of some kind.
pub(crate) fn may_play(l: Lower<'_>, r: &Reader<'_>, conditions: Vec<Condition>) -> Lowered<Static> {
    let zones = |text: &str| -> Lowered<Vec<Zone>> {
        if text == "All" { crate::lower::zones(text) } else { text.split(',').map(crate::lower::zone).collect() }
    };
    // Java: `StaticAbilityContinuous.getAffectedCards`, which is the card itself then
    let itself = r.get("CharacteristicDefining").is_some();
    let affected_in = match r.get("AffectedZone") {
        None if itself => crate::lower::zones("All")?,
        _ => zones(r.need("AffectedZone")?)?,
    };
    let active = match r.get("EffectZone") {
        _ if itself => None,
        None | Some("Battlefield") => Some(Zone::Battlefield),
        // the card itself is looked at wherever it is
        Some("All") if r.get("Affected").is_some_and(|f| f.contains("Self")) => None,
        // only itself, and just where it can be cast from
        Some(z) if r.get("Affected") == Some("Card.Self") && zones(z)? == affected_in => None,
        Some(z) => Some(crate::lower::zone(z).map_err(|_| r.bad("EffectZone", z))?),
    };
    let who = match r.get("MayPlayPlayer") {
        None => Permitted::You,
        Some("Player") => Permitted::Anyone,
        Some("CardOwner") => Permitted::Owner,
        Some("ActivePlayer" | "Player.Active") => Permitted::Active,
        Some("Exiler") => Permitted::Exiler,
        Some(p) => return Err(r.bad("MayPlayPlayer", p)),
    };
    // whoever may play it may look at it
    let mine = r.peek("MayLookAt") == Some("True") && who == Permitted::Exiler;
    let look = looker(r)?.map(|to| if mine { Viewer::Exiler } else { to });
    r.get("MayPlayText");
    // Java does not look at this in a static ability
    r.get("Duration");
    let cost = |key: &str| -> Lowered<Option<Cost>> {
        let Some(text) = r.get(key) else { return Ok(None) };
        // Java writes the mana value of the card there
        let value = || Amount::Count(Box::new(Count::SpellManaValue));
        match text {
            "ConvertedManaCost" => {
                return Ok(Some(Cost { more: vec![crate::rules::More::Generic(value())], ..Cost::default() }));
            }
            "Waterbend<ConvertedManaCost>" => {
                // as much as that has to be paid, and all of it with help
                let more = vec![crate::rules::More::Generic(value())];
                return Ok(Some(Cost { waterbend: Some(value()), more, ..Cost::default() }));
            }
            _ => {}
        }
        l.cost(&ScriptCost::parse(text).map_err(|_| r.bad(key, text))?).map(Some)
    };
    let number = |n: &str| n.parse().map_err(|_| r.bad("MayPlayLimit", n));
    let exile = match r.get("ReplaceGraveyard") {
        None => false,
        Some("Exile") => true,
        Some(z) => return Err(r.bad("ReplaceGraveyard", z)),
    };
    Ok(Static::MayPlay(Box::new(MayPlay {
        affected: l.filter(if itself { "Card.Self" } else { r.need("Affected")? })?,
        zones: affected_in,
        active,
        who,
        untimely: r.flag("MayPlayNotSorcerySpeed")?,
        elsewhere: !r.flag("MayPlayDontGrantZonePermissions")?,
        conditions,
        limit: r.get("MayPlayLimit").map(number).transpose()?,
        free: r.flag("MayPlayWithoutManaCost")?,
        cost: cost("MayPlayAltManaCost")?,
        raise: cost("RaiseCost")?,
        flash: r.flag("MayPlayWithFlash")?,
        // Java: `CardPlayOption.applyManaConvert`
        spend_as: if r.flag("MayPlayIgnoreType")? {
            r.get("MayPlayIgnoreColor");
            SpendAs::read("AnyType->AnyType")
        } else if r.flag("MayPlayIgnoreColor")? {
            SpendAs::read("AnyType->AnyColor")
        } else if r.flag("MayPlaySnowIgnoreColor")? {
            Some(SpendAs::default().snow_as_any())
        } else {
            None
        },
        spell: r.get("ValidAfterStack").map(|f| l.filter(f)).transpose()?,
        only: match r.get("ValidSA") {
            None | Some("Spell") => None,
            Some("Spell.Mutate") => Some(Alt::Mutate),
            Some("Spell.Bestow") => Some(Alt::Bestow),
            Some("Spell.Blitz") => Some(Alt::Blitz),
            Some("Spell.Sneak") => Some(Alt::Sneak),
            Some("Spell.Warp") => Some(Alt::Warp),
            Some(f) => return Err(r.bad("ValidSA", f)),
        },
        exile,
        look,
        instead_of_mana: false,
        itself: r.peek("Affected") == Some("Card.Self"),
    })))
}

/// The spell with all of its modes.
fn entwined(l: Lower<'_>) -> Lowered<Arc<Effect>> {
    let spell = l.script().abilities.iter().find(|a| a.kind == AbilityKind::Spell && a.api == ApiType::Charm);
    let spell = spell.ok_or("keyword Entwine without modes")?;
    let mut params = spell.params.clone();
    params.remove("SP");
    params.remove("Cost");
    // when it can be cast is read with the spell itself
    params.remove("PlayerTurn");
    params.remove("ActivationPhases");
    let spell = Ability { params, targets: None, kind: AbilityKind::Sub, ..spell.clone() };
    let mut effect = Arc::unwrap_or_clone(l.effect(&spell)?);
    if let Op::Charm { min, max, .. } = &mut effect.op {
        (*min, *max) = (Amount::Fixed(ALL_MODES), Amount::Fixed(ALL_MODES));
    }
    Ok(Arc::new(effect))
}

/// The spell with every possible target instead of the chosen one.
fn overload(l: Lower<'_>) -> Lowered<Arc<Effect>> {
    let spell = l.script().abilities.iter().find(|a| a.kind == AbilityKind::Spell);
    let spell = spell.ok_or("keyword Overload without a spell")?;
    let Some(valid) = spell.params.get("ValidTgts") else { return Err("keyword Overload without targets".to_owned()) };
    let zone = match (spell.params.get("TgtZone"), spell.params.get("Origin")) {
        // where the cards are moved from is also where they are targeted
        (None, Some(origin)) if spell.api == ApiType::ChangeZone && origin != "Battlefield" => origin,
        (None, _) => "",
        (Some(_), _) => return Err("keyword Overload outside the battlefield".to_owned()),
    };
    let of_spells = spell.params.get("TargetType");
    if spell.api == ApiType::Counter && of_spells != Some("Spell")
        || spell.api != ApiType::Counter && of_spells.is_some()
    {
        return Err("keyword Overload of spells".to_owned());
    }
    let players =
        l.filter(valid)?.0.iter().any(|a| matches!(a.base, Base::Player | Base::You | Base::Opponent | Base::Any));
    let everything = if players { valid.to_owned() } else { format!("Valid{zone} {valid}") };
    let mut params = spell.params.clone();
    for key in ["SP", "ValidTgts", "TgtPrompt", "TargetMin", "TargetMax"] {
        params.remove(key);
    }
    if of_spells.is_some() {
        params.remove("TargetType");
        params.set("Defined", &format!("ValidStack {}", valid.replace("Card", "Spell")));
    } else {
        params.set("Defined", &everything);
    }
    l.effect(&Ability { params, targets: None, kind: AbilityKind::Sub, ..spell.clone() })
}

/// Both halves one after the other. Java: `AbilityFactory.buildFusedAbility`.
pub(crate) fn fuse(left: &CardRules, right: &CardRules) -> Option<AltCast> {
    let spell = left.spell.as_ref()?.then(right.spell.as_ref()?);
    let mut cost = left.extra_cost.clone();
    let simple = right.extra_cost == Cost::default();
    for mana in [&left.mana_cost, &right.mana_cost].into_iter().flatten() {
        cost.add(&Cost { mana: mana.clone(), ..Cost::default() }, true);
    }
    simple.then_some(AltCast {
        alt: Alt::Fuse,
        cost,
        pays: Pays::Only,
        from: Zone::Hand,
        face: None,
        with_help: None,
        instead: Some(spell),
        conditions: [&left.cast_only[..], &right.cast_only].concat(),
    })
}

/// Exiles the card from the graveyard for tokens that are copies of it. Java: `Embalm`, `Eternalize` and
/// `Encore` in `CardFactoryUtil.addSpellAbility`.
pub(crate) fn mummy(card: &CardRules, cost: Cost, kind: Mummy) -> Activated {
    let effect = if kind == Mummy::Encore {
        Op::Act(Arc::new(crate::effects::play::Encore(Arc::new(card.clone()))))
    } else {
        let mut types = (*card.types).clone();
        if !types.has_subtype("Zombie") {
            types.subtypes.push("Zombie".to_owned());
        }
        let eternal = kind == Mummy::Eternalize;
        let (power, toughness) = if eternal { (4, 4) } else { (card.power, card.toughness) };
        let colors = if eternal { Colors::BLACK } else { Colors::WHITE };
        let mut token = CardRules {
            mana_cost: None,
            colors,
            types: Arc::new(types),
            power,
            toughness,
            embalmed: kind == Mummy::Embalm,
            ..card.clone()
        };
        // Java: `CopyPermanentEffect` adds the colour, the type and the size as changes of the token, which hold for
        // whatever it turns into (Skyclave Aerialist with Naktamun, seed 97200, game 343)
        for face in &mut token.faces {
            let face = Arc::make_mut(face);
            let mut types = (*face.types).clone();
            if !types.has_subtype("Zombie") {
                types.subtypes.push("Zombie".to_owned());
            }
            face.types = Arc::new(types);
            face.colors = colors;
            if eternal && face.types.is(CoreType::Creature) {
                (face.power, face.toughness) = (power, toughness);
            }
        }
        crate::effects::tokens::one(token)
    };
    // what Forge calls the cost of the ability: the mana cost that the keyword names, and then the exile
    let mana = match (&card.mana_cost, cost.own_mana) {
        (Some(own), true) => own.to_string(),
        _ => cost.mana.to_string(),
    };
    let cost_text = format!("{mana} ExileFromGrave<1/CARDNAME>");
    let cost = cost.with(Pay::exile_source(Zone::Graveyard), 1);
    let ability = Activated { cost_text, ..activated(cost, simple(effect), format!("{kind:?}")) };
    let tag = match kind {
        Mummy::Eternalize => Tag::Eternalize,
        Mummy::Embalm => Tag::Embalm,
        Mummy::Encore => Tag::Plain,
    };
    Activated { zone: Zone::Graveyard, sorcery_speed: true, tag, ..ability }
}

/// The card with the numbers and colours of its prototype. Java: `CardFactory.getCloneStates`.
pub(crate) fn prototype(front: &CardRules, (mana, power, toughness): &(ManaCost, i32, i32)) -> CardRules {
    CardRules {
        colors: mana.colors(),
        mana_cost: Some(mana.clone()),
        power: *power,
        toughness: *toughness,
        face: Face::Prototype,
        ways: Vec::new(),
        ..front.clone()
    }
}

/// The card as an Aura. Java: `Card.animateBestow`.
pub(crate) fn bestowed(front: &CardRules, l: Lower<'_>) -> Lowered<CardRules> {
    let mut types = (*front.types).clone();
    types.core.retain(|t| *t != CoreType::Creature);
    types.subtypes = vec!["Aura".to_owned()];
    let mut rules = CardRules { types: Arc::new(types), face: Face::Bestowed, ways: Vec::new(), ..front.clone() };
    rules.set_enchant(l.filter("Creature")?);
    Ok(rules)
}

impl AltCast {
    /// Whether it can be cast for another cost at the same time. Java: only with a spell ability that
    /// has no `AlternativeCost`.
    pub(crate) fn takes_other_cost(&self) -> bool {
        self.is_basic() || self.pays == Pays::Adds || matches!(self.alt, Alt::AltCost | Alt::Cleave | Alt::FaceDown)
    }

    /// Whether it can be cast without paying. Java: `SpellAbility.isBasicSpell`, or a cost on top.
    pub(crate) fn can_be_free(&self) -> bool {
        self.is_basic() || self.pays == Pays::Adds
    }

    fn is_basic(&self) -> bool {
        matches!(self.alt, Alt::Fuse | Alt::Prototype)
    }

    /// Whether Java has a spell ability for it all the time, which other things can allow to be cast
    /// from elsewhere.
    pub(crate) fn is_spell(&self) -> bool {
        let added = self.pays == Pays::Adds && self.from == Zone::Hand;
        added
            || matches!(
                self.alt,
                Alt::AltCost
                    | Alt::Awaken
                    | Alt::Bestow
                    | Alt::Blitz
                    | Alt::Cleave
                    | Alt::Dash
                    // a permission makes its zone any (`GameActionUtil.getMayPlaySpellOptions`): Covert Cutpurse cast
                    // with Osteomancer Adept, recordings `rec-unused2`, game 370
                    | Alt::Disturb
                    | Alt::Emerge
                    | Alt::Evoke
                    | Alt::FaceDown
                    | Alt::Freerunning
                    | Alt::Fuse
                    | Alt::Impending
                    | Alt::MTMtE
                    | Alt::Mutate
                    | Alt::Offering
                    | Alt::Overload
                    | Alt::Prototype
                    | Alt::Prowl
                    | Alt::Sneak
                    | Alt::Spectacle
                    | Alt::Surge
                    | Alt::Warp
                    | Alt::WebSlinging
            )
    }
}

impl Game {
    /// Cards in hidden zones that `p` gets to see because of a static ability.
    pub fn shown_to(&self, p: PlayerId) -> Vec<CardId> {
        let mut out = Vec::new();
        for source in self.static_sources() {
            let controller = self.card(source).controller;
            for s in &self.card(source).rules.statics {
                let (affected, zones, to, conditions) = match &**s {
                    Static::Look { affected, zones, to, conditions } => (affected, zones, *to, conditions),
                    Static::MayPlay(m) => match m.look {
                        Some(to) => (&m.affected, &m.zones, to, &m.conditions),
                        None => continue,
                    },
                    _ => continue,
                };
                let ctx = self.ctx(source);
                let sees = match to {
                    Viewer::You => controller == p,
                    Viewer::Everyone | Viewer::Exiler => true,
                    Viewer::ControllerOfSource => {
                        let from = self.card(source).effect_of.as_ref().map_or(source, |s| s.obj.id);
                        self.card(from).controller == p
                    }
                };
                if sees && self.all_hold(conditions, &ctx) {
                    let found = zones.iter().flat_map(|zone| self.find(*zone, affected, &ctx));
                    let mine = |id: &CardId| to != Viewer::Exiler || self.card(*id).exiled_by == Some(p);
                    out.extend(found.filter(mine));
                }
            }
        }
        let exiled = self.cards_in(Zone::Exile);
        out.extend(exiled.into_iter().filter(|id| self.card(*id).seen_by.contains(&p)));
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The permanents, and the effects in the command zone. Commanders wait there without doing anything.
    pub(crate) fn static_sources(&self) -> impl Iterator<Item = CardId> {
        let command = self.players.iter().flat_map(|p| p.command.iter().copied());
        self.battlefield.iter().copied().chain(command.filter(|id| !self.card(*id).commander))
    }

    /// The static ability behind a permit.
    pub fn may_play(&self, permit: Option<Permit>) -> Option<MayPlay> {
        let Some(Permit::Static(id, i)) = permit else { return None };
        match &**self.card(id).rules.statics.get(i)? {
            Static::MayPlay(m) => Some((**m).clone()),
            _ => None,
        }
    }

    /// How a permit changes the casting of a spell.
    pub(crate) fn permit_terms(&self, p: PlayerId, permit: Option<Permit>) -> Option<Terms> {
        let m = self.may_play(permit)?;
        let price = match m.cost {
            _ if m.free => Price::Free,
            Some(cost) => Price::Instead(Box::new(cost)),
            None => Price::Usual,
        };
        let by = if let Some(Permit::Static(id, _)) = permit { Some((id, p)) } else { None };
        Some(Terms { price, alt: None, exile: m.exile, by, raise: m.raise, spend_as: m.spend_as, less: None })
    }

    /// Every static ability that lets `p` play this card, looking like this, from where it is.
    /// `allowed` says whether something else already lets it be played from there.
    pub(crate) fn permits(&self, p: PlayerId, card: &Arc<Snap>, allowed: bool) -> Vec<Permit> {
        let mut out = Vec::new();
        let own = (card.zone != Zone::Battlefield).then_some(card.obj.id);
        let permits = |id: &CardId| self.card(*id).rules.statics.iter().any(|s| matches!(&**s, Static::MayPlay(_)));
        let sources = self.kept_sources(0, || self.static_sources().filter(permits).collect());
        for source in sources.iter().copied().chain(own) {
            let s = self.card(source);
            for (i, static_) in s.rules.statics.iter().enumerate() {
                let Static::MayPlay(m) = &**static_ else { continue };
                // Java: `StaticAbilityContinuous`, which gives a card that lets its owner play it to somebody else
                let borrowed = m.itself && source == card.obj.id && self.trance(p) && card.zone == Zone::Graveyard;
                let whom = borrowed
                    || match m.who {
                        Permitted::You => s.controller == p,
                        Permitted::Anyone => true,
                        Permitted::Owner => card.owner == p,
                        Permitted::Active => self.active == p,
                        Permitted::Exiler => self.card(card.obj.id).exiled_by == Some(p),
                    };
                if !whom {
                    continue;
                }
                let ctx = self.ctx(source);
                if m.active.is_none_or(|z| s.zone == z)
                    && !(m.untimely && self.sorcery_time(p))
                    && m.zones.contains(&card.zone)
                    && m.limit.is_none_or(|n| self.uses(source, AbilityRef::fixed(&s.rules, i)) < n)
                    && self.all_hold(&m.conditions, &ctx)
                    && (self.matches(&m.affected, card, &ctx)
                        || self.matches_in_any_graveyard(m, s.controller, card, &ctx))
                {
                    out.push((Permit::Static(source, i), m.elsewhere));
                }
            }
        }
        // those that only change the cost need another one for the zone
        let allowed =
            allowed || card.zone == Zone::Hand && card.owner == p || out.iter().any(|(_, elsewhere)| *elsewhere);
        out.into_iter().filter(|(_, elsewhere)| *elsewhere || allowed).map(|(permit, _)| permit).collect()
    }

    /// Whether `p` plays lands and casts spells from every graveyard as though it were their own.
    pub(crate) fn trance(&self, p: PlayerId) -> bool {
        self.player(p).kws.has(Kw::ShamansTrance)
    }

    /// Whether what a permission says about cards of its controller, such as `Land.YouOwn`, is true of a card in the
    /// graveyard of somebody else, for a controller with Shaman's Trance. Java: `StaticAbilityContinuous.getAffectedCards`
    /// leaves out `YouOwn` and `YouCtrl` there.
    fn matches_in_any_graveyard(&self, m: &MayPlay, you: PlayerId, card: &Arc<Snap>, ctx: &Ctx) -> bool {
        card.zone == Zone::Graveyard
            && card.owner != you
            && self.trance(you)
            && self.matches(&m.affected, card, &Ctx { you: card.owner, ..ctx.clone() })
    }

    /// Uses up a permission that has a limit.
    pub(crate) fn use_permit(&mut self, permit: Option<Permit>) {
        if let Some(Permit::Static(id, i)) = permit {
            let rules = Arc::clone(&self.card(id).rules);
            if i < rules.statics.len() {
                crate::seen::worked(&*rules.statics[i]);
                self.count_use(id, AbilityRef::fixed(&rules, i));
            }
        }
    }

    /// Whether the card is where it can be cast like this by `p`.
    pub(crate) fn offers(&self, p: PlayerId, id: CardId, alt: &AltCast) -> bool {
        let c = self.card(id);
        let later = c.entered_turn < self.turn;
        c.zone == alt.from
            // Java: `SpellAbilityRestriction.checkZoneRestrictions`
            && (c.owner == p || c.zone == Zone::Graveyard && self.trance(p))
            && match alt.alt {
                Alt::Foretold => c.foretold && later,
                Alt::Plotted => c.plotted && later,
                Alt::Mayhem => c.how == Some(Moved::Discarded) && !later,
                _ => self.is_time_for(p, id, alt.alt),
            }
    }

    /// Whether a spell can be cast in this way now, wherever it is cast from.
    pub(crate) fn is_time_for(&self, p: PlayerId, id: CardId, alt: Alt) -> bool {
        let hits = || self.hit_players.iter().filter(|s| s.controller == p);
        match alt {
            Alt::Sneak => self.phase == Phase::DeclareBlockers,
            Alt::Prowl => {
                let card = self.snap(id);
                hits().any(|s| crate::chars::same_creature_type(s, &card))
            }
            // commanders count too, but there are none yet
            Alt::Freerunning => hits().any(|s| s.types().has_subtype("Assassin")),
            Alt::Surge => self.casts.contains(&p),
            Alt::Spectacle => self.opponents(p).iter().any(|o| self.player(*o).life_lost > 0),
            _ => true,
        }
    }

    fn special_cost(&self, p: PlayerId, id: CardId, kind: Special) -> Option<Cost> {
        let rules = &self.card(id).whole;
        match kind {
            // Java: `CardState.getNonManaAbilities` of the front, which can have lost them
            Special::TurnUp => {
                let front = self.as_face(id, Face::Original);
                let (cost, _) = front.rules.turn_up.as_ref()?;
                if !cost.own_mana {
                    return Some(cost.clone());
                }
                // the mana cost of what is under it
                let mana = Cost { mana: front.rules.mana_cost.clone()?, ..Cost::default() };
                Some(Cost { own_mana: false, ..cost.clone() }.and(&mana))
            }
            Special::Unmanifest => {
                let mana = rules.mana_cost.clone().filter(|_| self.card(id).manifested && rules.is(CoreType::Creature));
                mana.map(|mana| Cost { mana, ..Cost::default() })
            }
            Special::Foretell => {
                let mana = ManaCost { generic: 2, symbols: Vec::new() };
                self.card(id).rules.foretell.then(|| Cost { mana, ..Cost::default() })
            }
            Special::Plot => self.card(id).rules.plot.clone(),
            Special::Companion => {
                let mana = ManaCost { generic: 3, symbols: Vec::new() };
                (self.card(id).companion && self.card(id).zone == Zone::Command)
                    .then(|| Cost { mana, ..Cost::default() })
            }
            Special::UnlockLeft | Special::UnlockRight => {
                let door = if kind == Special::UnlockLeft { Face::LeftSplit } else { Face::RightSplit };
                let half = self.card(id).original().face(door).filter(|_| self.is_locked(id, door))?;
                half.mana_cost.clone().map(|mana| Cost { mana, ..Cost::default() })
            }
            Special::Suspend => self.card(id).rules.suspend.as_ref().map(|(_, cost)| cost.clone()),
            Special::Ignore => self.cost_to_ignore(id, p).cloned(),
        }
    }

    pub(crate) fn is_locked(&self, id: CardId, door: Face) -> bool {
        let face = self.card(id).face;
        self.card(id).original().types.has_subtype("Room") && face != Face::Original && face != door
    }

    /// Java: `Card.unlockRoom`.
    pub(crate) fn unlock(&mut self, id: CardId, p: PlayerId, door: Face) {
        let open = if self.card(id).face == Face::EmptyRoom { door } else { Face::Original };
        self.show_face(id, open);
        self.refresh();
        self.unlocked_event(id, p, door);
    }

    /// Java: `Card.lockRoom`.
    pub(crate) fn lock(&mut self, id: CardId, door: Face) {
        let left = match (self.card(id).face, door) {
            (Face::Original, Face::LeftSplit) => Face::RightSplit,
            (Face::Original, _) => Face::LeftSplit,
            _ => Face::EmptyRoom,
        };
        self.show_face(id, left);
        self.refresh();
        self.note(Kind::Other, |s| s.t("A door of ").card(id).t(" is locked"));
    }

    /// What `p` can do now without using the stack.
    pub(crate) fn specials(&self, p: PlayerId) -> Vec<(CardId, Special)> {
        let down = |id: &&CardId| self.card(**id).face.is_down() && self.card(**id).controller == p;
        let down =
            self.battlefield.iter().filter(down).flat_map(|id| [(*id, Special::TurnUp), (*id, Special::Unmanifest)]);
        let rooms = self.battlefield.iter().filter(|id| self.card(**id).controller == p);
        let rooms = rooms.flat_map(|id| [(*id, Special::UnlockLeft), (*id, Special::UnlockRight)]);
        let curses = self.battlefield.iter().filter(|id| self.cost_to_ignore(**id, p).is_some());
        let curses = curses.map(|id| (*id, Special::Ignore));
        // Java: `StaticAbilityPlotZone`, whatever zone that is, and it is always this one
        let top = self.player(p).library.first().filter(|id| self.can_plot_there(**id));
        let hand = self.player(p).hand.iter().chain(top);
        let hand = hand.flat_map(|id| [Special::Foretell, Special::Plot, Special::Suspend].map(|kind| (*id, kind)));
        let companion = self.player(p).command.iter().filter(|id| self.card(**id).companion);
        let companion = companion.map(|id| (*id, Special::Companion));
        let timely = |id: CardId, kind: Special| match kind {
            // whenever it could be cast
            Special::Suspend => {
                let rules = &self.card(id).rules;
                let now = rules.is(CoreType::Instant) || rules.kws.has(Kw::Flash) || self.sorcery_time(p);
                now && !self.split_second() && !self.cant_cast(p, &self.snap(id), self.sorcery_time(p))
            }
            Special::TurnUp | Special::Unmanifest => self.can_turn_up(id),
            Special::Foretell => self.active == p || self.can_foretell_any_turn(p, id),
            Special::Ignore => true,
            Special::Plot | Special::UnlockLeft | Special::UnlockRight | Special::Companion => self.sorcery_time(p),
        };
        let payable = |id: CardId, kind| {
            let ctx = Ctx { you: p, ..self.ctx(id) };
            let bill = Bill { ctx: &ctx, payer: p, of: Of::Special(kind), steps: None };
            let cost = self.special_cost(p, id, kind);
            let cost = cost.as_ref().and_then(|c| self.full_cost(id, c));
            cost.is_some_and(|cost| self.can_pay(&cost, &bill))
        };
        down.chain(rooms)
            .chain(curses)
            .chain(hand)
            .chain(companion)
            .filter(|(id, kind)| timely(*id, *kind) && payable(*id, *kind))
            .collect()
    }

    pub(crate) fn special(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        p: PlayerId,
        id: CardId,
        kind: Special,
    ) -> Result<bool, Stop> {
        let cost = self.special_cost(p, id, kind);
        let Some(cost) = cost.and_then(|c| self.full_cost(id, &c).map(|c| c.into_owned())) else { return Ok(false) };
        let mut ctx = Ctx { you: p, ..self.ctx(id) };
        ctx.x = self.choose_x(io, p, &cost, Of::Special(kind), &ctx)?;
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Special(kind), steps: Some(&[]) };
        if self.pay(io, &cost, &bill, None)?.is_none() {
            return Ok(false);
        }
        if matches!(kind, Special::TurnUp) {
            // what it does when it is turned up can ask for that
            self.card_mut(id).x_paid = ctx.x;
        }
        match kind {
            Special::Unmanifest => {
                self.turn_up(io, id, p, false)?;
            }
            Special::Ignore => {
                match self.card(id).attached_to {
                    Some(host) => self.ignoring.push((self.obj(id), self.obj(host))),
                    None => self.ignoring_players.push((self.obj(id), p)),
                }
                self.note(Kind::Other, |s| s.player(p).verb("ignores").t(" ").card(id).t(" this turn"));
            }
            Special::UnlockLeft => self.unlock(id, p, Face::LeftSplit),
            Special::UnlockRight => self.unlock(id, p, Face::RightSplit),
            Special::Companion => {
                self.note(Kind::Zone, |s| s.player(p).verb("takes").t(" ").real(id).t(" into ").their(p).t(" hand"));
                self.move_cards(io, &[id], Zone::Hand)?;
            }
            Special::TurnUp => {
                let counter = self.card(id).whole.turn_up.as_ref().is_some_and(|(_, mega)| *mega);
                self.turn_up(io, id, p, counter)?;
            }
            Special::Suspend => {
                let counters = self.card(id).whole.suspend.clone().map_or(0, |(n, _)| self.amount(&n, &ctx, &[]));
                self.note(Kind::Other, |s| s.player(p).verb("suspends").t(" ").real(id));
                self.suspend(io, id, counters)?;
            }
            Special::Foretell | Special::Plot => {
                // nobody else sees what was foretold
                let plot = kind == Special::Plot;
                self.note(Kind::Zone, |s| {
                    if plot {
                        return s.player(p).verb("plots").t(" ").real(id);
                    }
                    let said = s.player(p).verb("foretells").t(" a card");
                    said.own(vec![p]).player(p).verb("foretells").t(" ").real(id)
                });
                let own = self.card(id).rules.ways.iter().any(|w| w.alt == Alt::Foretold);
                self.move_cards(io, &[id], Zone::Exile)?;
                self.card_mut(id).foretold = kind == Special::Foretell;
                if kind == Special::Foretell {
                    self.foretell_it(self.obj(id), !own);
                    self.player_event(rf_cards::TriggerType::Foretell, p, 0, None);
                }
                if kind == Special::Plot {
                    self.make_plotted(id);
                }
                if kind == Special::Foretell {
                    // "the number of turns you've begun since it was foretold" (Lupine Harbingers) is noted for the card
                    // as it is foretold. Java's note is made after the card is face down, which `Card.getName` has no name
                    // for, so that it is never found again
                    let (name, turns) = (self.card(id).whole.name.clone(), self.player(p).turns);
                    let noted = &mut self.player_mut(p).noted_numbers;
                    noted.retain(|(have, _)| *have != name);
                    noted.push((name, turns));
                    self.player_mut(p).foretold += 1;
                    // nothing that counts cards in exile knows what it is
                    self.show_face(id, Face::FaceDown);
                    self.card_mut(id).seen_by.push(p);
                    self.only_known_to(p, id);
                }
            }
        }
        Ok(true)
    }
}
