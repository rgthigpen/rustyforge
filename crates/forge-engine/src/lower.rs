//! Translates loaded scripts into [`crate::rules`].
//!
//! Every parameter has to be read by something here. One that is left over means the engine
//! would ignore part of the card, so the card is rejected and the parameter named.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use forge_cards::ability::{Ability, AbilityKind, SVar, StaticAbility};
use forge_cards::compile::{Card, Face};
use forge_cards::cost::{Cost as ScriptCost, CostKind};
use forge_cards::expr::{Amount as ScriptAmount, Expr};
use forge_cards::filter::{Alternative as ScriptAlternative, Filter as ScriptFilter};
use forge_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use forge_cards::mana::{Colors, ManaSymbol};
use forge_cards::params::Params;
use forge_cards::script::Layout;
use forge_cards::types::TypeLists;
use forge_cards::{ApiType, CoreType, Keyword, ReplacementType, StaticMode, Supertype, TriggerType};

use crate::replace::{Occasion, Replacement};
use crate::rules::{
    ANY_COLOR, Activated, Affected, Alternative, Amount, Base, COLORLESS_MANA, CardRules, Cmp, Condition, Cost, Count,
    CounterKind, Defined, DiscardMode, Duration, Effect, Event, Filter, Kw, KwSet, MathOp, Modifiers, Op, Phase,
    Produced, Prop, Static, TargetSpec, Trigger, Unless, Whose, Zone,
};
use crate::statics::{Law, Rule};

/// Why a card cannot be used yet, as `kind detail`.
pub type Missing = String;
pub(crate) type Lowered<T> = Result<T, Missing>;

/// Finds the rules of a token script by name.
pub type Tokens<'a> = &'a dyn Fn(&str) -> Lowered<Arc<CardRules>>;

pub fn lower(card: &Card, types: &TypeLists, tokens: Tokens<'_>) -> Result<CardRules, Vec<Missing>> {
    if card.layout != Layout::Single {
        return Err(vec![format!("layout {:?}", card.layout)]);
    }
    let Some(face) = card.face(0) else { return Err(vec!["layout none".to_owned()]) };
    Lower {
        face,
        types,
        tokens,
        trigger: None,
        replacing: None,
        replaces_self: false,
        in_effect: false,
        recalls: false,
        targeting: false,
    }
    .face()
}

/// SVars that Forge's effects set while they resolve.
const COMPUTED: &[&str] = &[
    "Votes",
    "VoteNum",
    "Wins",
    "Losses",
    "TimesFlipped",
    "PreventedDamage",
    "ShieldAmount",
    "Revealed",
    "Sunburst",
    "CostCountersRemoved",
    "CasualtyPaid",
    "EnergyToPay",
    "ModsThisTurn",
    "CascadeX",
    "StationX",
    "TgtNum",
    "StormCount",
    "SquadAmount",
    "ReplicateAmount",
    "PhySpent",
    "RampageCount",
];

/// Parameters that only matter to people or to Forge's own AI.
fn is_cosmetic(key: &str) -> bool {
    key.contains("Desc")
        || key.starts_with("AI")
        || key.ends_with("Prompt")
        || key.ends_with("Title")
        || matches!(key, "Secondary" | "IsCurse" | "SacMessage" | "Image" | "NonBasicSpell" | "NoReveal" | "Reveal")
}

/// Parameters of one line, remembering which were read.
pub(crate) struct Reader<'a> {
    what: String,
    params: &'a Params,
    read: RefCell<Vec<&'a str>>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(what: impl Into<String>, params: &'a Params) -> Self {
        Self { what: what.into(), params, read: RefCell::default() }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&'a str> {
        let (key, value) = self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?;
        self.read.borrow_mut().push(key);
        Some(value)
    }

    /// A yes or no. Anything else means something this does not know about.
    pub(crate) fn flag(&self, key: &str) -> Lowered<bool> {
        match self.get(key) {
            None => Ok(false),
            Some(v) if v.eq_ignore_ascii_case("True") => Ok(true),
            Some(v) if v.eq_ignore_ascii_case("False") => Ok(false),
            Some(v) => Err(self.bad(key, v)),
        }
    }

    pub(crate) fn need(&self, key: &str) -> Lowered<&'a str> {
        self.get(key).ok_or_else(|| format!("param {} without {key}", self.what))
    }

    pub(crate) fn bad(&self, key: &str, value: &str) -> Missing {
        format!("value {} {key}$ {value}", self.what)
    }

    pub(crate) fn finish(&self) -> Lowered<()> {
        let read = self.read.borrow();
        match self.params.iter().find(|(k, _)| !read.contains(k) && !is_cosmetic(k)) {
            Some((key, _)) => Err(format!("param {} {key}", self.what)),
            None => Ok(()),
        }
    }
}

/// Whom or what an effect applies to. Forge reads the targets if there are any, and `Defined`
/// otherwise. An effect with targets has to use one of these, or the card is rejected.
pub(crate) struct Aim<'r, 'a> {
    lower: Lower<'r>,
    r: &'r Reader<'a>,
    pub targets: bool,
    used: Cell<bool>,
}

impl Aim<'_, '_> {
    /// The targets, or `Defined$`, or else `default`.
    pub fn who(&self, default: &str) -> Lowered<Defined> {
        self.whose()?.map_or_else(|| self.lower.defined(default), Ok)
    }

    /// `Defined$` even if there are targets, as in effects that use `getDefined...OrTargeted`.
    pub fn defined_first(&self, default: &str) -> Lowered<Defined> {
        match self.r.get("Defined") {
            Some(d) if self.targets => {
                self.mark();
                self.lower.defined_with(d, true)
            }
            _ => self.who(default),
        }
    }

    /// The targets or `Defined$`, if there are any.
    pub fn whose(&self) -> Lowered<Option<Defined>> {
        self.mark();
        match (self.targets, self.r.get("Defined")) {
            (true, None) => Ok(Some(Defined::Targets)),
            (true, Some(d)) => Err(format!("param {} Defined$ {d} with targets", self.r.what)),
            (false, d) => d.map(|d| self.lower.defined(d)).transpose(),
        }
    }

    /// Says that the effect deals with its targets in its own way.
    pub fn mark(&self) {
        self.used.set(true);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Lower<'a> {
    pub(crate) face: &'a Face,
    pub(crate) types: &'a TypeLists,
    pub(crate) tokens: Tokens<'a>,
    /// The trigger whose effect is being translated; it decides what `Triggered...` means.
    pub(crate) trigger: Option<TriggerType>,
    /// The event that the effect being translated replaces.
    pub(crate) replacing: Option<ReplacementType>,
    /// Whether that event is always about the card itself.
    pub(crate) replaces_self: bool,
    /// Whether this is about an effect in the command zone and not the card itself.
    pub(crate) in_effect: bool,
    /// Whether this says what can be targeted.
    pub(crate) targeting: bool,
    /// Whether this is what a delayed trigger does.
    pub(crate) recalls: bool,
}

impl<'a> Lower<'a> {
    pub(crate) fn face(self) -> Result<CardRules, Vec<Missing>> {
        let f = self.face;
        let mut missing = Vec::new();
        let mut rules = CardRules {
            name: f.name.clone(),
            mana_cost: f.mana_cost.clone(),
            colors: f.colors,
            types: Arc::new(f.types.clone()),
            power: f.power.as_ref().map_or(0, |s| s.base),
            toughness: f.toughness.as_ref().map_or(0, |s| s.base),
            kws: KwSet::EMPTY,
            spell: None,
            extra_cost: Cost::default(),
            kicker: None,
            activated: Vec::new(),
            triggers: Vec::new(),
            statics: Vec::new(),
            replacements: Vec::new(),
            enchant: None,
            oracle: f.oracle.replace("\\n", "\n"),
        };
        for t in &f.types.core {
            use CoreType as T;
            if !matches!(t, T::Artifact | T::Creature | T::Enchantment | T::Instant | T::Land | T::Sorcery | T::Kindred)
            {
                missing.push(format!("type {t}"));
            }
        }
        // their own decks and rules, which nothing in the script mentions
        missing.extend(
            ["Attraction", "Contraption"].iter().filter(|t| f.types.has_subtype(t)).map(|t| format!("type {t}")),
        );
        if f.mana_cost.as_ref().is_some_and(|m| m.symbols.iter().any(|s| s.is_phyrexian() || s.is_snow())) {
            missing.push("cost phyrexian or snow mana".to_owned());
        }
        if f.mana_cost.as_ref().is_some_and(|m| m.symbols.contains(&ManaSymbol::X)) {
            missing.extend(self.check_x().err());
        }
        if !f.variants.is_empty() {
            missing.push("layout variants".to_owned());
        }
        let mut note = |r: Lowered<()>| missing.extend(r.err());
        for k in &f.keywords {
            note(self.keyword(k, &mut rules));
        }
        for a in &f.abilities {
            note(self.ability(a, &mut rules));
        }
        for t in &f.triggers {
            note(self.trigger(t).map(|t| rules.triggers.push(Arc::new(t))));
        }
        for s in &f.statics {
            note(self.static_ability(s).map(|s| rules.statics.extend(s.into_iter().map(Arc::new))));
        }
        for r in &f.replacements {
            note(self.replacement(r).map(|r| rules.replacements.push(Arc::new(r))));
        }
        self.basic_land_mana(&mut rules);
        if missing.is_empty() { Ok(rules) } else { Err(missing) }
    }

    /// CR 305.6: basic land types come with a mana ability.
    pub(crate) fn basic_land_mana(self, rules: &mut CardRules) {
        let lands = [
            ("Plains", Colors::WHITE),
            ("Island", Colors::BLUE),
            ("Swamp", Colors::BLACK),
            ("Mountain", Colors::RED),
            ("Forest", Colors::GREEN),
        ];
        for (name, color) in lands {
            if rules.types.has_subtype(name) {
                let op = Op::Mana(Produced { kinds: color.0, amount: Amount::Fixed(1) });
                let cost = Cost { tap: true, ..Cost::default() };
                rules.activated.push(Arc::new(activated(cost, simple(op), String::new())));
            }
        }
    }

