//! Keywords that let a card be cast in another way: Java's `AlternativeCost`.

use std::sync::Arc;

use forge_cards::ability::{Ability, AbilityKind};
use forge_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use forge_cards::{ApiType, Keyword};

use crate::lower::{Lower, Lowered, simple};
use crate::rules::{Alt, AltCast, CardRules, Cost, Effect, Event, Face, Op, Prop, Trigger, Zone};

/// How the cost of a keyword combines with what the spell costs anyway.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pays {
    /// Java: `copyWithDefinedCost`.
    Only,
    /// Instead of the mana cost. Java: `copyWithManaCostReplaced`.
    WithExtras,
}

/// Reads a keyword, or says `false` if it is not one of these.
pub(crate) fn keyword(l: Lower<'_>, k: &KeywordLine, rules: &mut CardRules) -> Lowered<bool> {
    let Some(keyword) = k.keyword else { return Ok(false) };
    let (alt, pays, from, face) = match keyword {
        Keyword::Flashback => (Alt::Flashback, Pays::WithExtras, Zone::Graveyard, None),
        Keyword::Escape => (Alt::Escape, Pays::WithExtras, Zone::Graveyard, None),
        Keyword::Evoke => (Alt::Evoke, Pays::WithExtras, Zone::Hand, None),
        Keyword::Disturb => (Alt::Disturb, Pays::Only, Zone::Graveyard, Some(Face::Backside)),
        Keyword::Overload => (Alt::Overload, Pays::Only, Zone::Hand, None),
        _ => return Ok(false),
    };
    let cost = match (&k.args, k.details.split_once(':')) {
        (KeywordArgs::Cost(KeywordCost::Paid(c)), None) => c,
        _ => return Err(format!("keyword {keyword} with parameters")),
    };
    let instead = if alt == Alt::Overload { Some(overload(l)?) } else { None };
    rules.ways.push(Arc::new(AltCast {
        alt,
        cost: l.cost(cost)?,
        extras: pays == Pays::WithExtras,
        from,
        face,
        instead,
    }));
    if alt == Alt::Evoke {
        rules.triggers.push(Arc::new(Trigger {
            event: Event::ZoneChange {
                from: None,
                to: Some(vec![Zone::Battlefield]),
                card: l.filter_with("Card.Self", Prop::CastFor(Alt::Evoke))?,
            },
            effect: simple(Op::SacrificeSource),
            optional: false,
            conditions: Vec::new(),
            per_turn: None,
            text: "Evoke".to_owned(),
        }));
    }
    Ok(true)
}

/// The spell with every possible target instead of the chosen one.
fn overload(l: Lower<'_>) -> Lowered<Arc<Effect>> {
    let spell = l.script().abilities.iter().find(|a| a.kind == AbilityKind::Spell);
    let spell = spell.ok_or("keyword Overload without a spell")?;
    let Some(valid) = spell.params.get("ValidTgts") else { return Err("keyword Overload without targets".to_owned()) };
    let zone = match spell.params.get("TgtZone") {
        None => "",
        Some(_) => return Err("keyword Overload outside the battlefield".to_owned()),
    };
    if spell.api == ApiType::Counter || spell.params.contains("TargetType") {
        return Err("keyword Overload of spells".to_owned());
    }
    let everything = format!("Valid{zone} {valid}");
    let mut params = spell.params.clone();
    for key in ["ValidTgts", "TgtPrompt", "TargetMin", "TargetMax"] {
        params.remove(key);
    }
    params.set("Defined", &everything);
    l.effect(&Ability { params, targets: None, kind: AbilityKind::Sub, ..spell.clone() })
}

/// Both halves one after the other. Java: `AbilityFactory.buildFusedAbility`.
pub(crate) fn fuse(left: &CardRules, right: &CardRules) -> Option<AltCast> {
    let spell = left.spell.as_ref()?.then(right.spell.as_ref()?);
    let mut cost = left.extra_cost.clone();
    let simple = right.extra_cost == Cost::default();
    for mana in [&left.mana_cost, &right.mana_cost].into_iter().flatten() {
        cost.mana.generic += mana.generic;
        cost.mana.symbols.extend(&mana.symbols);
    }
    simple.then_some(AltCast {
        alt: Alt::Fuse,
        cost,
        extras: false,
        from: Zone::Hand,
        face: None,
        instead: Some(spell),
    })
}
