//! Keywords that let a card be cast in another way: Java's `AlternativeCost`.

use std::sync::Arc;

use forge_cards::ability::{Ability, AbilityKind, StaticAbility};
use forge_cards::cost::Cost as ScriptCost;
use forge_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use forge_cards::mana::{ManaCost, ManaSymbol};
use forge_cards::{ApiType, CoreType, Keyword};

use crate::decide::Agent;
use crate::lower::{Lower, Lowered, Reader, activated, simple};
use crate::rules::{
    Activated, Alt, AltCast, Amount, CardRules, Cost, Defined, Effect, Event, Face, Kw, Op, Prop, Special, Trigger,
    Zone,
};
use crate::state::{CardId, Ctx, Game, PlayerId};
use crate::turn::Stop;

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
    let cost = || match (&k.args, k.details.split_once(':')) {
        (KeywordArgs::Cost(KeywordCost::Paid(c)), None) => l.cost(c),
        _ => Err(format!("keyword {keyword} with parameters")),
    };
    let way = |alt, cost, pays, from| AltCast {
        alt,
        cost,
        extras: pays == Pays::WithExtras,
        from,
        face: None,
        instead: None,
        conditions: Vec::new(),
    };
    let way = match keyword {
        Keyword::Flashback => way(Alt::Flashback, cost()?, Pays::WithExtras, Zone::Graveyard),
        Keyword::Escape => way(Alt::Escape, cost()?, Pays::WithExtras, Zone::Graveyard),
        Keyword::Evoke => {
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
            way(Alt::Evoke, cost()?, Pays::WithExtras, Zone::Hand)
        }
        Keyword::Disturb => {
            AltCast { face: Some(Face::Backside), ..way(Alt::Disturb, cost()?, Pays::Only, Zone::Graveyard) }
        }
        Keyword::Overload => {
            AltCast { instead: Some(overload(l)?), ..way(Alt::Overload, cost()?, Pays::Only, Zone::Hand) }
        }
        Keyword::Bestow => AltCast { face: Some(Face::Bestowed), ..way(Alt::Bestow, cost()?, Pays::Only, Zone::Hand) },
        Keyword::Morph | Keyword::Megamorph => {
            let cost = cost()?;
            if cost.mana.symbols.contains(&ManaSymbol::X) {
                return Err(format!("keyword {keyword} with X"));
            }
            rules.turn_up = Some((cost, keyword == Keyword::Megamorph));
            let three = Cost { mana: ManaCost { generic: 3, symbols: Vec::new() }, ..Cost::default() };
            AltCast { face: Some(Face::FaceDown), ..way(Alt::FaceDown, three, Pays::Only, Zone::Hand) }
        }
        Keyword::Foretell => {
            rules.foretell = true;
            way(Alt::Foretold, cost()?, Pays::Only, Zone::Exile)
        }
        Keyword::Plot => {
            rules.plot = Some(cost()?);
            way(Alt::Plotted, Cost::default(), Pays::WithExtras, Zone::Exile)
        }
        Keyword::Dash => way(Alt::Dash, cost()?, Pays::Only, Zone::Hand),
        Keyword::Warp => way(Alt::Warp, cost()?, Pays::Only, Zone::Hand),
        Keyword::Blitz => {
            rules.triggers.push(Arc::new(Trigger {
                event: Event::ZoneChange {
                    from: Some(vec![Zone::Battlefield]),
                    to: Some(vec![Zone::Graveyard]),
                    card: l.filter_with("Card.Self", Prop::CastFor(Alt::Blitz))?,
                },
                effect: simple(Op::Draw { who: Defined::You, amount: Amount::Fixed(1) }),
                optional: false,
                conditions: Vec::new(),
                per_turn: None,
                text: "When this creature dies, draw a card.".to_owned(),
            }));
            way(Alt::Blitz, cost()?, Pays::WithExtras, Zone::Hand)
        }
        Keyword::Unearth => {
            let effect = simple(Op::Act(Arc::new(crate::effects::play::Unearth)));
            let unearth = activated(cost()?, effect, format!("Unearth {}", k.details));
            rules.activated.push(Arc::new(Activated { zone: Zone::Graveyard, sorcery_speed: true, ..unearth }));
            return Ok(true);
        }
        Keyword::Madness => {
            rules.madness = Some(cost()?);
            return Ok(true);
        }
        Keyword::Suspend => {
            let KeywordArgs::AmountAndCost(_, c) = &k.args else {
                return Err("keyword Suspend without cost".to_owned());
            };
            let mut fields = k.details.split(':');
            let counters = l.amount(fields.next().unwrap_or_default())?;
            let cost = l.cost(c)?;
            if fields.count() > 1 || cost.mana.symbols.contains(&ManaSymbol::X) {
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
    let cost = l.cost(&ScriptCost::parse(text).map_err(|_| format!("value AlternativeCost Cost$ {text}"))?)?;
    r.get("StackDescription");
    r.finish()?;
    Ok(AltCast { alt: Alt::AltCost, cost, extras: true, from, face: None, instead: None, conditions })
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
    for key in ["SP", "ValidTgts", "TgtPrompt", "TargetMin", "TargetMax"] {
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
        conditions: Vec::new(),
    })
}

/// The card as an Aura. Java: `Card.animateBestow`.
pub(crate) fn bestowed(front: &CardRules, l: Lower<'_>) -> Lowered<CardRules> {
    let mut types = (*front.types).clone();
    types.core.retain(|t| *t != CoreType::Creature);
    types.subtypes = vec!["Aura".to_owned()];
    let mut rules = CardRules { types: Arc::new(types), face: Face::Bestowed, ways: Vec::new(), ..front.clone() };
    rules.set_enchant(l.filter("Creature")?)?;
    Ok(rules)
}

impl AltCast {
    /// Whether Java has a spell ability for it all the time, which other things can allow to be cast
    /// from elsewhere.
    pub(crate) fn is_spell(&self) -> bool {
        matches!(
            self.alt,
            Alt::AltCost
                | Alt::Bestow
                | Alt::Blitz
                | Alt::Dash
                | Alt::Evoke
                | Alt::FaceDown
                | Alt::Fuse
                | Alt::Overload
        )
    }
}

impl Game {
    /// Whether the card is where it can be cast like this by `p`.
    pub(crate) fn offers(&self, p: PlayerId, id: CardId, alt: &AltCast) -> bool {
        let c = self.card(id);
        let later = c.entered_turn < self.turn;
        c.zone == alt.from
            && c.owner == p
            && match alt.alt {
                Alt::Foretold => c.foretold && later,
                Alt::Plotted => c.plotted && later,
                _ => true,
            }
    }

    fn special_cost(&self, id: CardId, kind: Special) -> Option<Cost> {
        let rules = &self.card(id).whole;
        match kind {
            Special::TurnUp => rules.turn_up.as_ref().map(|(cost, _)| cost.clone()),
            Special::Foretell => {
                let mana = ManaCost { generic: 2, symbols: Vec::new() };
                rules.foretell.then(|| Cost { mana, ..Cost::default() })
            }
            Special::Plot => rules.plot.clone(),
            Special::Suspend => rules.suspend.as_ref().map(|(_, cost)| cost.clone()),
        }
    }

    /// What `p` can do now without using the stack.
    pub(crate) fn specials(&self, p: PlayerId) -> Vec<(CardId, Special)> {
        let down = |id: &&CardId| self.card(**id).face == Face::FaceDown && self.card(**id).controller == p;
        let down = self.battlefield.iter().filter(down).map(|id| (*id, Special::TurnUp));
        let hand = self.player(p).hand.iter();
        let hand = hand.flat_map(|id| [Special::Foretell, Special::Plot, Special::Suspend].map(|kind| (*id, kind)));
        let timely = |id: CardId, kind: Special| match kind {
            // whenever it could be cast
            Special::Suspend => {
                let rules = &self.card(id).rules;
                rules.is(CoreType::Instant) || rules.kws.has(Kw::Flash) || self.sorcery_time(p)
            }
            Special::TurnUp => true,
            Special::Foretell => self.active == p,
            Special::Plot => self.sorcery_time(p),
        };
        let payable = |id: CardId, kind| {
            self.special_cost(id, kind).is_some_and(|cost| self.can_pay(&cost, 0, p, &Ctx { you: p, ..self.ctx(id) }))
        };
        down.chain(hand).filter(|(id, kind)| timely(*id, *kind) && payable(*id, *kind)).collect()
    }

    pub(crate) fn special(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        p: PlayerId,
        id: CardId,
        kind: Special,
    ) -> Result<bool, Stop> {
        let Some(cost) = self.special_cost(id, kind) else { return Ok(false) };
        let ctx = Ctx { you: p, ..self.ctx(id) };
        if !self.pay(io, &cost, 0, p, &ctx)? {
            return Ok(false);
        }
        match kind {
            Special::TurnUp => {
                let counter = self.card(id).whole.turn_up.as_ref().is_some_and(|(_, mega)| *mega);
                self.turn_up(id, counter);
            }
            Special::Suspend => {
                let counters = self.card(id).whole.suspend.clone().map_or(0, |(n, _)| self.amount(&n, &ctx, &[]));
                self.say(|g| format!("{} suspends {}", g.player(p).name, g.name(id)));
                self.suspend(id, counters);
            }
            Special::Foretell | Special::Plot => {
                self.say(|g| format!("{} exiles {} for later ({kind:?})", g.player(p).name, g.name(id)));
                self.move_cards(&[id], Zone::Exile);
                let card = self.card_mut(id);
                (card.foretold, card.plotted) = (kind == Special::Foretell, kind == Special::Plot);
            }
        }
        Ok(true)
    }
}