    // --- amounts and filters ---

    /// A change to power or toughness. Whatever is calculated counts as at least zero, and only
    /// then gets its sign.
    pub(crate) fn change(self, text: &str) -> Lowered<Amount> {
        let (minus, plain) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        Ok(match self.amount(plain)? {
            Amount::Fixed(n) => Amount::Fixed(if minus { -n } else { n }),
            value => {
                let sign = minus.then_some(MathOp::Negate);
                Amount::Math(Box::new(value), std::iter::once(MathOp::NotNegative).chain(sign).collect())
            }
        })
    }

    pub(crate) fn amount(self, text: &str) -> Lowered<Amount> {
        if let Some(rest) = text.strip_prefix('-') {
            return Ok(match self.amount(rest)? {
                Amount::Fixed(n) => Amount::Fixed(-n),
                value => Amount::Math(Box::new(value), vec![MathOp::Negate]),
            });
        }
        let text = text.strip_prefix('+').unwrap_or(text);
        if let Ok(n) = text.parse() {
            return Ok(Amount::Fixed(n));
        }
        if text == "AFLifeLost" {
            return Ok(Amount::Count(Box::new(Count::LifeLostThisWay)));
        }
        // effects write their results to these, whatever the script says
        if COMPUTED.contains(&text) {
            return Err(format!("amount {text}"));
        }
        match self.face.svars.get(text) {
            Some(SVar::Number(n)) => Ok(Amount::Fixed(*n)),
            Some(SVar::Expr(e)) => self.expr(e),
            Some(_) => Err(format!("amount {text}")),
            None => self.expr(&Expr::parse(text).ok_or_else(|| format!("amount {text}"))?),
        }
    }

    pub(crate) fn expr(self, e: &Expr) -> Lowered<Amount> {
        let missing = || format!("count {}", e.head());
        if e.scope.is_some() || e.operators.len() > 1 {
            return Err(missing());
        }
        let count = |c| Ok(Amount::Count(Box::new(c)));
        let value = match e.source.as_str() {
            "SVar" => self.amount(&e.body),
            "Number" => self.amount(&e.body),
            "Count" => {
                if let Some((zone, rest)) = count_zone(&e.body) {
                    match rest.split_once('$') {
                        None => count(Count::Cards(zone, self.filter(rest)?)),
                        Some((f, "GreatestPower" | "GreatestCardPower")) if zone == Zone::Battlefield => {
                            count(Count::GreatestPower(self.filter(f)?))
                        }
                        Some(_) => Err(missing()),
                    }
                } else if let Some(("Kicked", rest)) = e.body.split_once('.') {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    count(Count::Kicked(self.amount(yes)?, self.amount(no)?))
                } else if let Some(("Morbid", rest)) = e.body.split_once('.') {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    count(Count::Morbid(self.amount(yes)?, self.amount(no)?))
                } else if e.body == "CardCounters.ALL" {
                    count(Count::AllSourceCounters)
                } else if let Some(("CardCounters", kind)) = e.body.split_once('.') {
                    count(Count::SourceCounters(counter_kind(kind)?))
                } else {
                    match e.body.as_str() {
                        "xPaid" => count(Count::XPaid),
                        "TriggerRememberAmount" if self.recalls => count(Count::RecalledAmount),
                        "ChosenNumber" if self.in_effect => count(Count::ChosenNumber),
                        "CardPower" => count(Count::SourcePower),
                        "CardToughness" => count(Count::SourceToughness),
                        "YourLifeTotal" => count(Count::Life(Defined::You)),
                        "OppsLifeTotal" | "OppLifeTotal" => count(Count::Life(Defined::Opponents)),
                        "CardsInYourHand" | "InYourHand" => count(Count::CardsInHand(Defined::You)),
                        _ => Err(missing()),
                    }
                }
            }
            "Targeted" => match e.body.as_str() {
                "CardPower" => count(Count::TargetPower),
                "CardToughness" => count(Count::TargetToughness),
                "CardManaCost" => count(Count::TargetManaValue),
                _ => Err(missing()),
            },
            "TriggeredCard" | "TriggeredAttacker" if e.body == "CardPower" => count(Count::TriggerCardPower),
            "TriggerCount" if matches!(e.body.as_str(), "DamageAmount" | "LifeAmount") => count(Count::TriggerAmount),
            "Remembered" if e.body == "Amount" => count(Count::Remembered),
            "ReplaceCount" => match (self.replacing, e.body.as_str()) {
                (Some(ReplacementType::DamageDone), "DamageAmount")
                | (Some(ReplacementType::GainLife), "LifeGained")
                | (Some(ReplacementType::LifeReduced), "Amount")
                | (Some(ReplacementType::AddCounter), "CounterNum")
                | (Some(ReplacementType::CreateToken), "TokenNum") => count(Count::Replaced),
                _ => Err(missing()),
            },
            "TriggerRemembered" if self.recalls => match e.body.as_str() {
                "Amount" => count(Count::Recalled),
                "CardPower" => count(Count::RecalledPower),
                "CardToughness" => count(Count::RecalledToughness),
                "CardManaCost" => count(Count::RecalledManaValue),
                _ => Err(missing()),
            },
            _ => Err(missing()),
        }?;
        match e.operators.first() {
            None => Ok(value),
            Some(op) => Ok(Amount::Math(Box::new(value), vec![self.math(op)?])),
        }
    }

    pub(crate) fn math(self, op: &str) -> Lowered<MathOp> {
        let (name, arg) = op.split_once('.').unwrap_or((op, ""));
        let arg = || self.amount(arg);
        Ok(match name {
            "Plus" => MathOp::Plus(arg()?),
            "Minus" => MathOp::Minus(arg()?),
            "NMinus" => MathOp::From(arg()?),
            "Times" => MathOp::Times(arg()?),
            "Twice" => MathOp::Times(Amount::Fixed(2)),
            "Thrice" => MathOp::Times(Amount::Fixed(3)),
            "HalfUp" => MathOp::HalfUp,
            "HalfDown" => MathOp::HalfDown,
            "Negative" => MathOp::Negate,
            "LimitMax" => MathOp::Max(arg()?),
            _ => return Err(format!("math {name}")),
        })
    }

    /// `GE3`, `EQX`, ...
    pub(crate) fn compare(self, text: &str) -> Lowered<(Cmp, Amount)> {
        let bad = || format!("compare {text}");
        let cmp = match text.get(..2).ok_or_else(bad)? {
            "EQ" => Cmp::Eq,
            "NE" => Cmp::Ne,
            "LT" => Cmp::Lt,
            "LE" => Cmp::Le,
            "GT" => Cmp::Gt,
            "GE" => Cmp::Ge,
            _ => return Err(bad()),
        };
        Ok((cmp, self.amount(&text[2..])?))
    }

    pub(crate) fn filter(self, text: &str) -> Lowered<Filter> {
        let parsed = ScriptFilter::parse(text);
        if parsed.0.is_empty() {
            return Err("filter (empty)".to_owned());
        }
        parsed.0.iter().map(|a| self.alternative(a)).collect::<Lowered<_>>().map(Filter)
    }

    pub(crate) fn alternative(self, a: &ScriptAlternative) -> Lowered<Alternative> {
        let base = match a.base.as_str() {
            "Card" | "card" => Base::Card,
            "Emblem" => Base::Emblem,
            "Permanent" => Base::Permanent,
            "Spell" => Base::Spell,
            "Any" => Base::Any,
            "Player" => Base::Player,
            "You" => Base::You,
            "Opponent" => Base::Opponent,
            name => {
                if let Some(t) = CoreType::ALL.iter().find(|t| t.name() == name) {
                    Base::Core(*t)
                } else if let Some(t) = Supertype::ALL.iter().find(|t| t.name() == name) {
                    Base::Super(*t)
                } else if self.types.contains(name) {
                    Base::Sub(name.to_owned())
                } else {
                    return Err(format!("filter base {name}"));
                }
            }
        };
        let player = matches!(base, Base::Player | Base::You | Base::Opponent);
        let props = a.props.iter().map(|p| {
            let (negated, prop) = if player { (false, self.player_prop(&p.name)?) } else { self.prop(&p.name)? };
            Ok((negated != p.negated, prop))
        });
        Ok(Alternative { negated: a.negated, base, props: props.collect::<Lowered<_>>()? })
    }

    pub(crate) fn prop(self, name: &str) -> Lowered<(bool, Prop)> {
        let yes = |p| Ok((false, p));
        let no = |p| Ok((true, p));
        match name {
            "Self" => return yes(Prop::SelfCard),
            "Other" | "StrictlyOther" => return yes(Prop::Other),
            "YouCtrl" => return yes(Prop::YouControl),
            "YouDontCtrl" | "OppCtrl" => return yes(Prop::YouDontControl),
            "YouOwn" => return yes(Prop::YouOwn),
            "OppOwn" | "YouDontOwn" => return yes(Prop::YouDontOwn),
            "IsRemembered" => return yes(Prop::Remembered),
            "IsTriggerRemembered" if self.recalls => return yes(Prop::Recalled),
            "EffectSource" if self.in_effect => return yes(Prop::EffectSource),
            "ChosenColor" => return yes(Prop::ChosenColor),
            "ChosenType" => return yes(Prop::ChosenType),
            "IsImprinted" if self.in_effect => return yes(Prop::Imprinted),
            "ChosenCard" => return yes(Prop::ChosenCard(false)),
            "ChosenCardStrict" => return yes(Prop::ChosenCard(true)),
            "Colorless" => return yes(Prop::Colorless),
            "nonColorless" => return no(Prop::Colorless),
            "MultiColor" => return yes(Prop::Multicolor),
            "MonoColor" => return yes(Prop::Monocolor),
            "tapped" => return yes(Prop::Tapped),
            "untapped" => return no(Prop::Tapped),
            "token" => return yes(Prop::Token),
            "nonToken" => return no(Prop::Token),
            "attacking" => return yes(Prop::Attacking),
            "notattacking" => return no(Prop::Attacking),
            "blocking" => return yes(Prop::Blocking),
            "kicked" => return yes(Prop::Kicked),
            "Historic" => return yes(Prop::Historic),
            "ActivePlayerCtrl" => return yes(Prop::ActivePlayerControls),
            "ChosenCtrl" => return yes(Prop::ChosenPlayerControls),
            "DefenderCtrl" => return yes(Prop::DefenderControls),
            "EnchantedBy" | "EquippedBy" | "AttachedBy" => return yes(Prop::HasSourceAttached),
            "enchanted" => return yes(Prop::Enchanted),
            "equipped" => return yes(Prop::Equipped),
            "ThisTurnEntered" => return yes(Prop::EnteredThisTurn),
            "HasCounters" => return yes(Prop::HasCounters),
            _ => {}
        }
        for (prefix, make) in [
            ("power", Prop::Power as fn(Cmp, Amount) -> Prop),
            ("toughness", Prop::Toughness),
            ("cmc", Prop::ManaValue),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                let (cmp, to) = self.compare(rest)?;
                return yes(make(cmp, to));
            }
        }
        for (prefix, make) in [("ControlledBy ", Prop::ControlledBy as fn(Whose) -> Prop), ("OwnedBy ", Prop::OwnedBy)]
        {
            if let Some(who) = name.strip_prefix(prefix) {
                return yes(make(self.whose(who)?));
            }
        }
        if let Some(zone) = name.strip_prefix("inZone") {
            let [zone] = any_zones(zone)?[..] else { return Err(format!("filter {name}")) };
            return yes(Prop::InZone(zone));
        }
        if let Some(rest) = name.strip_prefix("counters_") {
            let (compare, kind) = rest.split_once('_').ok_or_else(|| format!("filter {name}"))?;
            if let (cmp, Amount::Fixed(n)) = self.compare(compare)? {
                return yes(Prop::Counters(counter_kind(kind)?, cmp, n));
            }
        }
        if let Some(k) = name.strip_prefix("without").and_then(evergreen) {
            return no(Prop::Kw(k));
        }
        if let Some(k) = name.strip_prefix("with").and_then(evergreen) {
            return yes(Prop::Kw(k));
        }
        if let Some(p) = self.type_or_color(name) {
            return yes(p);
        }
        if let Some(p) = name.strip_prefix("non").and_then(|n| self.type_or_color(n)) {
            return no(p);
        }
        Err(format!("filter {}", name.split(' ').next().unwrap_or(name)))
    }

    /// The players in `ControlledBy X`: a filter, or else what `Defined$ X` would be.
    fn whose(self, text: &str) -> Lowered<Whose> {
        if ["Player", "You", "Opponent"].contains(&text.split('.').next().unwrap_or_default()) {
            return Ok(Whose::Filter(self.filter(text)?));
        }
        let d = self.defined(text)?;
        // nothing is targeted yet while targets are chosen
        let targets = text.contains("Target") && !text.starts_with("Triggered");
        if targets && (self.targeting || !text.starts_with("Targeted")) {
            return Err(format!("filter ControlledBy {text}"));
        }
        Ok(Whose::Defined(Box::new(d)))
    }

    fn player_prop(self, name: &str) -> Lowered<Prop> {
        if let Some(what) = name.strip_prefix("controls") {
            let (filter, compare) = what.split_once('_').unwrap_or((what, "GE1"));
            let (cmp, n) = self.compare(compare)?;
            return Ok(Prop::Controls(self.filter(filter)?, cmp, n));
        }
        if let Some((cmp, n)) = name.strip_prefix("life").and_then(|c| self.compare(c).ok()) {
            return Ok(Prop::LifeTotal(cmp, n));
        }
        Ok(match name {
            "You" => Prop::IsYou,
            "Opponent" | "Other" => Prop::IsOpponent,
            "IsRemembered" => Prop::Remembered,
            "Active" => Prop::IsActive,
            "EnchantedController" => Prop::ControlsHost,
            "Chosen" => Prop::ChosenPlayer,
            "CardOwner" => Prop::OwnsSource,
            "Activator" => Prop::ControlsSource,
            _ => return Err(format!("filter player {}", name.split(' ').next().unwrap_or(name))),
        })
    }

    pub(crate) fn type_or_color(self, name: &str) -> Option<Prop> {
        // `RedSource` is about where damage comes from, which is the same so far
        let name = match name.strip_suffix("Source") {
            Some(color @ ("White" | "Blue" | "Black" | "Red" | "Green")) => color,
            _ => name,
        };
        if matches!(name, "White" | "Blue" | "Black" | "Red" | "Green") {
            return Colors::from_name(name).map(Prop::Color);
        }
        if let Some(t) = CoreType::ALL.iter().find(|t| t.name() == name) {
            return Some(Prop::Core(*t));
        }
        if let Some(t) = Supertype::ALL.iter().find(|t| t.name() == name) {
            return Some(Prop::Super(*t));
        }
        self.types.contains(name).then(|| Prop::Sub(name.to_owned()))
    }

    pub(crate) fn defined(self, text: &str) -> Lowered<Defined> {
        self.defined_with(text, false)
    }

    /// `targets` says whether the effect has targets of its own.
    pub(crate) fn defined_with(self, text: &str, targets: bool) -> Lowered<Defined> {
        let controller = |d| Defined::ControllerOf(Box::new(d));
        let owner = |d| Defined::OwnerOf(Box::new(d));
        let now = |d| Defined::Now(Box::new(d));
        use TriggerType as T;
        let blocks = matches!(self.trigger, Some(T::Blocks));
        Ok(match text {
            "Self" => Defined::Source,
            "You" | "Player.You" => Defined::You,
            "Opponent" | "Player.Opponent" | "Player.Other" => Defined::Opponents,
            "Player" | "Each" | "EachPlayer" => Defined::Players,
            "Targeted" | "TargetedPlayer" | "TargetedCard" => Defined::AllTargets,
            "TargetedController" => controller(Defined::AllTargets),
            "TargetedOwner" => owner(Defined::AllTargets),
            "TargetedAndYou" => Defined::Both(Box::new(Defined::AllTargets), Box::new(Defined::You)),
            "TargetedOrController" => Defined::OrController(Box::new(Defined::AllTargets)),
            "ThisTargetedPlayer" | "ThisTargetedCard" if targets => Defined::Targets,
            "ThisTargetedController" if targets => controller(Defined::Targets),
            "ThisTargetedOwner" if targets => owner(Defined::Targets),
            "ParentTarget" => Defined::ParentTargets,
            "ParentTargetedController" => controller(Defined::ParentTargets),
            "Remembered" | "RememberedLKI" | "RememberedCard" | "Player.IsRemembered" => Defined::Remembered,
            "RememberedController" => controller(Defined::Remembered),
            "RememberedOwner" => owner(Defined::Remembered),
            "Enchanted" | "Equipped" => Defined::AttachedTo,
            "EnchantedController" | "EquippedController" => controller(Defined::AttachedTo),
            "EnchantedOwner" | "EquippedOwner" => owner(Defined::AttachedTo),
            "Imprinted" if self.in_effect => now(Defined::Imprinted),
            "ChosenCard" => now(Defined::ChosenCard),
            "ChosenPlayer" | "Player.Chosen" => Defined::ChosenPlayer,
            "EffectSource" if self.in_effect => Defined::EffectSource,
            "DelayTriggerRememberedLKI" if self.recalls => Defined::Recalled,
            "DelayTriggerRemembered" if self.recalls => now(Defined::Recalled),
            "DelayTriggerRememberedController" if self.recalls => controller(Defined::Recalled),
            "ReplacedCard" | "ReplacedCardLKI" | "ReplacedPlayer" | "ReplacedTarget" if self.replacing.is_some() => {
                Defined::Replaced
            }
            "ReplacedCardController" | "ReplacedTargetController" if self.replacing.is_some() => {
                controller(Defined::Replaced)
            }
            "ReplacedSource" if self.replaces(ReplacementType::DamageDone) => Defined::ReplacedSource,
            "ReplacedSourceController" if self.replaces(ReplacementType::DamageDone) => {
                controller(Defined::ReplacedSource)
            }
            _ if text.starts_with("Valid ") || count_zone(text).is_some() => {
                let (zone, filter) = count_zone(text).ok_or_else(|| format!("defined {text}"))?;
                Defined::Valid(zone, self.filter(filter)?)
            }
            _ if self.trigger.is_none() => return Err(format!("defined {text}")),
            "TriggeredCardLKICopy" | "TriggeredNewCardLKICopy" => Defined::TriggerCard,
            "TriggeredCard" | "TriggeredNewCard" => now(Defined::TriggerCard),
            "TriggeredCardController" => controller(Defined::TriggerCard),
            "TriggeredCardOwner" => owner(Defined::TriggerCard),
            "TriggeredAttackerLKICopy" if blocks => Defined::TriggerTarget,
            "TriggeredAttacker" if blocks => now(Defined::TriggerTarget),
            "TriggeredAttackerLKICopy" | "TriggeredSourceLKICopy" => Defined::TriggerCard,
            "TriggeredAttacker" | "TriggeredSource" => now(Defined::TriggerCard),
            "TriggeredBlockerLKICopy" if blocks => Defined::TriggerCard,
            "TriggeredBlocker" if blocks => now(Defined::TriggerCard),
            "TriggeredSourceController" => controller(Defined::TriggerCard),
            "TriggeredTargetLKICopy" => Defined::TriggerTarget,
            "TriggeredTarget" => now(Defined::TriggerTarget),
            "TriggeredTargetController" => controller(Defined::TriggerTarget),
            "TriggeredPlayer" | "TriggeredActivator" => Defined::TriggerPlayer,
            "TriggeredDefendingPlayer" => Defined::DefendingPlayer,
            _ => return Err(format!("defined {text}")),
        })
    }

    // --- costs ---

    /// An `X` in a cost is chosen by the player unless the script says how to work it out.
    pub(crate) fn check_x(self) -> Lowered<()> {
        match self.face.svars.get("X") {
            None => Ok(()),
            Some(SVar::Expr(e)) if e.source == "Count" && e.body == "xPaid" && e.operators.is_empty() => Ok(()),
            Some(_) => Err("cost with a calculated X".to_owned()),
        }
    }

    pub(crate) fn cost(self, c: &ScriptCost) -> Lowered<Cost> {
        let mut out = Cost { mana: c.mana.clone().unwrap_or_default(), ..Cost::default() };
        if out.mana.symbols.contains(&ManaSymbol::X) {
            self.check_x()?;
        }
        if c.mana_restriction.is_some() || c.x_min.is_some() || c.waterbend.is_some() || c.mandatory {
            return Err("cost special mana".to_owned());
        }
        if out.mana.symbols.iter().any(|s| s.is_phyrexian() || s.is_snow()) {
            return Err("cost phyrexian or snow mana".to_owned());
        }
        for part in &c.parts {
            let missing = || format!("cost {}", part.kind.token());
            let fixed = || match part.amount() {
                ScriptAmount::Fixed(n) => usize::try_from(n).map_err(|_| missing()),
                ScriptAmount::Named(_) => Err(missing()),
            };
            let of_source = part.arg(1) == Some("CARDNAME") || part.arg(1) == Some("NICKNAME");
            match part.kind {
                CostKind::Tap => out.tap = true,
                CostKind::PayLife => out.life = Some(self.amount(&part.amount().to_string())?),
                CostKind::Sacrifice if of_source => out.sacrifice_source = true,
                CostKind::Sacrifice if out.sacrifice.is_none() => {
                    out.sacrifice = Some((fixed()?, self.filter(&list(part.arg(1).unwrap_or_default()))?));
                }
                CostKind::Discard
                    if out.discard.is_none() && !matches!(part.arg(1), Some("Hand" | "Random" | "CARDNAME")) =>
                {
                    out.discard = Some((fixed()?, self.filter(&list(part.arg(1).unwrap_or_default()))?));
                }
                CostKind::SubCounter if part.args.len() == 2 && out.remove_counters.is_none() => {
                    let n = i32::try_from(fixed()?).map_err(|_| missing())?;
                    out.remove_counters = Some((counter_kind(&part.args[1])?, n));
                }
                CostKind::ExileFromGrave if of_source => out.exile_from_grave = true,
                _ => return Err(missing()),
            }
        }
        Ok(out)
    }

    // --- effects ---

    /// An ability line or SVar together with its sub-abilities.
    pub(crate) fn effect(self, a: &Ability) -> Lowered<Arc<Effect>> {
        let r = Reader::new(a.api.name(), &a.params);
        self.effect_from(a, &r)
    }

    pub(crate) fn sub(self, name: &str) -> Lowered<Arc<Effect>> {
        match self.face.svars.get(name) {
            Some(SVar::Ability(a)) if a.kind == AbilityKind::Sub => self.effect(a),
            _ => Err(format!("sub-ability {name}")),
        }
    }

    /// What a trigger does, and what has to be paid for it. `AB$` with a cost there is not an
    /// activated ability.
    pub(crate) fn executed(self, name: &str) -> Lowered<(Arc<Effect>, Option<Cost>)> {
        let Some(SVar::Ability(a)) = self.face.svars.get(name) else { return Err(format!("sub-ability {name}")) };
        if a.kind == AbilityKind::Sub && a.cost.is_none() {
            return Ok((self.effect(a)?, None));
        }
        if a.kind == AbilityKind::Spell {
            return Err(format!("sub-ability {name}"));
        }
        let r = Reader::new(a.api.name(), &a.params);
        r.get("Cost");
        let cost = a.cost.as_ref().map(|c| self.cost(c)).transpose()?;
        if cost.as_ref().is_some_and(|c| c.mana.symbols.contains(&ManaSymbol::X)) {
            return Err("cost with X in a trigger".to_owned());
        }
        let effect = self.effect_from(a, &r)?;
        r.finish()?;
        Ok((effect, cost))
    }

    /// What an ability in an SVar does first.
    pub(crate) fn api_of(self, name: &str) -> Option<ApiType> {
        match self.face.svars.get(name) {
            Some(SVar::Ability(a)) => Some(a.api),
            _ => None,
        }
    }

    pub(crate) fn effect_from(self, a: &Ability, r: &Reader<'_>) -> Lowered<Arc<Effect>> {
        r.get(a.kind.prefix());
        let target = match r.get("ValidTgts") {
            None => None,
            Some(filter) => Some(TargetSpec {
                filter: Self { targeting: true, ..self }.filter(filter)?,
                zone: match (a.api, r.get("TgtZone")) {
                    (ApiType::Counter, _) => Zone::Stack,
                    (_, Some(z)) => zone(z)?,
                    (ApiType::ChangeZone, None) => match r.get("Origin") {
                        Some(z) if !z.contains(',') => zone(z)?,
                        _ => return Err("target in several zones".to_owned()),
                    },
                    _ => Zone::Battlefield,
                },
                min: r.get("TargetMin").map_or(Ok(Amount::Fixed(1)), |v| self.amount(v))?,
                max: r.get("TargetMax").map_or(Ok(Amount::Fixed(1)), |v| self.amount(v))?,
                unique: r.flag("TargetUnique")?,
            }),
        };
        let op = self.op(a.api, r, target.is_some())?;
        let mut conditions = self.conditions(r, "Condition")?;
        if let Some(c) = r.get("Condition").filter(|c| *c != "Kicked") {
            conditions.push(self.named_condition(c)?);
        } else if r.get("Condition").is_some() {
            let value = Amount::Count(Box::new(Count::Kicked(Amount::Fixed(1), Amount::Fixed(0))));
            conditions.push(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) });
        }
        let unless = match r.get("UnlessCost") {
            None => None,
            Some(text) => {
                let cost = match ScriptCost::parse(text) {
                    Ok(c) => self.cost(&c)?,
                    Err(_) => return Err("cost unless amount".to_owned()),
                };
                let payer =
                    self.defined_with(r.get("UnlessPayer").unwrap_or("TargetedController"), target.is_some())?;
                Some(Unless { cost, payer, switched: r.flag("UnlessSwitched")? })
            }
        };
        let next = r.get("SubAbility").map(|name| self.sub(name)).transpose()?;
        let remember_targets = r.flag("RememberTargets")?;
        let effect = Arc::new(Effect { op, target, conditions, unless, remember_targets, next });
        if a.kind == AbilityKind::Sub {
            r.finish()?;
        }
        Ok(effect)
    }

    pub(crate) fn op(self, api: ApiType, r: &Reader<'_>, targets: bool) -> Lowered<Op> {
        if self.replacing.is_some()
            && let Some(op) = crate::effects::lower_replacing(self, api, r)?
        {
            return Ok(op);
        }
        let aim = Aim { lower: self, r, targets, used: Cell::new(false) };
        let who = |default: &str| aim.who(default);
        let whose = || aim.whose();
        let amount = |key: &str, default: &str| self.amount(r.get(key).unwrap_or(default));
        let op = match api {
            ApiType::TargetOnly => {
                aim.mark();
                Op::Nothing
            }
            ApiType::Cleanup => {
                let remembered = r.get("ClearRemembered").is_some();
                if r.get("ClearChosenCard").is_some() {
                    Op::Act(crate::effects::forget_chosen(remembered))
                } else {
                    Op::ForgetRemembered
                }
            }
            ApiType::DealDamage => {
                let divided = r.get("DividedAsYouChoose").is_some();
                Op::Damage {
                    to: who("Self")?,
                    amount: self.amount(r.need("NumDmg")?)?,
                    divided,
                    by: r.get("DamageSource").map(|d| self.defined_with(d, targets)).transpose()?,
                    gather: r.get("DamageMap").is_some(),
                }
            }
            ApiType::DamageAll => Op::DamageAll {
                whose: whose()?,
                cards: r.get("ValidCards").map(|f| self.filter(f)).transpose()?,
                players: r.get("ValidPlayers").map(|p| self.defined(p)).transpose()?,
                amount: self.amount(r.need("NumDmg")?)?,
            },
            ApiType::Draw => Op::Draw { who: aim.defined_first("You")?, amount: amount("NumCards", "1")? },
            ApiType::Discard => {
                let mode = match r.need("Mode")? {
                    "TgtChoose" => DiscardMode::Choose,
                    "Random" => DiscardMode::Random,
                    "Hand" => DiscardMode::WholeHand,
                    m => return Err(r.bad("Mode", m)),
                };
                Op::Discard { who: who("You")?, amount: amount("NumCards", "1")?, mode }
            }
            ApiType::Mill => Op::Mill { who: who("You")?, amount: amount("NumCards", "1")? },
            ApiType::Scry => Op::Scry { who: who("You")?, amount: amount("ScryNum", "1")? },
            ApiType::GainLife => {
                Op::GainLife { who: aim.defined_first("You")?, amount: self.amount(r.need("LifeAmount")?)? }
            }
            ApiType::LoseLife => Op::LoseLife { who: who("You")?, amount: self.amount(r.need("LifeAmount")?)? },
            ApiType::Pump => {
                let what = who("Self")?;
                let pump = Op::Pump {
                    what: what.clone(),
                    power: self.change(r.get("NumAtt").unwrap_or("0"))?,
                    toughness: self.change(r.get("NumDef").unwrap_or("0"))?,
                    kws: keywords(r.get("KW").unwrap_or_default())?,
                    duration: match r.get("Duration") {
                        None => Duration::EndOfTurn,
                        Some("Permanent") => Duration::Permanent,
                        Some(d) => return Err(r.bad("Duration", d)),
                    },
                };
                match r.get("AtEOT") {
                    Some(when) => crate::effects::then_later(self, pump, what, when, r.get("AtEOTDesc"))?,
                    None => pump,
                }
            }
            ApiType::PumpAll => Op::PumpAll {
                whose: whose()?,
                filter: self.filter(r.need("ValidCards")?)?,
                power: self.change(r.get("NumAtt").unwrap_or("0"))?,
                toughness: self.change(r.get("NumDef").unwrap_or("0"))?,
                kws: keywords(r.get("KW").unwrap_or_default())?,
            },
            ApiType::PutCounter => Op::PutCounters {
                what: aim.defined_first("Self")?,
                kind: counter_kind(r.need("CounterType")?)?,
                amount: amount("CounterNum", "1")?,
            },
            ApiType::PutCounterAll => Op::PutCountersAll {
                whose: whose()?,
                filter: self.filter(r.need("ValidCards")?)?,
                kind: counter_kind(r.need("CounterType")?)?,
                amount: amount("CounterNum", "1")?,
            },
            // given at all, whatever it says
            ApiType::Destroy => Op::Destroy { what: who("Self")?, regenerate: r.get("NoRegen").is_none() },
            ApiType::DestroyAll => Op::DestroyAll {
                whose: whose()?,
                filter: self.filter(r.need("ValidCards")?)?,
                regenerate: r.get("NoRegen").is_none(),
            },
            ApiType::Sacrifice => match r.get("SacValid") {
                None | Some("Self") if !targets => {
                    if r.get("Defined").is_some_and(|d| d != "Self" && d != "You") {
                        return Err("param Sacrifice Defined".to_owned());
                    }
                    Op::SacrificeSource
                }
                Some(f) => Op::Sacrifice { who: who("You")?, filter: self.filter(f)?, amount: amount("Amount", "1")? },
                None => return Err("param Sacrifice without SacValid".to_owned()),
            },
            ApiType::Tap => Op::Tap { what: who("Self")? },
            ApiType::Untap if r.params.get("UntapUpTo").is_none() => Op::Untap { what: who("Self")? },
            ApiType::TapAll | ApiType::UntapAll => Op::TapAll {
                whose: whose()?,
                filter: self.filter(r.need("ValidCards")?)?,
                untap: api == ApiType::UntapAll,
            },
            ApiType::Token => {
                if targets {
                    return Err("param Token ValidTgts".to_owned());
                }
                Op::Token {
                    token: (self.tokens)(r.need("TokenScript")?)?,
                    amount: amount("TokenAmount", "1")?,
                    owner: self.defined(r.get("TokenOwner").unwrap_or("You"))?,
                    tapped: r.flag("TokenTapped")?,
                }
            }
            ApiType::ChangeZone => {
                aim.mark();
                self.change_zone(r, targets)?
            }
            ApiType::ChangeZoneAll => Op::MoveAll {
                whose: whose()?,
                filter: self.filter(r.need("ChangeType")?)?,
                from: zone(r.need("Origin")?)?,
                to: match zone(r.need("Destination")?)? {
                    Zone::Library => return Err("value ChangeZoneAll Destination$ Library".to_owned()),
                    z => z,
                },
            },
            ApiType::Dig => {
                if r.get("DestinationZone").is_some_and(|z| z != "Hand") {
                    return Err("value Dig DestinationZone".to_owned());
                }
                let rest_grave = match r.get("DestinationZone2") {
                    None | Some("Library") => false,
                    Some("Graveyard") => true,
                    Some(z) => return Err(r.bad("DestinationZone2", z)),
                };
                Op::Dig {
                    who: who("You")?,
                    look: self.amount(r.need("DigNum")?)?,
                    take: match r.get("ChangeNum") {
                        Some("All") => None,
                        n => Some(self.amount(n.unwrap_or("1"))?),
                    },
                    filter: r.get("ChangeValid").map(|f| self.filter(f)).transpose()?,
                    optional: r.flag("Optional")?,
                    rest_bottom: r.get("LibraryPosition2") != Some("0"),
                    rest_random: r.flag("RestRandomOrder")?,
                    rest_grave,
                }
            }
            ApiType::Counter if r.params.get("Destination").is_none() => {
                if !targets || r.get("TargetType").is_some_and(|t| t != "Spell") {
                    return Err("value Counter TargetType".to_owned());
                }
                aim.mark();
                Op::CounterSpell
            }
            ApiType::Charm => {
                let max = r.get("CharmNum").unwrap_or("1");
                let min = r.get("MinCharmNum").unwrap_or(max);
                let count = |n: &str| n.parse().map_err(|_| r.bad("CharmNum", n));
                let modes = r.need("Choices")?.split(',').map(|name| match self.face.svars.get(name) {
                    Some(SVar::Ability(a)) => {
                        Ok((self.sub(name)?, a.params.get("SpellDescription").unwrap_or(name).to_owned()))
                    }
                    _ => Err(format!("sub-ability {name}")),
                });
                Op::Charm { modes: modes.collect::<Lowered<_>>()?, min: count(min)?, max: count(max)? }
            }
            ApiType::Mana => {
                let text = r.need("Produced")?;
                let kinds = mana_kinds(text).ok_or_else(|| "value Mana Produced".to_owned())?;
                let amount = amount("Amount", "1")?;
                if text.starts_with("Combo") && amount != Amount::Fixed(1) {
                    return Err("value Mana Produced combination".to_owned());
                }
                Op::Mana(Produced { kinds, amount })
            }
            _ => crate::effects::lower(self, api, r, &aim)?,
        };
        // targets that nothing looks at would make the card do something else
        if targets && !aim.used.get() {
            return Err(format!("param {} ValidTgts", r.what));
        }
        Ok(op)
    }

    pub(crate) fn change_zone(self, r: &Reader<'_>, targets: bool) -> Lowered<Op> {
        let to = zone(r.need("Destination")?)?;
        let from = match r.need("Origin")? {
            "All" => vec![Zone::Library, Zone::Hand, Zone::Battlefield, Zone::Graveyard, Zone::Exile],
            // an effect takes itself out of the game this way
            "Command" if self.in_effect && r.params.get("Defined") == Some("Self") => vec![Zone::Command],
            "Stack" if self.replacing.is_some() => vec![Zone::Stack],
            zones => zones.split(',').map(zone).collect::<Lowered<_>>()?,
        };
        let tapped = r.flag("Tapped")?;
        if targets || r.get("Defined").is_some() {
            let what = match r.get("Defined") {
                None => Defined::Targets,
                Some(_) if targets => return Err("param ChangeZone Defined with targets".to_owned()),
                Some(d) => self.defined(d)?,
            };
            let bottom = match r.get("LibraryPosition") {
                None | Some("0") => false,
                Some("-1") => true,
                Some(p) => return Err(r.bad("LibraryPosition", p)),
            };
            if r.flag("Shuffle")? {
                return Err("param ChangeZone Shuffle".to_owned());
            }
            let yours = match r.get("GainControl") {
                None => None,
                Some("True") => Some(Defined::You),
                Some(who) => Some(self.defined(who)?),
            };
            return Ok(Op::Move { what, from, to, bottom, tapped, yours, remember: r.flag("RememberChanged")? });
        }
        let [from] = from[..] else { return Err("value ChangeZone Origin with choice".to_owned()) };
        if to == Zone::Library || from == Zone::Battlefield {
            return Err(format!("value ChangeZone choose {from:?} to {to:?}"));
        }
        r.get("Hidden");
        if r.get("Shuffle").is_some_and(|s| s != "True") {
            return Err("param ChangeZone Shuffle".to_owned());
        }
        Ok(Op::Search {
            from,
            filter: self.filter(r.get("ChangeType").unwrap_or("Card"))?,
            amount: self.amount(r.get("ChangeNum").unwrap_or("1"))?,
            to,
            tapped,
            mandatory: r.flag("Mandatory")?,
        })
    }

    /// `IsPresent`/`CheckSVar` style requirements, or their `Condition...` forms.
    pub(crate) fn conditions(self, r: &Reader<'_>, prefix: &str) -> Lowered<Vec<Condition>> {
        let mut out = Vec::new();
        let names = match prefix {
            "" => ["IsPresent", "PresentCompare", "PresentZone", "CheckSVar", "SVarCompare"],
            _ => {
                ["ConditionPresent", "ConditionCompare", "ConditionZone", "ConditionCheckSVar", "ConditionSVarCompare"]
            }
        };
        if let (true, Some(filter), Some(d)) = (!prefix.is_empty(), r.get(names[0]), r.get("ConditionDefined")) {
            let d = self.defined_with(d, r.params.contains("ValidTgts"))?;
            let (cmp, to) = self.compare(r.get(names[1]).unwrap_or("GE1"))?;
            out.push(Condition { value: Amount::Count(Box::new(Count::Matching(d, self.filter(filter)?))), cmp, to });
        } else if let Some(filter) = r.get(names[0]) {
            let zone = r.get(names[2]).map_or(Ok(Zone::Battlefield), zone)?;
            let (cmp, to) = self.compare(r.get(names[1]).unwrap_or("GE1"))?;
            let mut filter = self.filter(filter)?;
            // whose cards count
            let whose = match r.get("PresentPlayer").filter(|_| prefix.is_empty()) {
                None | Some("Any") => None,
                Some("You") => Some(Prop::YouControl),
                Some("Opponent") => Some(Prop::YouDontControl),
                Some(p) => return Err(r.bad("PresentPlayer", p)),
            };
            if let Some(whose) = whose {
                filter.0.iter_mut().for_each(|a| a.props.push((false, whose.clone())));
            }
            let value = match r.get("PresentDefined").filter(|_| prefix.is_empty()) {
                Some(d) => Count::Matching(self.defined(d)?, filter),
                None => Count::Cards(zone, filter),
            };
            out.push(Condition { value: Amount::Count(Box::new(value)), cmp, to });
        }
        if let Some(value) = r.get(names[3]) {
            let (cmp, to) = self.compare(r.get(names[4]).unwrap_or("GE1"))?;
            out.push(Condition { value: self.amount(value)?, cmp, to });
        }
        if let Some(list) = r.get("ConditionPhases").filter(|_| !prefix.is_empty()) {
            let value = Amount::Count(Box::new(Count::PhaseIs(phases(list)?)));
            out.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
        }
        if prefix.is_empty() {
            if let Some(who) = r.get("LifeTotal") {
                let who = match who {
                    "You" => Defined::You,
                    "OpponentGreatest" => Defined::Opponents,
                    who => return Err(r.bad("LifeTotal", who)),
                };
                let (cmp, to) = self.compare(r.get("LifeAmount").unwrap_or("GE1"))?;
                out.push(Condition { value: Amount::Count(Box::new(Count::Life(who))), cmp, to });
            }
            for name in ["Threshold", "Hellbent", "Metalcraft", "Delirium", "FatefulHour", "Revolt"] {
                if r.flag(name)? {
                    out.push(self.named_condition(name)?);
                }
            }
        }
        Ok(out)
    }

    /// What an ability word stands for.
    fn named_condition(self, name: &str) -> Lowered<Condition> {
        let cards = |zone, filter: &str| -> Lowered<Count> { Ok(Count::Cards(zone, self.filter(filter)?)) };
        let (value, cmp, to) = match name {
            "PlayerTurn" => (Count::YourTurn, Cmp::Eq, 1),
            "NotPlayerTurn" => (Count::YourTurn, Cmp::Eq, 0),
            "Threshold" => (cards(Zone::Graveyard, "Card.YouOwn")?, Cmp::Ge, 7),
            "Hellbent" => (Count::CardsInHand(Defined::You), Cmp::Eq, 0),
            "Metalcraft" => (cards(Zone::Battlefield, "Artifact.YouCtrl")?, Cmp::Ge, 3),
            "Ferocious" => (cards(Zone::Battlefield, "Creature.YouCtrl+powerGE4")?, Cmp::Ge, 1),
            "Delirium" => (Count::CardTypes(Zone::Graveyard), Cmp::Ge, 4),
            "Revolt" => (Count::Revolt, Cmp::Ge, 1),
            "FatefulHour" => (Count::Life(Defined::You), Cmp::Le, 5),
            _ => return Err(format!("condition {name}")),
        };
        Ok(Condition { value: Amount::Count(Box::new(value)), cmp, to: Amount::Fixed(to) })
    }

    // --- abilities ---

    pub(crate) fn ability(self, a: &Ability, rules: &mut CardRules) -> Lowered<()> {
        let r = Reader::new(a.api.name(), &a.params);
        r.get("Cost");
        let effect = self.effect_from(a, &r)?;
        match a.kind {
            AbilityKind::Spell => {
                if rules.spell.is_some() {
                    return Err("ability second spell".to_owned());
                }
                if let Some(c) = &a.cost {
                    let mut cost = self.cost(c)?;
                    // the script repeats the mana cost
                    if c.mana.is_some() && c.mana != self.face.mana_cost {
                        return Err("cost differs from mana cost".to_owned());
                    }
                    cost.mana = Default::default();
                    rules.extra_cost = cost;
                }
                r.finish()?;
                rules.spell = Some(effect);
            }
            AbilityKind::Activated => {
                let cost = self.cost(a.cost.as_ref().ok_or("cost none")?)?;
                let mut conditions = self.conditions(&r, "")?;
                if let Some(name) = r.get("Activation") {
                    conditions.push(self.named_condition(name)?);
                }
                if let Some(list) = r.get("ActivationPhases") {
                    let value = Amount::Count(Box::new(Count::PhaseIs(phases(list)?)));
                    conditions.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
                }
                if r.flag("OpponentTurn")? {
                    conditions.push(self.named_condition("NotPlayerTurn")?);
                }
                let text = a.params.get("SpellDescription").unwrap_or_default().replace("CARDNAME", &self.face.name);
                let ability = Activated {
                    cost_text: a.params.get("Cost").unwrap_or_default().to_owned(),
                    zone: if cost.exile_from_grave { Zone::Graveyard } else { Zone::Battlefield },
                    sorcery_speed: r.flag("SorcerySpeed")?,
                    your_turn: r.flag("PlayerTurn")?,
                    per_turn: match r.get("ActivationLimit") {
                        None => None,
                        Some(n) => Some(n.parse().map_err(|_| r.bad("ActivationLimit", n))?),
                    },
                    conditions,
                    ..activated(cost, effect, text)
                };
                if r.get("ActivationZone").is_some_and(|z| zone(z) != Ok(ability.zone)) {
                    return Err("param ActivationZone".to_owned());
                }
                // Forge treats it as a mana ability if any part of it makes mana
                let mana =
                    ability.effect.target.is_none() && ability.effect.chain().any(|e| matches!(e.op, Op::Mana(_)));
                let plain = matches!(ability.effect.op, Op::Mana(_))
                    && ability.effect.next.is_none()
                    && ability.conditions.is_empty()
                    && ability.per_turn.is_none()
                    && ability.cost
                        == Cost { tap: true, sacrifice_source: ability.cost.sacrifice_source, ..Cost::default() };
                if mana && !plain {
                    return Err("ability mana with extra costs or effects".to_owned());
                }
                r.finish()?;
                rules.activated.push(Arc::new(ability));
            }
            AbilityKind::Static | AbilityKind::Sub => return Err("ability kind".to_owned()),
        }
        Ok(())
    }

    pub(crate) fn trigger(self, t: &forge_cards::ability::Trigger) -> Lowered<Trigger> {
        let r = Reader::new(t.mode.name(), &t.params);
        let trigger = self.trigger_from(t.mode, &r)?;
        r.finish()?;
        Ok(trigger)
    }

    fn replaces(self, event: ReplacementType) -> bool {
        self.replacing == Some(event)
    }

    /// An amount that can be the name of a shield, which then gets smaller with use.
    pub(crate) fn shield_amount(self, text: &str) -> Lowered<Amount> {
        match self.face.svars.get(text) {
            Some(SVar::Number(n)) if text.parse::<i32>().is_err() => Ok(Amount::Count(Box::new(Count::Shield(*n)))),
            Some(SVar::Expr(e)) => self.expr(e),
            _ => self.amount(text),
        }
    }

    /// For what the trigger of a `DelayedTrigger` effect does.
    pub(crate) fn recalling(self) -> Self {
        Self { recalls: true, ..self }
    }

    /// The trigger in a `DelayedTrigger` effect.
    pub(crate) fn delayed_trigger(self, r: &Reader<'_>) -> Lowered<Trigger> {
        let mode = r.need("Mode")?;
        let mode = TriggerType::from_script(mode).ok_or_else(|| format!("trigger {mode}"))?;
        self.recalling().trigger_from(mode, r)
    }

    fn trigger_from(self, mode: TriggerType, r: &Reader<'_>) -> Lowered<Trigger> {
        use TriggerType as T;
        let cx = Self { trigger: Some(mode), ..self };
        r.get("Mode");
        let filter = |key: &str| r.get(key).map(|f| cx.filter(f)).transpose();
        let need = |key: &str| cx.filter(r.need(key)?);
        let zones = |key: &str| match r.get(key) {
            None | Some("Any") => Ok(None),
            Some(z) => z.split(',').map(zone).collect::<Lowered<Vec<_>>>().map(Some),
        };
        let event = match mode {
            T::ChangesZone => {
                Event::ZoneChange { from: zones("Origin")?, to: zones("Destination")?, card: need("ValidCard")? }
            }
            T::Attacks => Event::Attacks { card: need("ValidCard")?, alone: r.flag("Alone")? },
            T::Blocks => Event::Blocks { card: need("ValidCard")?, attacker: filter("ValidBlocked")? },
            T::AttackerBlocked => Event::Blocked { card: need("ValidCard")? },
            T::Phase => Event::Phase {
                phases: phases(r.need("Phase")?)?,
                player: cx.filter(r.get("ValidPlayer").unwrap_or("Player"))?,
                second_main: match r.get("PhaseCount") {
                    None => false,
                    Some("2") => true,
                    Some(n) => return Err(r.bad("PhaseCount", n)),
                },
            },
            T::SpellCast => Event::SpellCast { card: filter("ValidCard")?, player: filter("ValidActivatingPlayer")? },
            T::DamageDone => Event::Damage {
                source: filter("ValidSource")?,
                target: filter("ValidTarget")?,
                combat: r.get("CombatDamage").map(|v| v.eq_ignore_ascii_case("True")),
            },
            T::LifeGained => Event::LifeGained { player: filter("ValidPlayer")? },
            T::Drawn => Event::Drawn { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            T::Sacrificed => Event::Sacrificed { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            T::Taps => Event::Tapped { card: need("ValidCard")? },
            T::Discarded => Event::Discarded { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            m => return Err(format!("trigger {m}")),
        };
        let immediate = r.get("Static").is_some();
        let zones = match (r.get("TriggerZones"), mode) {
            (Some(z), _) => Some(any_zones(z)?),
            // Java: TriggerChangesZone.correctZones
            (None, T::ChangesZone) => {
                let from = r.get("Origin").unwrap_or("Any");
                let itself = r.get("ValidCard").is_some_and(|f| f.contains("Self"));
                if itself && from == "Any" {
                    Some(any_zones(r.need("Destination")?)?)
                } else if from.split(',').any(|z| z == "Battlefield") && !immediate {
                    Some(vec![Zone::Battlefield])
                } else {
                    None
                }
            }
            (None, _) => None,
        };
        let optional = match r.get("OptionalDecider") {
            None => false,
            Some("You") => true,
            Some(d) => return Err(r.bad("OptionalDecider", d)),
        };
        let (effect, cost) = cx.executed(r.need("Execute")?)?;
        let trigger = Trigger {
            event,
            effect,
            optional: optional || cost.is_some(),
            cost,
            conditions: cx.conditions(r, "")?,
            per_turn: match r.get("ActivationLimit") {
                None => None,
                Some(n) => Some(n.parse().map_err(|_| r.bad("ActivationLimit", n))?),
            },
            text: r.get("TriggerDescription").unwrap_or_default().replace("CARDNAME", &self.face.name),
            zones,
            once: r.get("OneOff").is_some(),
            immediate,
        };
        Ok(trigger)
    }

    /// One for each of its modes.
    pub(crate) fn static_ability(self, s: &StaticAbility) -> Lowered<Vec<Static>> {
        let names: Vec<_> = s.modes.iter().map(|m| m.name()).collect();
        let r = Reader::new(names.join(","), &s.params);
        r.get("Mode");
        let mut conditions = self.conditions(&r, "")?;
        match r.get("Condition") {
            None => {}
            Some(c) => conditions.push(self.named_condition(c)?),
        }
        if let Some(laws) = self.laws(&s.modes, &r, &conditions)? {
            r.finish()?;
            return Ok(laws);
        }
        let [mode] = s.modes[..] else { return Err("static with several modes".to_owned()) };
        let out = match mode {
            StaticMode::Continuous => {
                let characteristic = r.flag("CharacteristicDefining")?;
                if r.get("EffectZone").is_some_and(|z| z != "All" || !characteristic) {
                    return Err("param Continuous EffectZone".to_owned());
                }
                let filter = r.get("Affected").map(|f| self.filter(f)).transpose()?;
                let affected = match (r.get("AffectedDefined"), filter) {
                    (Some("Enchanted" | "Equipped"), f) => {
                        Affected::AttachedTo(f.unwrap_or(Filter(vec![alternative(Base::Card)])))
                    }
                    // only what defines the card itself works everywhere, which is what `Source` means
                    (Some("Self"), None) if characteristic => Affected::Source,
                    (Some("Self"), None) => Affected::SourceIf(self.filter("Card.Self")?),
                    (Some("Self"), Some(f)) => Affected::SourceIf(f),
                    (Some(d), _) => return Err(r.bad("AffectedDefined", d)),
                    (None, Some(f)) => Affected::Filter(f),
                    (None, None) if characteristic => Affected::Source,
                    (None, None) => return Err("param Continuous without Affected".to_owned()),
                };
                // such amounts are worked out for each affected card, not for the source
                let amount = |key: &str| {
                    let Some(text) = r.get(key) else { return Ok(None) };
                    let amount = if key.starts_with("Add") { self.change(text)? } else { self.amount(text)? };
                    Ok::<_, Missing>(Some(if text.contains("Affected") {
                        Amount::Count(Box::new(Count::ForAffected(amount)))
                    } else {
                        amount
                    }))
                };
                let modifiers = Modifiers {
                    set_power: amount("SetPower")?,
                    set_toughness: amount("SetToughness")?,
                    power: amount("AddPower")?,
                    toughness: amount("AddToughness")?,
                    kws: keywords(r.get("AddKeyword").unwrap_or_default())?,
                };
                Static::Continuous { affected, modifiers, conditions }
            }
            m => return Err(format!("static {m}")),
        };
        r.finish()?;
        Ok(vec![out])
    }

    pub(crate) fn keyword(self, k: &KeywordLine, rules: &mut CardRules) -> Lowered<()> {
        let Some(keyword) = k.keyword else { return self.special_keyword(&k.raw, rules) };
        if k.details.is_empty()
            && let Some(flag) = evergreen(keyword.name())
        {
            rules.kws = rules.kws.with(flag);
            return Ok(());
        }
        match (keyword, &k.args) {
            (Keyword::Enchant, _) => {
                rules.set_enchant(self.filter(k.details.split(':').next().unwrap_or_default())?)?
            }
            (Keyword::Equip, KeywordArgs::Cost(KeywordCost::Paid(c))) if !k.details.contains(':') => {
                let target = TargetSpec {
                    filter: self.filter("Creature.YouCtrl")?,
                    zone: Zone::Battlefield,
                    min: Amount::Fixed(1),
                    max: Amount::Fixed(1),
                    unique: false,
                };
                let effect = Effect { target: Some(target), ..Effect::new(Op::AttachSource) };
                let equip = activated(self.cost(c)?, Arc::new(effect), format!("Equip {}", k.details));
                rules.activated.push(Arc::new(Activated { sorcery_speed: true, ..equip }));
            }
            // Java: CardFactoryUtil.addReplacementEffect
            (Keyword::Unleash, KeywordArgs::None) => {
                let put = simple(Op::Act(crate::effects::enters_with(CounterKind::P1P1, Amount::Fixed(1))));
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement {
                    optional: Some(Defined::Players),
                    ..Replacement::entering(itself, put, Vec::new(), "Unleash".to_owned())
                }));
                let marked = Some(self.filter("Creature.Self+counters_GE1_P1P1")?);
                let law = Law { rule: Rule::CantBlock(marked), conditions: Vec::new(), zones: None };
                rules.statics.push(Arc::new(Static::Law(law)));
            }
            (Keyword::Bloodthirst, _) if k.details.parse::<i32>().is_ok() => {
                let n = Amount::Fixed(k.details.parse().map_err(|_| "keyword Bloodthirst")?);
                let damaged = Amount::Count(Box::new(Count::DamageTaken(Defined::Opponents)));
                let condition = Condition { value: damaged, cmp: Cmp::Ge, to: Amount::Fixed(1) };
                let put = simple(Op::Act(crate::effects::enters_with(CounterKind::P1P1, n)));
                let (itself, text) = (self.filter("Card.Self")?, format!("Bloodthirst {}", k.details));
                rules.replacements.push(Arc::new(Replacement::entering(itself, put, vec![condition], text)));
            }
            (Keyword::Dredge, _) => {
                let n = Amount::Fixed(k.details.parse().map_err(|_| "keyword Dredge")?);
                let back = Op::Move {
                    what: Defined::Source,
                    from: vec![Zone::Graveyard],
                    to: Zone::Hand,
                    bottom: false,
                    tapped: false,
                    yours: None,
                    remember: false,
                };
                let mill = Effect::new(Op::Mill { who: Defined::You, amount: n.clone() });
                let library = Count::Cards(Zone::Library, self.filter("Card.YouOwn")?);
                let on = Occasion::Draws { player: Some(self.filter("You")?), not_first: false };
                rules.replacements.push(Arc::new(Replacement {
                    optional: Some(Defined::Players),
                    zones: Some(vec![Zone::Graveyard]),
                    conditions: vec![Condition { value: Amount::Count(Box::new(library)), cmp: Cmp::Ge, to: n }],
                    effect: Some(Arc::new(Effect { next: Some(simple(back)), ..mill })),
                    ..Replacement::new(on, format!("CARDNAME - Dredge {}", k.details))
                }));
            }
            (Keyword::Landwalk | Keyword::Protection, _) => self.ruling_keyword(&k.raw, rules)?,
            (Keyword::Kicker, KeywordArgs::Cost(KeywordCost::Paid(c))) => rules.kicker = Some(self.cost(c)?),
            (Keyword::Cycling, KeywordArgs::Cost(KeywordCost::Paid(c))) => {
                let draw = simple(Op::Draw { who: Defined::You, amount: Amount::Fixed(1) });
                let cycle = activated(self.cost(c)?, draw, format!("Cycling {}", k.details));
                rules.activated.push(Arc::new(Activated { zone: Zone::Hand, discard_source: true, ..cycle }));
            }
            (Keyword::Prowess, KeywordArgs::None) => {
                let one = Amount::Fixed(1);
                let event = Event::SpellCast {
                    card: Some(self.filter("Card.nonCreature")?),
                    player: Some(self.filter("You")?),
                };
                let pump = simple(Op::Pump {
                    what: Defined::Source,
                    power: one.clone(),
                    toughness: one,
                    kws: KwSet::EMPTY,
                    duration: Duration::EndOfTurn,
                });
                rules.triggers.push(Arc::new(Trigger::new(event, pump, "Prowess".to_owned())));
            }
            _ => return Err(format!("keyword {keyword}")),
        }
        Ok(())
    }

    /// `K:` lines that are not keyword abilities.
    pub(crate) fn special_keyword(self, raw: &str, rules: &mut CardRules) -> Lowered<()> {
        let mut fields = raw.split(':');
        match fields.next().unwrap_or_default() {
            "etbCounter" => {
                let kind = counter_kind(fields.next().unwrap_or_default())?;
                let amount = self.amount(fields.next().unwrap_or_default())?;
                let conditions = match fields.next() {
                    None | Some("" | "no Condition") => Vec::new(),
                    Some(text) => {
                        let (params, _) = Params::parse(text);
                        let r = Reader::new("etbCounter", &params);
                        let conditions = self.conditions(&r, "")?;
                        r.finish()?;
                        conditions
                    }
                };
                let put = simple(Op::Act(crate::effects::enters_with(kind, amount)));
                let text = format!("{} enters with counters.", self.face.name);
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement::entering(itself, put, conditions, text)));
            }
            "ETBReplacement" => {
                let (layer, name) = (fields.next().unwrap_or_default(), fields.next().unwrap_or_default());
                let (how, zone, valid) = (fields.next(), fields.next(), fields.next());
                rules.replacements.push(Arc::new(self.enters_as(layer, name, how, zone, valid)?));
            }
            "CARDNAME enters the battlefield tapped." | "CARDNAME enters tapped." => {
                let tap = simple(Op::Act(crate::effects::enters_tapped()));
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement::entering(itself, tap, Vec::new(), raw.to_owned())));
            }
            "CARDNAME attacks each combat if able." | "CARDNAME attacks each turn if able." => {
                rules.kws = rules.kws.with(Kw::MustAttack);
            }
            "CARDNAME can't block." => rules.kws = rules.kws.with(Kw::CantBlock),
            "All creatures able to block CARDNAME do so." => rules.kws = rules.kws.with(Kw::Lure),
            "CARDNAME must be blocked if able." => rules.kws = rules.kws.with(Kw::MustBeBlocked),
            name if prevents(name).is_some() => {
                rules.kws = prevents(name).unwrap_or_default().iter().fold(rules.kws, |set, k| set.with(*k));
            }
            "You may choose not to untap CARDNAME during your untap step." => {
                rules.kws = rules.kws.with(Kw::MayStayTapped);
            }
            "Unblockable" | "CARDNAME can't be blocked." => rules.kws = rules.kws.with(Kw::Unblockable),
            "This spell can't be countered." | "CARDNAME can't be countered." => {
                let itself = Some(self.filter("Card.Self")?);
                let on = Occasion::Countered { card: itself };
                rules.replacements.push(Arc::new(Replacement::never(on, raw.to_owned())));
            }
            name => return Err(format!("keyword line {name}")),
        }
        Ok(())
    }
}

impl CardRules {
    fn set_enchant(&mut self, filter: Filter) -> Lowered<()> {
        if !matches!(filter.0.first().map(|a| &a.base), Some(Base::Player | Base::You | Base::Opponent)) {
            let target = TargetSpec {
                filter: filter.clone(),
                zone: Zone::Battlefield,
                min: Amount::Fixed(1),
                max: Amount::Fixed(1),
                unique: false,
            };
            self.spell = Some(Arc::new(Effect { target: Some(target), ..Effect::new(Op::AttachSource) }));
            self.enchant = Some(filter);
            return Ok(());
        }
        Err("keyword Enchant player".to_owned())
    }
}

impl Effect {
    fn new(op: Op) -> Self {
        Self { op, target: None, conditions: Vec::new(), unless: None, remember_targets: false, next: None }
    }
}

pub(crate) fn simple(op: Op) -> Arc<Effect> {
    Arc::new(Effect::new(op))
}

pub(crate) fn activated(cost: Cost, effect: Arc<Effect>, text: String) -> Activated {
    Activated {
        cost,
        effect,
        zone: Zone::Battlefield,
        discard_source: false,
        sorcery_speed: false,
        your_turn: false,
        per_turn: None,
        conditions: Vec::new(),
        cost_text: String::new(),
        text,
    }
}

pub(crate) fn alternative(base: Base) -> Alternative {
    Alternative { negated: false, base, props: Vec::new() }
}

/// Costs separate alternatives with `;` because `,` would end the argument elsewhere.
fn list(text: &str) -> String {
    text.replace(';', ",")
}

/// Java: `CardFactoryUtil.addReplacementEffect` for keywords that start like this.
fn prevents(text: &str) -> Option<&'static [Kw]> {
    Some(match text.strip_prefix("Prevent all ")?.strip_suffix(" CARDNAME.")? {
        "damage that would be dealt to" => &[Kw::PreventTo],
        "damage that would be dealt by" => &[Kw::PreventBy],
        "damage that would be dealt to and dealt by" => &[Kw::PreventTo, Kw::PreventBy],
        "combat damage that would be dealt to" => &[Kw::PreventCombatTo],
        "combat damage that would be dealt by" => &[Kw::PreventCombatBy],
        "combat damage that would be dealt to and dealt by" => &[Kw::PreventCombatTo, Kw::PreventCombatBy],
        _ => return None,
    })
}

pub(crate) fn evergreen(name: &str) -> Option<Kw> {
    Kw::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(name))
}

/// `Flying & First Strike`
pub(crate) fn keywords(text: &str) -> Lowered<KwSet> {
    text.split(" & ").map(str::trim).filter(|k| !k.is_empty()).try_fold(KwSet::EMPTY, |set, name| {
        let flag = match name.strip_prefix("HIDDEN ").unwrap_or(name) {
            "Unblockable" => Some(Kw::Unblockable),
            "CARDNAME can't block." => Some(Kw::CantBlock),
            "CARDNAME can't attack." => Some(Kw::CantAttack),
            "CARDNAME can't attack or block." => {
                return Ok(set.with(Kw::CantAttack).with(Kw::CantBlock));
            }
            "This card doesn't untap during your next untap step." => Some(Kw::StaysTapped),
            "All creatures able to block CARDNAME do so." => Some(Kw::Lure),
            "CARDNAME must be blocked if able." => Some(Kw::MustBeBlocked),
            plain if plain.starts_with("Prevent all ") => {
                let flags = prevents(plain).ok_or("granted keyword Prevent")?;
                return Ok(flags.iter().fold(set, |set, k| set.with(*k)));
            }
            "CARDNAME attacks each combat if able." | "CARDNAME attacks each turn if able." => Some(Kw::MustAttack),
            plain => evergreen(plain),
        };
        let first = || name.split([':', ' ']).next().unwrap_or(name);
        Ok(set.with(flag.ok_or_else(|| format!("granted keyword {}", first()))?))
    })
}

pub(crate) fn counter_kind(name: &str) -> Lowered<CounterKind> {
    Ok(match name {
        "P1P1" => CounterKind::P1P1,
        "M1M1" => CounterKind::M1M1,
        // these change the rules for whatever has them, or go on players
        "Any" | "ALL" | "SHIELD" | "STUN" | "FINALITY" | "LOYALTY" | "DEFENSE" | "POISON" | "ENERGY" | "RAD"
        | "TICKET" | "EachFromSource" | "AllColors" => return Err(format!("counter {name}")),
        _ if name.contains(',') || name.chars().any(|c| c.is_ascii_lowercase()) => {
            return Err(format!("counter {name}"));
        }
        _ if name.len() == 4 && name.starts_with(['P', 'M']) && name.ends_with(|c: char| c.is_ascii_digit()) => {
            return Err(format!("counter {name}"));
        }
        _ => CounterKind::Named(name.into()),
    })
}

pub(crate) fn zone(name: &str) -> Lowered<Zone> {
    Ok(match name {
        "Library" => Zone::Library,
        "Hand" => Zone::Hand,
        "Battlefield" => Zone::Battlefield,
        "Graveyard" => Zone::Graveyard,
        "Exile" => Zone::Exile,
        _ => return Err(format!("zone {name}")),
    })
}

/// `Upkeep`, `Main1,Main2`, `BeginCombat->EndCombat`. Java: `PhaseType.parseRange`.
pub(crate) fn phases(text: &str) -> Lowered<Vec<Phase>> {
    use Phase as P;
    let all = [P::Untap, P::Upkeep, P::Draw, P::Main1, P::BeginCombat, P::DeclareAttackers, P::DeclareBlockers];
    let all = all.into_iter().chain([P::CombatDamage, P::EndCombat, P::Main2, P::End, P::Cleanup]).collect::<Vec<_>>();
    let one = |name: &str| {
        Ok(match name.trim() {
            "Untap" => P::Untap,
            "Upkeep" => P::Upkeep,
            "Draw" => P::Draw,
            "Main1" => P::Main1,
            "BeginCombat" => P::BeginCombat,
            "Declare Attackers" => P::DeclareAttackers,
            "Declare Blockers" => P::DeclareBlockers,
            "EndCombat" => P::EndCombat,
            "Main2" => P::Main2,
            "Cleanup" => P::Cleanup,
            p if p.eq_ignore_ascii_case("End of Turn") => P::End,
            p => return Err(format!("phase {p}")),
        })
    };
    let mut out = Vec::new();
    for part in text.split(',') {
        if let Some((from, to)) = part.split_once("->") {
            let (from, to) = (one(from)?, if to.trim().is_empty() { P::Cleanup } else { one(to)? });
            out.extend(all.iter().copied().filter(|p| (from..=to).contains(p)));
        } else if part == "Main" {
            out.extend([P::Main1, P::Main2]);
        } else {
            out.push(one(part)?);
        }
    }
    Ok(out)
}

/// A list of zones where an ability works or that a move is about.
pub(crate) fn any_zones(text: &str) -> Lowered<Vec<Zone>> {
    let one = |name: &str| match name {
        "Command" => Ok(Zone::Command),
        "Stack" => Ok(Zone::Stack),
        name => zone(name),
    };
    text.split(',').map(|z| one(z.trim())).collect()
}

pub(crate) fn count_zone(body: &str) -> Option<(Zone, &str)> {
    [
        ("Valid ", Zone::Battlefield),
        ("ValidGraveyard ", Zone::Graveyard),
        ("ValidHand ", Zone::Hand),
        ("ValidLibrary ", Zone::Library),
        ("ValidExile ", Zone::Exile),
    ]
    .into_iter()
    .find_map(|(prefix, zone)| Some((zone, body.strip_prefix(prefix)?)))
}

/// `G`, `C`, `Any`, `Combo R G`, `Combo Any`
pub(crate) fn mana_kinds(text: &str) -> Option<u8> {
    let letter =
        |s: &str| Some(if s == "C" { COLORLESS_MANA } else { Colors::from_name(s).filter(|c| c.count() == 1)?.0 });
    match text.strip_prefix("Combo ") {
        _ if text == "Any" || text == "Combo Any" => Some(ANY_COLOR),
        Some(list) => list.split(' ').map(letter).try_fold(0, |all, k| Some(all | k?)),
        None if text.len() == 1 => letter(text),
        None => None,
    }
}
