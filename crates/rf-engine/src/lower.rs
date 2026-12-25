//! Translates loaded scripts into [`crate::rules`].
//!
//! Every parameter has to be read by something here. One that is left over means the engine
//! would ignore part of the card, so the card is rejected and the parameter named.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use rf_cards::ability::{Ability, AbilityKind, SVar, StaticAbility};
use rf_cards::compile::{Card, Face};
use rf_cards::cost::Cost as ScriptCost;
use rf_cards::editions::Border;
use rf_cards::expr::Expr;
use rf_cards::filter::{Alternative as ScriptAlternative, Filter as ScriptFilter};
use rf_cards::keyword::{KeywordArgs, KeywordCost, KeywordLine};
use rf_cards::mana::{Colors, ManaSymbol};
use rf_cards::params::Params;
use rf_cards::types::{TypeChange, TypeLists};
use rf_cards::{ApiType, CoreType, Keyword, ReplacementType, StaticMode, Supertype, TriggerType};

use crate::amounts::{self, Measured, Stat};
use crate::crew::Ridden;
use crate::effects::chance;
use crate::filters::Fact;
use crate::looks::Look;
use crate::protection::prevention;
use crate::replace::{Occasion, Replacement};
use crate::rules::{
    Activated, Affected, Alt, Alternative, Amount, Base, CardRules, Cmp, ColorChange, Condition, Cost, Count,
    CounterKind, Deed, Defined, Duration, Effect, Enters, Event, Extra, Filter, Fold, Fresh, Group, Kw, KwSet, MathOp,
    Measure, Milestone, Modifiers, OfCards, Op, Pay, PaysWith, Phase, PlayerFold, PlayerTrait, Price, Prop, Shared,
    Spent, Static, Tag, TargetLimit, TargetSpec, Trait, Trigger, Unless, Use, Whose, Zone,
};
use crate::state::Paid;

mod costs;
mod extras;

use crate::statics::{Law, Rule};
use crate::watched::{Key, Test, zones_of};
pub(crate) use costs::mana_kinds;

/// Why a card cannot be used yet, as `kind detail`.
pub type Missing = String;
pub(crate) type Lowered<T> = Result<T, Missing>;

/// Says that [`Tokens`] is asked for a card and not a token.
pub const CARD: &str = "card:";

/// Finds the rules of a token script by name, or those of a card after [`CARD`].
pub type Tokens<'a> = &'a dyn Fn(&str) -> Lowered<Arc<CardRules>>;

pub fn lower(card: &Card, types: &TypeLists, tokens: Tokens<'_>) -> Result<CardRules, Vec<Missing>> {
    crate::faces::lower(card, types, tokens)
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
    "CasualtyPaid",
    "EnergyToPay",
    "ModsThisTurn",
    "CascadeX",
    "TgtNum",
    "StormCount",
    "SquadAmount",
    "ReplicateAmount",
    "PhySpent",
    "RampageCount",
];

const ROMAN: [&str; 10] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];

/// Parameters that only matter to people or to Forge's own AI.
pub fn is_cosmetic(key: &str) -> bool {
    key.contains("Desc")
        || key.starts_with("AI")
        || key.ends_with("Prompt")
        || key.ends_with("Title")
        || matches!(key, "Secondary" | "IsCurse" | "SacMessage" | "Image" | "NonBasicSpell" | "NoReveal" | "Reveal")
}

/// Parameters that scripts have and that Java reads nowhere for such a line, so they do nothing there
/// either. The first part is empty if that is so for every line.
const UNREAD: &[(&str, &str)] = &[
    // only Forge's AI looks at it
    ("", "UnlessAI"),
    // only achievements look at it
    ("", "Ultimate"),
    // keeps effects that change words away from this one, and none of those are known here
    ("", "LockInText"),
    // `Charm` reads what each of its modes costs
    ("", "Pawprint"),
    // `TokenEffect` and `ImmediateTriggerEffect` never ask for these
    ("DigUntil", "ValidPlayer"),
    ("Token", "Destination"),
    ("Token", "EffectZone"),
    ("ImmediateTrigger", "Defined"),
    ("Play", "Mandatory"),
    ("DealDamage", "CounterNum"),
    // only for the text that people see
    ("ChooseCard", "ChoiceTitleAppend"),
    ("ChooseCard", "OrString"),
    ("AttackerBlockedByCreature", "ValidBlocked"),
    ("Attacks", "Mandatory"),
    ("Attacks", "TargetMin"),
    ("Attacks", "TargetMax"),
    ("Attacks", "ValidSource"),
    ("CantSacrifice", "ActiveZones"),
    // it is `EffectZone$`
    ("Continuous", "ActivationZone"),
    // a permanent that is cast goes to the battlefield anyway
    ("Play", "Destination"),
    // `RevealEffect` has `Optional$`
    ("Reveal", "OptionalDecider"),
    // `EffectEffect` reads none of these
    ("Effect", "AddSVar"),
    ("Effect", "AffectedZone"),
    ("Effect", "Amount"),
    ("Effect", "CounterType"),
    ("Effect", "CounterNum"),
    ("Effect", "Execute"),
    // only what people are asked
    ("Draw", "OrString"),
    // it is `NumCards$`
    ("Draw", "Amount"),
    // triggers look at `TriggerZones$`, and without it they are there in every zone
    ("DamageDoneOnce", "ActiveZones"),
    // only `PlayerMustAttack` asks who attacks
    ("MustAttack", "ValidPlayer"),
    // a restriction on using an ability, which nobody does with a part of a trigger
    ("Token", "ActivationPhases"),
    ("CastWithFlash", "AffectedZone"),
    ("ChangeZone", "Amount"),
    // only writes into the log of the game
    ("Cleanup", "Log"),
    ("Effect", "OneOff"),
    ("Nothing", "Defined"),
    // what the question says
    ("Sacrifice", "OrString"),
    // shows them to everybody once more
    ("Sacrifice", "ShowSacrificedCards"),
    ("TargetOnly", "Choices"),
    ("TargetOnly", "Mandatory"),
    ("ChangeZone", "AnyNumber"),
    ("ChangeZone", "ChoiceZone"),
    ("ChangeZone", "NumCards"),
    ("ChangeZoneAll", "ChangeNum"),
    ("ChangeZoneAll", "Random"),
    // only an ability that is activated has loyalty to pay. Urza, Academy Headmaster has it on a part of one
    ("ChangeZoneAll", "Planeswalker"),
    ("ChangeZoneAll", "Ultimate"),
    ("DealDamage", "CombatDamage"),
    ("DelayedTrigger", "Stackable"),
    ("DestroyAll", "Hidden"),
    ("DestroyAll", "Zone"),
    ("Discard", "Mandatory"),
    ("Effect", "Affected"),
    ("Effect", "sVars"),
    ("LandPlayed", "ValidActivatingPlayer"),
    ("LoseLife", "NumCards"),
    ("Mill", "Mode"),
    ("Moved", "EffectZone"),
    ("MustAttack", "AffectedZone"),
    ("Play", "RememberObjects"),
    ("PreventDamage", "CombatDamage"),
    ("Pump", "CounterNum"),
    ("Pump", "ValidCard"),
    ("PutCounter", "DividedUpTo"),
    ("PutCounter", "Mandatory"),
    // Hurkyl's Final Meditation means only itself by this. `CostAdjustment.adjust` looks at what is on the
    // battlefield, on the stack and in the command zone and at the card itself, and `checkRequirement` does
    // not ask for `Affected`. So while it is on the stack every other spell costs more as well.
    ("RaiseCost", "Affected"),
    ("Repeat", "Mandatory"),
    ("Sacrifice", "Mode"),
    ("Sacrifice", "ValidCard"),
    ("SpellCast", "EffectZone"),
    ("SpellCast", "OrderDuplicates"),
    ("Taps", "ValidActivatingPlayer"),
    ("TargetOnly", "staticAbilities"),
    ("Untap", "AddSVar"),
];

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

    pub(crate) fn what(&self) -> &str {
        &self.what
    }

    pub(crate) fn get(&self, key: &str) -> Option<&'a str> {
        let (key, value) = self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?;
        self.read.borrow_mut().push(key);
        Some(value)
    }

    /// Looks at a parameter without saying that it is dealt with.
    pub(crate) fn peek(&self, key: &str) -> Option<&'a str> {
        self.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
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
        let unread = |key: &str| {
            let here = |(what, k): &&(&str, &str)| what.is_empty() || *what == self.what && k.eq_ignore_ascii_case(key);
            UNREAD.iter().filter(here).any(|(_, k)| k.eq_ignore_ascii_case(key))
        };
        match self.params.iter().find(|(k, _)| !read.contains(k) && !is_cosmetic(k) && !unread(k)) {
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

    /// With everything that shares a color, if the effect says so.
    fn radiant(&self, d: Lowered<Defined>) -> Lowered<Defined> {
        // `Pump` does it on its own, for other cards than its targets
        if self.r.what != "Pump" && self.r.get("Radiance").is_some() {
            d.map(|d| Defined::Radiant(Box::new(d)))
        } else {
            d
        }
    }

    /// `Defined$`, or the targets, or else `default`. Some effects look at `Defined$` first.
    pub fn defined_or_targets(&self, default: &str) -> Lowered<Defined> {
        self.mark();
        self.radiant(match self.r.get("Defined") {
            Some(d) => self.lower.defined_with(d, self.targets),
            None if self.targets => Ok(Defined::Targets),
            None => self.lower.defined(default),
        })
    }

    /// The targets or `Defined$`, if there are any.
    pub fn whose(&self) -> Lowered<Option<Defined>> {
        self.mark();
        match (self.targets, self.r.get("Defined")) {
            (
                true,
                None | Some("Targeted" | "TargetedPlayer" | "TargetedCard" | "ThisTargetedCard" | "ThisTargetedPlayer"),
            ) => self.radiant(Ok(Defined::Targets)).map(Some),
            // some effects ask for `Defined$` first; the others would ignore it
            (true, Some(d)) if matches!(self.r.what.as_str(), "Draw" | "GainLife" | "Goad") => {
                self.lower.defined_with(d, true).map(Some)
            }
            (true, Some(d)) => Err(format!("param {} Defined$ {d} with targets", self.r.what)),
            (false, d) => d.map(|d| self.radiant(self.lower.defined_list(d))).transpose(),
        }
    }

    /// For effects that Forge lets the targets decide even if there is a `Defined$`.
    pub fn targets_first(&self, default: &str) -> Lowered<Defined> {
        if self.targets {
            self.r.get("Defined");
            self.mark();
            return self.radiant(Ok(Defined::Targets));
        }
        self.who(default)
    }

    /// For effects that Forge lets `Defined$` decide even if there are targets.
    pub fn defined_first(&self, default: &str) -> Lowered<Defined> {
        match self.r.get("Defined") {
            Some(d) => {
                self.mark();
                if d.contains(" & ") { self.lower.defined_list(d) } else { self.lower.defined_with(d, self.targets) }
            }
            None => self.who(default),
        }
    }

    /// Like [`Aim::who`] for an effect that has another name for `Defined$`.
    pub fn who_of(&self, key: &str, default: &str) -> Lowered<Defined> {
        self.mark();
        match (self.r.get(key), self.targets) {
            (Some(d), _) => self.lower.defined_with(d, self.targets),
            (None, true) => Ok(Defined::Targets),
            (None, false) => self.lower.defined(default),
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
    /// Whether this is what a delayed trigger does.
    pub(crate) recalls: bool,
    /// Inside an `ImmediateTrigger`, whose ability still knows the event that led to it.
    pub(crate) reflexive: bool,
    /// How many abilities give the one that is being translated. With any, it is for other cards,
    /// so its text is not about this one.
    pub(crate) giving: u8,
    /// The given ability that is being translated, by where its script is, as long as nothing else can be the one
    /// that resolves.
    pub(crate) inside: usize,
    /// Numbers that are announced as a cost is paid, which are its X.
    pub(crate) x_names: &'a [&'a str],
    /// Whether the triggered ability has an X of its own, which is chosen as it resolves.
    pub(crate) own_x: bool,
    /// The trigger whose effect made the delayed trigger that is being translated.
    pub(crate) spawner: Option<TriggerType>,
    /// Whether a filter is for copies that Java made of cards earlier, such as of the lands that were played this turn.
    pub(crate) of_copies: bool,
}

impl<'a> Lower<'a> {
    pub(crate) fn new(face: &'a Face, types: &'a TypeLists, tokens: Tokens<'a>) -> Self {
        Self {
            face,
            types,
            tokens,
            trigger: None,
            replacing: None,
            replaces_self: false,
            in_effect: false,
            recalls: false,
            reflexive: false,
            giving: 0,
            inside: 0,
            x_names: &[],
            own_x: false,
            spawner: None,
            of_copies: false,
        }
    }

    /// For a filter that Java applies to copies of cards.
    pub(crate) fn of_copies(self) -> Self {
        Self { of_copies: true, ..self }
    }

    pub(crate) fn script(self) -> &'a Face {
        self.face
    }

    /// A filter with one more property in every alternative.
    pub(crate) fn filter_with(self, text: &str, prop: Prop) -> Lowered<Filter> {
        let mut filter = self.filter(text)?;
        filter.0.iter_mut().for_each(|a| a.props.push((false, prop.clone())));
        Ok(filter)
    }

    /// For an ability that another one gives. One that ends up giving itself again cannot be
    /// written out in full.
    pub(crate) fn giving(self) -> Lowered<Self> {
        if self.giving >= 6 {
            return Err("ability that gives itself".to_owned());
        }
        Ok(Self { giving: self.giving + 1, inside: 0, ..self })
    }

    /// Whether something of this name gives itself, so that it can take what resolves.
    pub(crate) fn gives_itself(self, name: &str) -> bool {
        self.inside != 0 && self.svar(name).is_some_and(|s| std::ptr::from_ref(s).addr() == self.inside)
    }

    /// The same for lines that something stands for.
    pub(crate) fn with_face<'b>(self, face: &'b Face) -> Lower<'b>
    where
        'a: 'b,
    {
        Lower { face, ..self }
    }

    pub(crate) fn svar(self, name: &str) -> Option<&'a SVar> {
        self.face.svars.get(name)
    }

    /// `CARDNAME` stays in the text of an ability that other cards get.
    pub(crate) fn text(self, text: Option<&str>) -> String {
        let text = text.unwrap_or_default();
        if self.giving > 0 {
            return text.to_owned();
        }
        text.replace("CARDNAME", &self.face.name).replace("NICKNAME", nickname(&self.face.name))
    }

    /// The text of a triggered ability. "ABILITY" in it stands for what the effect says that it does: its modes, or its
    /// own words. Java: `Trigger.replaceAbilityText`
    fn trigger_text(self, r: &Reader<'_>) -> String {
        let text = self.text(r.get("TriggerDescription"));
        if !text.contains("ABILITY") {
            return text;
        }
        match r.peek("Execute").and_then(|name| self.says(name)) {
            Some(what) => text.replace("ABILITY", self.text(Some(&what)).trim_end_matches('.')),
            None => text.replace(", ABILITY", "").replace("ABILITY", "").trim().to_owned(),
        }
    }

    /// What the effect of this name says that it does, from a small letter: the modes to choose from if there are any
    /// in it, or the first words that it or what follows has.
    fn says(self, name: &str) -> Option<String> {
        let (mut own, mut next) = (None, Some(name));
        // scripts are short: this only ends what would go round in a circle
        for _ in 0..8 {
            let Some(SVar::Ability(a)) = next.and_then(|name| self.face.svars.get(name)) else { break };
            if let Some(modes) = a.params.get("Choices").filter(|_| a.api == ApiType::Charm) {
                let max = a.params.get("CharmNum").unwrap_or("1");
                let min = a.params.get("MinCharmNum").unwrap_or(max);
                let word = |n: &str| match n {
                    "1" => "one".to_owned(),
                    "2" => "two".to_owned(),
                    "3" => "three".to_owned(),
                    n if n.parse::<u32>().is_ok() => n.to_owned(),
                    _ => "any number".to_owned(),
                };
                let modes: Vec<String> =
                    modes.split(',').map(|m| self.description(m).trim_end_matches('.').to_owned()).collect();
                let choose = match (min, max) {
                    (min, max) if min == max => word(max),
                    ("0", max) => format!("up to {}", word(max)),
                    (min, _) => format!("{} or more", word(min)),
                };
                return Some(format!("choose {choose} \u{2014} {}", modes.join("; or ")));
            }
            own = own.or_else(|| a.params.get("SpellDescription"));
            next = a.params.get("SubAbility").or_else(|| a.params.get("Execute"));
        }
        let own = own?.trim();
        let first = own.chars().next()?;
        // a name keeps its capital
        Some(if own.starts_with("CARDNAME") || own.starts_with("NICKNAME") {
            own.to_owned()
        } else {
            format!("{}{}", first.to_lowercase(), &own[first.len_utf8()..])
        })
    }

    /// The card without any abilities.
    pub(crate) fn blank(self) -> CardRules {
        let f = self.face;
        // Java: `CardType.addAll` forgets subtypes that it does not know, such as Child
        let mut types = f.types.clone();
        types.drop_unfit_subtypes(self.types);
        CardRules {
            pays_with: PaysWith::default(),
            name: f.name.clone(),
            mana_cost: f.mana_cost.clone(),
            colors: f.colors,
            types: Arc::new(types),
            power: f.power.as_ref().map_or(0, |s| s.base),
            toughness: f.toughness.as_ref().map_or(0, |s| s.base),
            sized: f.power.is_some() || f.toughness.is_some(),
            kws: KwSet::EMPTY,
            no_creature: None,
            named: Vec::new(),
            spell: None,
            cast_only: Vec::new(),
            extra_cost: Cost::default(),
            optional: Vec::new(),
            announced: Vec::new(),
            announced_words: Vec::new(),
            chooses: None,
            one_of: Vec::new(),
            gift: None,
            activated: Vec::new(),
            triggers: Vec::new(),
            statics: Vec::new(),
            replacements: Vec::new(),
            enters: Vec::new(),
            loyalty: None,
            chapters: 0,
            opening: Vec::new(),
            enchant: None,
            splice: None,
            intensity: 0,
            works_elsewhere: false,
            oracle: f.oracle.replace("\\n", "\n"),
            needs_decks: needs_decks(f),
            lights: f.attraction_lights.clone(),
            other_lights: f
                .variants
                .iter()
                .map(|(_, v)| v.attraction_lights.clone())
                .filter(|l| !l.is_empty())
                .collect(),
            roll_hint: match f.svars.get("AIRollPlanarDieParams") {
                Some(SVar::Text(text)) => Some(Arc::from(text.as_str())),
                _ => None,
            },
            ..CardRules::default()
        }
    }

    pub(crate) fn face(self) -> Result<CardRules, Vec<Missing>> {
        let f = self.face;
        let (mut missing, mut rules) = (Vec::new(), self.blank());
        rules.remembers_battlefield =
            f.svars.iter().any(
                |(_, v)| matches!(v, SVar::Expr(e) if [amounts::LAST_STATE, amounts::LAST_GRAVES].iter().any(|s| e.body.trim_start().starts_with(s))),
            ) || mentions(f, "Count$Presence_");
        for t in &f.types.core {
            use CoreType as T;
            if matches!(t, T::Conspiracy | T::Scheme | T::Vanguard) {
                missing.push(format!("type {t}"));
            }
        }
        if f.mana_cost.as_ref().is_some_and(|m| m.symbols.contains(&ManaSymbol::X)) {
            match self.worked_out_x() {
                Ok(x) => rules.extra_cost.x = x,
                Err(e) => missing.push(e),
            }
        }
        missing.extend(crate::faces::same_variants(f).err());
        let mut note = |r: Lowered<()>| missing.extend(r.err());
        for k in &f.keywords {
            note(self.named_keyword(k, &mut rules));
        }
        for a in &f.abilities {
            note(self.ability(a, &mut rules));
        }
        for t in &f.triggers {
            let lowered = self.trigger(t).map(|mut t| {
                // Java has one ability for all triggers that name it
                let same = rules
                    .triggers
                    .iter()
                    .find(|u| u.name == t.name && format!("{:?}", u.effect) == format!("{:?}", t.effect));
                if let Some(first) = same {
                    t.effect = Arc::clone(&first.effect);
                }
                rules.triggers.push(Arc::new(t));
            });
            note(lowered);
        }
        for s in &f.statics {
            if s.modes[..] == [StaticMode::OptionalCost] && s.params.get("ValidCard") == Some("Card.Self") {
                note(self.optional_cost(s, &mut rules));
            } else if s.modes == [StaticMode::AlternativeCost] && crate::ways::is_own_cost(s) {
                note(crate::ways::alternative_cost(self, s).map(|way| rules.ways.push(Arc::new(way))));
                if let Some(f) = s.params.get("ManaRestriction") {
                    let only = |source| {
                        let rule = Rule::ManaFrom { source, others: false, other_cost: true };
                        Static::Law(Law { rule, conditions: Vec::new(), zones: None, ignore: None })
                    };
                    note(self.filter(f).map(|f| rules.statics.push(Arc::new(only(f)))));
                }
            } else {
                note(self.static_ability(s).map(|s| rules.statics.extend(s.into_iter().map(Arc::new))));
            }
        }
        for r in &f.replacements {
            if !self.special_replacement(r, &mut rules) {
                note(self.replacement(r).map(|r| rules.replacements.push(Arc::new(r))));
            }
        }
        if f.keywords.iter().any(|k| k.keyword == Some(Keyword::Cipher)) {
            let encode = simple(Op::Act(Arc::new(crate::effects::cipher::Encode)));
            rules.spell = rules.spell.take().map(|spell| spell.then(&encode));
        }
        if f.keywords.iter().any(|k| k.keyword == Some(Keyword::Epic)) {
            note(self.epic().map(|last| rules.spell = rules.spell.take().map(|spell| spell.then(&last))));
        }
        if f.keywords.iter().any(|k| k.keyword == Some(Keyword::Paradigm)) {
            note(self.paradigm().map(|last| rules.spell = rules.spell.take().map(|spell| spell.then(&last))));
        }
        if let Some(loyalty) = &f.loyalty {
            rules.loyalty = self.amount(loyalty).ok();
            let own = self.amount(loyalty).and_then(|n| self.enters_with_own(CounterKind::Loyalty, n));
            note(own.map(|r| rules.replacements.push(Arc::new(r))));
        }
        // it can only be cast from a graveyard and is exiled then. Java: `CardFactoryUtil.setupVengeanceAbility`
        rules.aftermath |= f.types.has_subtype("Vengeance");
        if f.types.is(CoreType::Battle) {
            note(self.battle(&mut rules));
        }
        if rules.chapters > 0 && f.types.has_subtype("Saga") {
            let lore = self.enters_with_own(CounterKind::Lore, Amount::Fixed(1));
            if f.keywords.iter().any(|k| k.keyword == Some(Keyword::ReadAhead)) {
                rules.enters.push(Enters::ReadAhead);
            } else {
                note(lore.map(|r| rules.replacements.push(Arc::new(r))));
            }
        }
        rules.complete();
        if let Some((cost, kind)) = rules.mummy.take() {
            let ability = crate::ways::mummy(&rules, cost, kind);
            rules.activated.push(Arc::new(ability));
        }
        if let Some(small) = rules.prototype.take() {
            rules.faces.push(Arc::new(crate::ways::prototype(&rules, &small)));
        }
        if missing.is_empty() && rules.ways.iter().any(|w| w.alt == Alt::Bestow) {
            match crate::ways::bestowed(&rules, self) {
                Ok(aura) => rules.faces.push(Arc::new(aura)),
                Err(m) => missing.push(m),
            }
        }
        if missing.is_empty() { Ok(rules) } else { Err(missing) }
    }

    pub(crate) fn is_called(self, name: &str) -> bool {
        self.face.name == name
    }

    /// The rules of any card, by name.
    pub(crate) fn card(self, name: &str) -> Lowered<Arc<CardRules>> {
        (self.tokens)(&format!("{CARD}{name}"))
    }

    /// The rules of a card, or of its rebalanced version if there is one.
    pub(crate) fn balanced_card(self, name: &str) -> Lowered<Arc<CardRules>> {
        match self.card(&format!("A-{name}")) {
            Err(missing) if missing == format!("token {CARD}A-{name}") => self.card(name),
            found => found,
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

    /// The question about an announced number: what is paid that often, or else what the script calls it.
    fn how_many(&self, name: &str, title: Option<&str>) -> Option<String> {
        let often = self.face.statics.iter().find(|s| s.params.get("Amount") == Some(name));
        let cost = often.and_then(|s| s.params.get("Cost")).and_then(|c| rf_cards::mana::ManaCost::parse(c).ok());
        match cost {
            Some(cost) => Some(format!("How many times to pay {cost}?")),
            None => title.map(|t| format!("{}?", crate::describe::capital(t.trim_end_matches(['.', '?'])))),
        }
    }

    /// The numbers besides X that its player names before they cast the spell.
    pub(crate) fn announced(&self) -> Vec<&'a str> {
        let spells = self.face.abilities.iter().filter(|a| a.kind == AbilityKind::Spell);
        let names = spells.filter_map(|a| a.params.get("Announce")).flat_map(|names| names.split(','));
        names.filter(|name| *name != "X").collect()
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
        if self.x_names.contains(&text) {
            return Ok(Amount::Count(Box::new(Count::XPaid)));
        }
        if let Some(i) = self.announced().iter().position(|name| *name == text) {
            let i = u8::try_from(i).ok().filter(|i| *i < 2).ok_or("param Announce of many")?;
            return Ok(Amount::Count(Box::new(Count::Extra(Extra::Announced(i)))));
        }
        if text == "CostCountersRemoved" {
            return Ok(Amount::Count(Box::new(Count::CountersPaid)));
        }
        // Java: `AbilityUtils.calculateAmount` takes a name that nobody has explained for zero, so the second ability of
        // Dyfed, the Guiding Hand never untaps anything
        let takes_x = |a: &Ability| a.params.get("Cost").is_some_and(|c| c.starts_with("SubCounter<X/LOYALTY"));
        if text == "X" && self.svar("X").is_none() && self.face.abilities.iter().any(takes_x) {
            return Ok(Amount::Fixed(0));
        }
        if text == "AFLifeLost" {
            return Ok(Amount::Count(Box::new(Count::LifeLostThisWay)));
        }
        let counted = ["EvenResults", "OddResults", "DifferentResults", "Doubles", "MaxRolls"];
        if matches!(text, "Wins" | "Losses" | "VoteNum" | "Votes") || counted.contains(&text) {
            return Ok(Amount::Count(Box::new(Count::Var(text.to_owned(), None))));
        }
        // effects write their results to these, whatever the script says
        if text == "PreventedDamage" && self.in_effect {
            return Ok(Amount::Count(Box::new(Count::Prevented)));
        }
        if COMPUTED.contains(&text) && !self.is_named_by_effect(text) {
            return Err(format!("amount {text}"));
        }
        if self.is_named_by_effect(text) {
            let otherwise = match self.face.svars.get(text) {
                Some(SVar::Number(n)) => Some(Amount::Fixed(*n)),
                Some(SVar::Expr(e)) => Some(self.expr(e)?),
                _ => None,
            };
            return Ok(Amount::Count(Box::new(Count::Var(text.to_owned(), otherwise))));
        }
        match self.face.svars.get(text) {
            Some(SVar::Number(n)) => Ok(Amount::Fixed(*n)),
            Some(SVar::Expr(e)) => self.expr(e),
            Some(_) => Err(format!("amount {text}")),
            None => self.expr(&Expr::parse(text).ok_or_else(|| format!("amount {text}"))?),
        }
    }

    /// `Result/Minus.Noted` for an effect that stores it. Java: `StoreSVarEffect`, which asks
    /// `AbilityUtils.xCount`, and that knows neither a plain number, which is how dice leave their
    /// result, nor anything that is not a count. It takes those for zero.
    pub(crate) fn count_svar(self, text: &str) -> Lowered<Amount> {
        let (name, math) = text.split_once('/').map_or((text, None), |(n, m)| (n, Some(m)));
        let by_dice = |a: &Ability| {
            ["ResultSVar", "ChosenSVar", "OtherSVar", "ExcessSVar"].iter().any(|k| a.params.get(k) == Some(name))
        };
        let of_svar = |v: &SVar| matches!(v, SVar::Ability(a) if by_dice(a));
        let stores = |v: &SVar| {
            let here = |a: &Ability| a.api == ApiType::StoreSVar && a.params.get("SVar") == Some(name);
            matches!(v, SVar::Ability(a) if here(a))
        };
        let value = if self.face.abilities.iter().any(by_dice) || self.face.svars.iter().any(|(_, v)| of_svar(v)) {
            Amount::Fixed(0)
        } else if self.face.svars.iter().any(|(_, v)| stores(v)) {
            // what another effect of this kind has stored is a plain number that it knows
            self.amount(name)?
        } else {
            match self.face.svars.get(name) {
                Some(SVar::Number(_)) => self.amount(name)?,
                // another effect of the card stores it as a number
                None if self.is_named_by_effect(name) => self.amount(name)?,
                Some(SVar::Expr(e)) if ["Count", "Number"].contains(&e.source.as_str()) => self.amount(name)?,
                // not a count: it looks for cards in the zones that it names, and it names none
                Some(SVar::Expr(e)) if e.source == "TriggeredCard" => Amount::Fixed(0),
                _ => return Err(format!("value StoreSVar Expression$ {text}")),
            }
        };
        match math {
            None => Ok(value),
            Some(op) => Ok(Amount::Math(Box::new(value), vec![self.math(op)?])),
        }
    }

    /// Whether some effect of this card writes a number under this name.
    fn is_named_by_effect(self, name: &str) -> bool {
        let keys = ["ResultSVar", "ChosenSVar", "OtherSVar", "ExcessSVar"];
        let writes = |a: &Ability| {
            let rolled = |c: &str| c.contains("RollDice<") && c.contains(&format!("/{name}>"));
            keys.iter().any(|k| a.params.get(k) == Some(name))
                || a.params.get("Cost").is_some_and(rolled)
                || a.api == ApiType::StoreSVar && a.params.get("SVar") == Some(name)
                || name == "X" && chance::counts_flips(a)
                || a.api == ApiType::PutSticker && ["StickerUniqueVowels", "StickersPlaced"].contains(&name)
        };
        let by_svar = |v: &SVar| matches!(v, SVar::Ability(a) if writes(a));
        self.face.abilities.iter().any(writes) || self.face.svars.iter().any(|(_, v)| by_svar(v))
    }

    pub(crate) fn expr(self, e: &Expr) -> Lowered<Amount> {
        let missing = || format!("count {}", e.head());
        if e.scope.as_deref() == Some("Spawner") && self.reflexive {
            return self.expr(&Expr { scope: None, ..e.clone() });
        }
        if let Some(amount) = self.scoped(e)? {
            return Ok(amount);
        }
        // about the mana for the spell that the source was, whatever ability asks
        if e.scope.as_deref() == Some("CastSA")
            && e.source == "Count"
            && e.operators.is_empty()
            && let Some(Amount::Count(c)) = self.spent(&e.body)?
            && let Count::AtLeast(Amount::Count(spent), n, yes, no) = *c
            && let Count::SpentOnThis(what) = *spent
        {
            let spent = Amount::Count(Box::new(Count::SpentToCast(what)));
            return Ok(Amount::Count(Box::new(Count::AtLeast(spent, n, yes, no))));
        }
        // about the cards that the spell was paid with
        if e.scope.as_deref() == Some("CastSA")
            && e.operators.is_empty()
            && let Some(how) = paid(&e.source)
            && let Some(amount) = self.measure_of(Defined::PaidWhenCast(how), &e.body)
        {
            return amount;
        }
        // whether the spell that it was is asked about that, or the card, is the same here. A card that was not cast,
        // such as a Katara that came back from exile, has no such spell: `AbilityUtils.adjustTriggerContext` leaves
        // the words as they are and Java counts 0 (recording rec-p6100, game 91, where she draws and discards nothing)
        if e.scope.as_deref() == Some("CastSA") && e.body.starts_with("OptionalGenericCostPaid.") {
            let cast = self.filter("Card.wasCast")?;
            let inner = self.expr(&Expr { scope: None, ..e.clone() })?;
            return Ok(Amount::Count(Box::new(Count::SourceIs(cast, inner, Amount::Fixed(0)))));
        }
        if e.scope.is_some() || e.operators.len() > 1 {
            return Err(missing());
        }
        let count = |c| Ok(Amount::Count(Box::new(c)));
        let simple = || match e.source.as_str() {
            "SVar" => self.amount(&e.body),
            "Number" => self.amount(e.body.trim()),
            "Count" => {
                if let Some((zone, rest)) = count_zone(&e.body) {
                    match rest.split_once('$') {
                        None => count(Count::Cards(zone, self.filter(rest)?)),
                        Some((f, "GreatestPower" | "GreatestCardPower")) if zone == Zone::Battlefield => {
                            count(Count::GreatestPower(self.filter(f)?))
                        }
                        Some(_) => self.zone_count(&e.body).unwrap_or_else(|| Err(missing())),
                    }
                } else if let Some(amount) = self.zone_count(&e.body) {
                    amount
                } else if let Some(("Kicked", rest)) = e.body.split_once('.') {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    count(Count::Kicked(self.amount(yes)?, self.amount(no)?))
                } else if let Some(("Morbid", rest)) = e.body.split_once('.') {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    count(Count::Morbid(self.amount(yes)?, self.amount(no)?))
                } else if e.body.starts_with("DraftNotes") {
                    // nobody takes notes in a draft that did not happen
                    Ok(Amount::Fixed(0))
                } else if let Some((name @ ("OptionalGenericCostPaid" | "Bargain" | "Bargained" | "Teamwork"), rest)) =
                    e.body.split_once('.')
                {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    let extra = match name {
                        "Bargain" | "Bargained" => Extra::Bargain,
                        "Teamwork" => Extra::Teamwork,
                        _ => Extra::Generic,
                    };
                    let paid = Amount::Count(Box::new(Count::Extra(extra)));
                    count(Count::AtLeast(paid, 1, self.amount(yes)?, self.amount(no)?))
                } else if let Some((what, rest)) = e.body.split_once('.')
                    && (what.starts_with("wasCastFrom")
                        || matches!(what, "Escaped" | "Foretold" | "Freerunning" | "Madness"))
                {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    let name = what[..1].to_lowercase() + &what[1..];
                    let filter = self.filter(&format!("Card.{name}"))?;
                    count(Count::SourceIs(filter, self.amount(yes)?, self.amount(no)?))
                } else if let Some((name @ ("AltCost" | "Emerged"), rest)) = e.body.split_once('.') {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    let cast = Prop::CastFor(if name == "AltCost" { Alt::AltCost } else { Alt::Emerge });
                    let filter = self.filter_with("Card", cast)?;
                    count(Count::SourceIs(filter, self.amount(yes)?, self.amount(no)?))
                } else if let Some((name @ ("IfCastInOwnMainPhase" | "InOwnMainPhase"), rest)) = e.body.split_once('.')
                {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    let (yes, no) = (self.amount(yes)?, self.amount(no)?);
                    let main = Amount::Count(Box::new(Count::OwnMain));
                    let now = Count::AtLeast(main, 1, yes, no.clone());
                    if name == "InOwnMainPhase" {
                        count(now)
                    } else {
                        count(Count::SourceIs(self.filter("Card.wasCast")?, Amount::Count(Box::new(now)), no))
                    }
                } else if let Some(choice) = self.choosing(&e.body)? {
                    count(choice)
                } else if let Some((word, rest)) = e.body.split_once('.')
                    && let Ok(c) = self.named_condition(word)
                {
                    let (yes, no) = rest.split_once('.').ok_or_else(missing)?;
                    count(choose(c, self.amount(yes)?, self.amount(no)?))
                } else if let Some(rest) = e.body.strip_prefix("Compare ") {
                    let mut parts = rest.splitn(3, '.');
                    let (Some(test), Some(yes), Some(no)) = (parts.next(), parts.next(), parts.next()) else {
                        return Err(missing());
                    };
                    let (a, against) = test.split_once(' ').ok_or_else(missing)?;
                    let (cmp, b) = self.compare(against)?;
                    count(Count::Compare { a: self.amount(a)?, cmp, b, yes: self.amount(yes)?, no: self.amount(no)? })
                } else if e.body == "CardCounters.ALL" {
                    count(Count::AllSourceCounters)
                } else if let Some(("CardCounters", kind)) = e.body.split_once('.') {
                    count(Count::SourceCounters(counter_kind(kind)?))
                } else {
                    match e.body.as_str() {
                        // the X of the spell that was cast, not of the card that noticed
                        "xPaid" if self.trigger == Some(TriggerType::SpellCast) && !self.own_x => {
                            count(Count::Of(Group::TriggerCard, Measure::Each(Fold::Sum, Trait::X)))
                        }
                        "xPaid" => count(Count::XPaid),
                        "ChosenNumber" => count(Count::ChosenNumber),
                        "YouScryThisTurn" => count(Count::Scried),
                        "YouSurveilThisTurn" => count(Count::Surveilled),
                        "TotalDamageReceivedThisTurn" => count(Count::DamageReceived),
                        "ResolvedThisTurn" => count(Count::Resolved),
                        "RememberedSize" => count(Count::RememberedSize),
                        "Intensity" => count(Count::Of(
                            Group::Defined(Defined::Source),
                            Measure::Each(Fold::Sum, Trait::Intensity),
                        )),
                        "RememberedNumber" => count(Count::RememberedNumber),
                        "ChosenSize" => count(Count::ChosenSize),
                        "ImprintedSize" => count(Count::ImprintedSize),
                        "TimesKicked" => count(Count::TimesKicked),
                        "ManaPool:All" => count(Count::Unspent(63)),
                        body if body.starts_with("ManaPool:") => {
                            let kind = Colors::from_name(&body["ManaPool:".len()..]).ok_or_else(missing)?;
                            count(Count::Unspent(kind.0))
                        }
                        body if paid_times(body).is_some() => {
                            count(Count::Extra(paid_times(body).ok_or_else(missing)?))
                        }
                        "YourCountersEnergy" => count(Count::Energy(Defined::You)),
                        body if self.spent(body)?.is_some() => self.spent(body)?.ok_or_else(missing),
                        "CardManaCost" => count(Count::SourceManaValue),
                        "TriggerRememberAmount" if self.recalls => count(Count::RecalledAmount),
                        "CardPower" => count(Count::SourcePower),
                        "TotalDamageDoneByThisTurn" => count(Count::DamageDealt),
                        "CardNumColors" => {
                            let source = amounts::Group::Of(Defined::Source);
                            count(Count::Measured(Measured::Cards(source, amounts::Measure::Sum(Stat::Colors))))
                        }
                        "CardToughness" => count(Count::SourceToughness),
                        "YourLifeTotal" => count(Count::Life(Defined::You)),
                        "OppsLifeTotal" | "OppLifeTotal" => count(Count::Life(Defined::Opponents)),
                        "CardsInYourHand" | "InYourHand" => count(Count::CardsInHand(Defined::You)),
                        _ => Err(missing()),
                    }
                }
            }
            "TriggeredCard" | "TriggeredAttacker" if e.body == "CardPower" && !self.in_watched() => {
                count(Count::TriggerCardPower)
            }
            "TriggeredCard" if e.body.starts_with("AttachedTo ") => {
                let was =
                    Measured::Tally(crate::tallies::Tally::WasAttached(self.filter(&e.body["AttachedTo ".len()..])?));
                count(Count::Measured(was))
            }
            "TriggerCountMax" if self.trigger == Some(TriggerType::RolledDieOnce) && e.body == "Result" => {
                count(Count::HighestRoll)
            }
            "TriggerCount" if self.trigger == Some(TriggerType::SpellCast) && e.body == "CurrentStormCount" => {
                count(Count::TriggerAmount)
            }
            "TriggerCount" if let Some(known) = self.trigger.and_then(|t| self.watched_amount(t, &e.body)) => {
                if known {
                    count(Count::TriggerAmount)
                } else {
                    Err(missing())
                }
            }
            // the players among all that were attacked
            "TriggeredPlayersDefenders" if self.trigger == Some(TriggerType::Attacks) && e.body == "Amount" => {
                count(Count::TriggerAmount)
            }
            "TriggeredSpellAbility"
                if self.trigger == Some(TriggerType::AbilityResolves) && e.body == "AmountManaProduced" =>
            {
                count(Count::TriggerAmount)
            }
            "TriggerCount" if self.trigger == Some(TriggerType::Scry) && e.body == "ScryBottom" => {
                count(Count::ScriedAway)
            }
            "TriggerCount" if matches!(e.body.as_str(), "DamageAmount" | "LifeAmount") => count(Count::TriggerAmount),
            "TriggerCount"
                if matches!(
                    (self.trigger, e.body.as_str()),
                    (Some(TriggerType::MilledAll), "Amount") | (Some(TriggerType::Scry), "ScryNum")
                ) =>
            {
                count(Count::TriggerAmount)
            }
            "Remembered" if e.body == "Amount" => count(Count::Remembered),
            name if paid(name).is_some() => {
                let how = paid(name).ok_or_else(missing)?;
                let what = match e.body.split_once(['.', ' ']) {
                    Some(("Valid", f)) if e.body.starts_with("Valid ") => OfCards::Matching(self.filter(f)?),
                    Some(("CardCounters", kind)) => OfCards::Counters(counter_kind(kind)?),
                    _ => match e.body.trim() {
                        "Amount" => OfCards::Number,
                        "CardPower" => OfCards::Power,
                        "TapPowerValue" => OfCards::TapPower,
                        "CardToughness" => OfCards::Toughness,
                        "CardManaCost" => OfCards::ManaValue,
                        "CardTypes" => OfCards::Types,
                        "CardNumColors" => OfCards::Colors,
                        _ => return Err(missing()),
                    },
                };
                count(Count::PaidWith(how, what))
            }
            "DungeonsCompleted" => {
                let what = match e.body.trim() {
                    "Amount" => OfCards::Number,
                    "DifferentCardNames" => OfCards::DifferentNames,
                    body => match body.strip_prefix("Valid ") {
                        Some(f) => OfCards::Matching(self.filter(f)?),
                        None => return Err(missing()),
                    },
                };
                count(Count::Dungeons(what))
            }
            "ReplaceCount" => match (self.replacing, e.body.as_str()) {
                (Some(ReplacementType::DamageDone), "DamageAmount")
                | (Some(ReplacementType::GainLife), "LifeGained")
                | (Some(ReplacementType::LifeReduced | ReplacementType::CopySpell), "Amount")
                | (Some(ReplacementType::AddCounter), "CounterNum")
                | (Some(ReplacementType::CreateToken), "TokenNum")
                | (
                    Some(
                        ReplacementType::RollDice
                        | ReplacementType::RollPlanarDice
                        | ReplacementType::DrawCards
                        | ReplacementType::Mill,
                    ),
                    "Number",
                )
                | (Some(ReplacementType::Scry | ReplacementType::Proliferate), "Num")
                | (Some(ReplacementType::PayLife), "Amount") => count(Count::Replaced),
                (Some(ReplacementType::RollDice | ReplacementType::RollPlanarDice), "Ignore") => {
                    count(Count::IgnoredRolls)
                }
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
        };
        let cards = || match e.source.as_str() {
            "Targeted" => self.group_count(Group::Defined(Defined::TargetedCards), &e.body).ok_or_else(missing)?,
            "Remembered" | "RememberedLKI" | "Imprinted" | "ImprintedLKI" | "ExiledWith" | "ParentTargeted"
            | "TriggeredCard" => {
                let name = if e.source == "ParentTargeted" { "ParentTarget" } else { &e.source };
                let group = match self.defined(name)? {
                    Defined::Now(d) if *d == Defined::TriggerCard => Group::TriggerCard,
                    d => Group::Defined(d),
                };
                self.group_count(group, &e.body).ok_or_else(missing)?
            }
            // with the X paid for it, also once it has left the stack
            "TriggeredSpellAbility"
                if self.trigger == Some(TriggerType::SpellCast) && e.body.trim() == "CardManaCostLKI" =>
            {
                self.group_count(Group::TriggerCard, "CardManaCost").ok_or_else(missing)?
            }
            source => match self.counted_players(source) {
                Some((who, several)) => self.player_count(who?, several, &e.body).ok_or_else(missing)?,
                None => Err(missing()),
            },
        };
        let value = match simple() {
            Ok(value) => value,
            // two ways to measure cards and players; each knows some that the other does not
            Err(error) => match self.measured(e) {
                Ok(Some(m)) => Amount::Count(Box::new(Count::Measured(m))),
                Ok(None) => cards().map_err(|_| error)?,
                Err(error) => cards().map_err(|_| error)?,
            },
        };
        match e.operators.first() {
            None => Ok(value),
            // Java's `AbilityUtils.playerXCount` is nothing at all without any players, whatever is added to it. Tempt with
            // Mayhem says that you copy the spell once more, which is also so if no opponent did
            Some(op) if e.source.starts_with("PlayerCountRemembered") => {
                let players = self.expr(&Expr { body: "Amount".to_owned(), operators: Vec::new(), ..e.clone() })?;
                let yes = Amount::Math(Box::new(value), vec![self.math(op)?]);
                let what = "what is added to the number of remembered players is nothing without any";
                let no = Amount::Count(Box::new(Count::Marked(what, yes.clone())));
                let b = Amount::Fixed(1);
                Ok(Amount::Count(Box::new(Count::Compare { a: players, cmp: Cmp::Ge, b, yes, no })))
            }
            Some(op) => Ok(Amount::Math(Box::new(value), vec![self.math(op)?])),
        }
    }

    /// Java: `AbilityUtils.handlePaid`.
    fn group_count(self, mut group: Group, mut body: &str) -> Option<Lowered<Amount>> {
        while let Some(valid) = body.strip_prefix("Valid ") {
            let (filter, rest) = valid.split_once('$').unwrap_or((valid, "Amount"));
            let filter = match self.filter(filter) {
                Ok(f) => f,
                Err(missing) => return Some(Err(missing)),
            };
            (group, body) = (Group::Where(Box::new(group), filter), rest);
        }
        Some(measure(body)?.map(|m| Amount::Count(Box::new(Count::Of(group, m)))))
    }

    /// The players in front of the `$`, and whether the rest can be about several of them.
    fn counted_players(self, source: &str) -> Option<(Lowered<Defined>, bool)> {
        let several = match source {
            "PlayerCountPlayers" | "PlayerCount" => Ok(Defined::Players),
            "PlayerCountOpponents" | "PlayerCountOther" => Ok(Defined::Opponents),
            "PlayerCountRegisteredOpponents" => Ok(Defined::RegisteredOpponents),
            "PlayerCountPropertyYou" => Ok(Defined::You),
            "PlayerCountRemembered" => Ok(Defined::Remembered),
            "TargetedPlayer" => Ok(Defined::TargetedPlayers),
            "TargetedController" | "TriggeredCardController" => self.defined(source),
            "TriggeredPlayer" | "TriggeredTarget" | "TriggeredActivator" | "TriggeredDefendingPlayer" => {
                return Some((self.defined(source), false));
            }
            _ => return Some((self.defined(source.strip_prefix("PlayerCountDefined")?), true)),
        };
        Some((several, true))
    }

    /// Java: `AbilityUtils.playerXCount` and `playerXProperty`.
    fn player_count(self, who: Defined, several: bool, body: &str) -> Option<Lowered<Amount>> {
        let count = |c| Ok(Amount::Count(Box::new(c)));
        if several && body == "Amount" {
            return Some(count(Count::Players(who)));
        }
        let mut fold = PlayerFold::Sum;
        let mut rest = body;
        for (name, f) in [("Highest", PlayerFold::Highest), ("Lowest", PlayerFold::Lowest)] {
            if let Some(after) = body.strip_prefix(name) {
                (fold, rest) = (f, after);
            }
        }
        if let Some(condition) = body.strip_prefix("Condition") {
            let (compare, what) = condition.split_once(' ')?;
            let compare = match self.compare(if compare.is_empty() { "GE1" } else { compare }) {
                Ok((cmp, to)) => PlayerFold::Like(cmp, to),
                Err(missing) => return Some(Err(missing)),
            };
            (fold, rest) = (compare, what);
        }
        if fold != PlayerFold::Sum && !several {
            return None;
        }
        let of = |t| count(Count::OfPlayers(fold, who, t));
        Some(match rest {
            "LifeTotal" => of(PlayerTrait::Life),
            "CardsInHand" => of(PlayerTrait::CardsIn(Zone::Hand)),
            "CardsInLibrary" => of(PlayerTrait::CardsIn(Zone::Library)),
            "CardsInGraveyard" => of(PlayerTrait::CardsIn(Zone::Graveyard)),
            "CardsInPlay" => of(PlayerTrait::CardsIn(Zone::Battlefield)),
            "TopOfLibraryCMC" => of(PlayerTrait::TopManaValue),
            "TotalCommanderCastFromCommandZone" => of(PlayerTrait::CommanderCasts),
            "LandsPlayed" => of(PlayerTrait::LandsPlayed),
            "AttractionsVisitedThisTurn" => of(PlayerTrait::AttractionsVisited),
            _ if rest.starts_with("PlaneswalkedToThisTurn ") => {
                of(PlayerTrait::Planeswalked(rest["PlaneswalkedToThisTurn ".len()..].to_owned()))
            }
            "CardsDrawn" => of(PlayerTrait::Drawn),
            "RingTemptedYou" => of(PlayerTrait::Tempted),
            "SVarAmount" => of(PlayerTrait::Stored),
            "CardsDiscardedThisTurn" => of(PlayerTrait::Discarded),
            _ if rest.starts_with("Counters.") && !matches!(rest, "Counters.POISON" | "Counters.RAD") => {
                counter_kind(&rest["Counters.".len()..]).and_then(|k| of(PlayerTrait::Counters(k)))
            }
            "Counters.POISON" => of(PlayerTrait::Counters(crate::poison::poison())),
            "Counters.RAD" => of(PlayerTrait::Counters(crate::poison::rad())),
            "CreaturesInPlay" => {
                self.filter("Creature.YouCtrl").and_then(|f| of(PlayerTrait::Valid(vec![Zone::Battlefield], f)))
            }
            "LandsInGraveyard" => {
                self.filter("Land.YouOwn").and_then(|f| of(PlayerTrait::Valid(vec![Zone::Graveyard], f)))
            }
            _ if rest.starts_with("ThisTurnEntered_") => {
                let parts: Vec<_> = rest.splitn(5, '_').collect();
                (|| match parts[..] {
                    [_, to, "from", from, card] => {
                        of(PlayerTrait::Entered { to: zone(to)?, from: Some(zone(from)?), card: self.filter(card)? })
                    }
                    [_, to, card] => of(PlayerTrait::Entered { to: zone(to)?, from: None, card: self.filter(card)? }),
                    _ => Err("count ThisTurnEntered".to_owned()),
                })()
            }
            _ => {
                let (place, filter) = rest.strip_prefix("Valid")?.split_once(' ')?;
                (|| {
                    let zones = if place.is_empty() { vec![Zone::Battlefield] } else { zones(place)? };
                    of(PlayerTrait::Valid(zones, self.filter(filter)?))
                })()
            }
        })
    }

    /// `Count$...` about zones and what moved between them, without the operators.
    fn zone_count(self, body: &str) -> Option<Lowered<Amount>> {
        let count = |c| Ok(Amount::Count(Box::new(c)));
        let own = |zone: Zone| {
            let yours = Alternative { negated: false, base: Base::Card, props: vec![(false, Prop::YouOwn)] };
            count(Count::Of(Group::Cards(vec![zone], Filter(vec![yours])), Measure::Count))
        };
        let either = |m: Milestone, rest: &str| {
            let (yes, no) = rest.split_once('.').ok_or_else(|| format!("count Count${body}"))?;
            count(choose(reached(m), self.amount(yes)?, self.amount(no)?))
        };
        let (name, rest) = body.split_once('.').unwrap_or((body, ""));
        Some(match name {
            "TimesMutated" if rest.is_empty() => count(Count::TimesMutated),
            _ if body == "ValidSelf Card$AllTypes" => {
                let own = Measure::Each(Fold::Sum, Trait::AllTypes);
                count(Count::Of(Group::Defined(Defined::Source), own))
            }
            "CardStickers" => crate::effects::stickers::counted(rest).and_then(|s| count(Count::Stickers(s))),
            "PromisedGift" => {
                let (yes, no) = rest.split_once('.')?;
                self.amount(yes).and_then(|yes| count(Count::Gifted(yes, self.amount(no)?)))
            }
            "Threshold" => either(Milestone::Threshold, rest),
            "Metalcraft" => either(Milestone::Metalcraft, rest),
            "Delirium" => either(Milestone::Delirium, rest),
            "Hellbent" => either(Milestone::Hellbent, rest),
            "Monarch" => either(Milestone::Monarch, rest),
            "Initiative" => either(Milestone::Initiative, rest),
            _ if body.starts_with("SecondMostProminentColor ") => {
                self.filter(&body["SecondMostProminentColor ".len()..]).and_then(|f| count(Count::SecondColor(f)))
            }
            "Blessing" => either(Milestone::Blessing, rest),
            "AllFourBend" => either(Milestone::AllBent, rest),
            "MaxSpeed" => either(Milestone::MaxSpeed, rest),
            "Night" => either(Milestone::Night, rest),
            "YourSpeed" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::Speed))
            }
            "Landfall" => either(Milestone::Landfall, rest),
            "Revolt" => either(Milestone::Revolt, rest),
            "TotalOppPoisonCounters" if rest.is_empty() => {
                let poison = PlayerTrait::Counters(crate::poison::poison());
                count(Count::OfPlayers(PlayerFold::Sum, Defined::Opponents, poison))
            }
            "YouRollThisTurn" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::Rolls))
            }
            "YouDescendedThisTurn" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::Descended))
            }
            "Domain" if rest.is_empty() => self
                .filter("Land.YouCtrl")
                .and_then(|f| count(Count::Of(Group::Cards(vec![Zone::Battlefield], f), Measure::BasicLandTypes))),
            "Devotion" | "DevotionDual" => (|| {
                let mut colors = rest.split('.').map(|c| Colors::from_name(c).filter(|c| c.count() == 1));
                let colors = colors.try_fold(Colors::NONE, |all, c| Some(all.union(c?)));
                let symbols = match colors {
                    _ if rest == "Chosen" => Trait::ChosenSymbols,
                    colors => Trait::Symbols(colors.ok_or_else(|| format!("count Count$Devotion {rest}"))?),
                };
                let cards = Group::Cards(vec![Zone::Battlefield], self.filter("Card.YouCtrl")?);
                let symbols = count(Count::Of(cards, Measure::Each(Fold::Sum, symbols)))?;
                let more = Amount::Count(Box::new(Count::Measured(Measured::MoreDevotion)));
                Ok(Amount::Math(Box::new(symbols), vec![MathOp::Plus(more)]))
            })(),
            _ if body.starts_with("LeftGraveyardThisTurn ") => self
                .filter(&body["LeftGraveyardThisTurn ".len()..])
                .and_then(|f| count(Count::Of(Group::Left(Zone::Graveyard, f), Measure::Count))),
            _ if body.starts_with("LeftBattlefieldThisTurn ") => self
                .filter(&body["LeftBattlefieldThisTurn ".len()..])
                .and_then(|f| count(Count::Of(Group::Left(Zone::Battlefield, f), Measure::Count))),
            "YouDrewThisTurn" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::Drawn))
            }
            "TotalCommanderCastFromCommandZone" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::CommanderCasts))
            }
            "CommanderCastFromCommandZone" if rest.is_empty() => {
                count(Count::Of(Group::Defined(Defined::Source), Measure::Each(Fold::Sum, Trait::CommanderCasts)))
            }
            "YourStartingLife" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::StartingLife))
            }
            "TopOfLibraryCMC" if rest.is_empty() => {
                count(Count::OfPlayers(PlayerFold::Sum, Defined::You, PlayerTrait::TopManaValue))
            }
            "ImprintedSize" if rest.is_empty() => count(Count::Of(Group::Defined(Defined::Imprinted), Measure::Count)),
            "InYourLibrary" if rest.is_empty() => own(Zone::Library),
            "InYourYard" if rest.is_empty() => own(Zone::Graveyard),
            _ if name.starts_with("Compare ") => {
                let parts: Vec<_> = name.split(' ').collect();
                let ([_, value, compare], Some((yes, no))) = (&parts[..], rest.split_once('.')) else {
                    return Some(Err(format!("count Count${body}")));
                };
                (|| {
                    let (cmp, to) = self.compare(compare)?;
                    let condition = Condition { value: self.amount(value)?, cmp, to };
                    count(choose(condition, self.amount(yes)?, self.amount(no)?))
                })()
            }
            _ if body.starts_with("ThisTurnEntered_") => (|| {
                let (body, what) = body.split_once('$').unwrap_or((body, "Amount"));
                let parts: Vec<_> = body.splitn(5, '_').collect();
                let (to, from, card) = match parts[..] {
                    [_, to, "from", from, card] => (to, Some(zone(from)?), card.to_owned()),
                    [_, to, ref card @ ..] => (to, None, card.join("_")),
                    _ => return Err("count Count$ThisTurnEntered".to_owned()),
                };
                let group = Group::Entered { to: zone(to)?, from, card: self.filter(&card)? };
                count(Count::Of(group, measure(what).ok_or("count Count$ThisTurnEntered")??))
            })(),
            _ if body.starts_with("MostCardName") => (|| {
                let (zones_, filter) = body.split_once(' ').ok_or("count Count$MostCardName")?;
                let zones = match zones_.strip_prefix("MostCardName") {
                    Some("") | None => vec![Zone::Battlefield],
                    Some(list) => zones(list)?,
                };
                count(Count::MostCardName(zones, self.filter(filter)?))
            })(),
            _ => {
                let rest = body.strip_prefix("Valid")?;
                let (place, filter) = rest.split_once(' ')?;
                (|| {
                    let zones = if place.is_empty() { vec![Zone::Battlefield] } else { zones(place)? };
                    let (filter, what) = filter.split_once('$').unwrap_or((filter, "Amount"));
                    let measure = measure(what).ok_or_else(|| "count Count$Valid".to_owned())??;
                    count(Count::Of(Group::Cards(zones, self.filter(filter)?), measure))
                })()
            }
        })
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
            "LimitMin" => MathOp::Min(arg()?),
            "DivideEvenlyDown" => MathOp::DivideDown(arg()?),
            "DivideEvenlyUp" => MathOp::DivideUp(arg()?),
            "ThirdUp" => MathOp::ThirdUp,
            "ThirdDown" => MathOp::ThirdDown,
            "Mod" => MathOp::Remainder(arg()?),
            "Abs" => MathOp::Absolute,
            "Pow" => MathOp::Power(arg()?),
            _ => return Err(format!("math {name}")),
        })
    }

    /// Whether the trigger is for an event that has no card of its own.
    fn in_watched(self) -> bool {
        self.trigger.is_some_and(|t| self.watched_amount(t, "").is_some())
    }

    pub(crate) fn in_trigger(self) -> bool {
        self.trigger.is_some()
    }

    /// `GE3`, `EQX`, ...
    pub(crate) fn compare(self, text: &str) -> Lowered<(Cmp, Amount)> {
        // Java: `AbilityUtils.calculateAmount` of nothing. The script of Grind forgets how many counters it means, so
        // it asks for at least none of them
        let text = if text == "GE" { "GE0" } else { text };
        let bad = || format!("compare {text}");
        let cmp = match text.get(..2).ok_or_else(bad)? {
            "EQ" => Cmp::Eq,
            "NE" => Cmp::Ne,
            "LT" => Cmp::Lt,
            "LE" => Cmp::Le,
            "GT" => Cmp::Gt,
            "GE" => Cmp::Ge,
            "M2" => Cmp::SameParity,
            _ => return Err(bad()),
        };
        if &text[2..] == "Chosen" && cmp == Cmp::Eq {
            return Ok((cmp, Amount::Count(Box::new(Count::ChosenToCompare))));
        }
        Ok((cmp, self.amount(&text[2..])?))
    }

    pub(crate) fn filter(self, text: &str) -> Lowered<Filter> {
        // Musician's filter has a comma in it. What comes after that is never true. Java: `Card.isValid`
        let text = text
            .strip_suffix(", destroy this creature unless you pay {1} for each music counter on it")
            .unwrap_or(text);
        let parsed = ScriptFilter::parse(text);
        if parsed.0.is_empty() {
            return Err("filter (empty)".to_owned());
        }
        parsed.0.iter().map(|a| self.alternative(a)).collect::<Lowered<_>>().map(Filter)
    }

    /// `wasCastFromYourHandByYou`. Java: `CardProperty`, `wasCast...`.
    fn cast_prop(self, name: &str) -> Option<Prop> {
        let rest = name.strip_prefix("wasCast")?;
        let (rest, by_you) = rest.strip_suffix("ByYou").map_or((rest, false), |r| (r, true));
        let Some(from) = rest.strip_prefix("From") else {
            return rest.is_empty().then_some(if by_you { Prop::CastByYou } else { Prop::WasCast });
        };
        let (from, yours) = match (from.strip_prefix("Your"), from.strip_prefix("Their")) {
            (Some(from), _) => (from, Some(true)),
            (_, Some(from)) => (from, Some(false)),
            _ => (from, None),
        };
        Some(Prop::CastFrom { zone: zone(from).ok()?, yours, by_you })
    }

    /// A filter that can be about another card than the source of the effect, if it begins with that.
    /// Java: `AbilityUtils.filterListByType`, which replaces the word wherever it is.
    pub(crate) fn filter_by_type(self, text: &str) -> Lowered<Filter> {
        let begins = |name: &str| text.strip_prefix(name).is_some_and(|r| r.is_empty() || r.starts_with(['.', ',']));
        let found = [
            ("Remembered", Defined::RememberedLki),
            ("TargetedCard", Defined::TargetedCards),
            ("Targeted", Defined::TargetedCards),
            ("TriggeredCard", Defined::TriggerCard),
            ("TriggeredAttacker", Defined::TriggerCard),
            ("Triggered", Defined::TriggerCard),
        ];
        let Some((name, mut about)) = found.into_iter().find(|(name, _)| begins(name)) else {
            return self.filter(text);
        };
        if about == Defined::TriggerCard {
            // where it is kept depends on the event
            about = self.defined(if name == "TriggeredAttacker" { name } else { "TriggeredCard" })?;
            // and for a move it is the card as it was, for example face down
            if self.trigger == Some(TriggerType::ChangesZone) && name != "TriggeredAttacker" {
                about = Defined::TriggerCard;
            }
            if text.contains("Attached") {
                return Err("filter about what was attached to it".to_owned());
            }
        }
        // filters do not know which effect asks, so there can be only one with targets
        let svars = self.face.svars.iter().filter_map(|(_, s)| if let SVar::Ability(a) = s { Some(a) } else { None });
        let targeting = svars.chain(&self.face.abilities).filter(|a| a.params.contains("ValidTgts")).count();
        if about == Defined::TargetedCards && targeting > 1 {
            return Err(format!("filter {name} with several targets"));
        }
        // alone it means just that card
        let itself = text == name && name.starts_with("Triggered");
        let inner = if itself { self.filter("Card.Self")? } else { self.filter(&text.replace(name, "Card"))? };
        Ok(Filter(vec![Alternative { props: vec![(false, Prop::About(about, inner))], ..alternative(Base::Card) }]))
    }

    pub(crate) fn alternative(self, a: &ScriptAlternative) -> Lowered<Alternative> {
        let base = match a.base.as_str() {
            "Card" | "card" => Base::Card,
            "Emblem" => Base::Emblem,
            "Boon" => Base::Boon,
            "Effect" => Base::Effect,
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
                } else if self.types.contains(name) || ["Contraption", "Nautilid"].contains(&name) {
                    // Java has no list with Contraptions or with Nautilids, and does not look at one here
                    Base::Sub(name.to_owned())
                } else {
                    return Err(format!("filter base {name}"));
                }
            }
        };
        let player = matches!(base, Base::Player | Base::You | Base::Opponent);
        // this can be a player too, for whom Java says no to everything about cards
        if base == Base::Any
            && let Some(p) = a.props.iter().find(|p| !p.negated && p.name != "wasDealtDamageThisTurn")
        {
            return Err(format!("filter Any.{}", p.name));
        }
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
            // Java only looks how it begins, as in `Aura.Other.YouOwn`
            _ if name == "Other" || name.starts_with("Other.") => return yes(Prop::Other),
            "StrictlyOther" => return no(Prop::Strictly),
            "YouCtrl" | "YourTeamCtrl" => return yes(Prop::YouControl),
            "StrictlySelf" => return yes(Prop::Strictly),
            "YouDontCtrl" | "OppCtrl" => return yes(Prop::YouDontControl),
            "YouOwn" => return yes(Prop::YouOwn),
            "OppOwn" | "YouDontOwn" => return yes(Prop::YouDontOwn),
            "IsRemembered" => return yes(Prop::Remembered),
            "cmcChosenEvenOdd" => return yes(Prop::Fact(Fact::ChosenParity(true))),
            "cmcNotChosenEvenOdd" => return yes(Prop::Fact(Fact::ChosenParity(false))),
            "IsTriggerRemembered" if self.recalls => return yes(Prop::Recalled),
            "EffectSource" if self.in_effect => return yes(Prop::EffectSource),
            "ChosenCard" => return yes(Prop::ChosenCard(false)),
            "ChosenCardStrict" => return yes(Prop::ChosenCard(true)),
            "Colorless" | "ColorlessSource" => return yes(Prop::Colorless),
            "nonColorless" => return no(Prop::Colorless),
            "MultiColor" => return yes(Prop::Multicolor),
            "MonoColor" => return yes(Prop::Monocolor),
            "tapped" => return yes(Prop::Tapped),
            "untapped" => return no(Prop::Tapped),
            // copies of permanent spells become tokens without having been created as such
            "tokenCreated" => return yes(Prop::Fact(Fact::CreatedToken)),
            "token" => return yes(Prop::Token),
            "copiedSpell" => return yes(Prop::CopiedSpell),
            "nonCopiedSpell" => return no(Prop::CopiedSpell),
            "nonToken" => return no(Prop::Token),
            "attacking" => return yes(Prop::Attacking),
            // not a number to compare the power with
            "powerLTtoughness" => return yes(Prop::Fact(Fact::Tough)),
            "notattacking" => return no(Prop::Attacking),
            "blocking" => return yes(Prop::Blocking),
            "unblocked" => return yes(Prop::Unblocked),
            "kicked" => return yes(Prop::Kicked),
            "kicked 1" => return yes(Prop::Paid(Extra::Kicker)),
            "kicked 2" => return yes(Prop::Paid(Extra::SecondKicker)),
            "bargained" => return yes(Prop::Paid(Extra::Bargain)),
            "Teamwork" => return yes(Prop::Paid(Extra::Teamwork)),
            "cameUnderControlSinceLastUpkeep" => return yes(Prop::NewSinceUpkeep),
            "Paired" => return yes(Prop::Paired),
            "PairedWith" => return yes(Prop::PairedWithSource),
            "withToxic" => return yes(Prop::Toxic),
            "singleTarget" => return yes(Prop::SingleTarget),
            "PromisedGift" => return yes(Prop::Gifted),
            "EnchantedPlayerCtrl" => {
                return yes(Prop::ControlledBy(Whose::Defined(Defined::EnchantedPlayer)));
            }
            "IsRingbearer" => return yes(Prop::RingBearer),
            _ if name.starts_with("canProduceManaColor ") => {
                let kinds = match &name["canProduceManaColor ".len()..] {
                    "Colorless" => Some(crate::rules::COLORLESS_MANA),
                    color => Colors::from_name(color).filter(|c| c.count() == 1).map(|c| c.0),
                };
                return yes(Prop::Makes(kinds.ok_or_else(|| format!("filter {name}"))?));
            }
            "hasManaAbility" => return yes(Prop::ActivatedForMana(true)),
            "hasNonManaActivatedAbility" => return yes(Prop::ActivatedForMana(false)),
            "TriggeredCrew" => return yes(Prop::In(Defined::TriggerTarget)),
            "IsSaddled" => return yes(Prop::Saddled),
            "DifferentSector" => return yes(Prop::Look(Box::new(Look::OtherSector))),
            "ChosenSector" => return yes(Prop::Look(Box::new(Look::ChosenSector))),
            "IsSuspected" => return yes(Prop::Suspected),
            "IsSolved" => return yes(Prop::Solved),
            "harnessed" => return yes(Prop::Harnessed),
            "CrewedThisTurn" => return yes(Prop::CrewedThisTurn),
            "SaddledThisTurn" => return yes(Prop::SaddledThisTurn),
            "CrewedBySourceThisTurn" => return yes(Prop::CrewedBySource),
            "notTributed" => return no(Prop::Tributed),
            "Historic" => return yes(Prop::Historic),
            "DefenderCtrl" => return yes(Prop::DefenderControls),
            "EnchantedBy" | "EquippedBy" | "AttachedBy" => return yes(Prop::HasSourceAttached),
            _ if name.starts_with("MostProminentColor ") => {
                let color = &name["MostProminentColor ".len()..];
                let color = Colors::from_name(color).ok_or_else(|| format!("color {color}"))?;
                return yes(Prop::MostCommonColor(color));
            }
            "enchanted" => return yes(Prop::Enchanted),
            "equipped" => return yes(Prop::Equipped),
            "ThisTurnEntered" => return yes(Prop::EnteredThisTurn),
            "NotDefinedReplacedSimultaneousETB" => return no(Prop::EntersNow),
            "ThisTurnEnteredYourHand" => return yes(Prop::Look(Box::new(Look::NewInHand))),
            "IsCommander" => return yes(Prop::Commander),
            "HasCounters" => return yes(Prop::HasCounters),
            "nonChosenCard" => return no(Prop::ChosenCard(false)),
            "ChosenType" => return yes(Prop::ChosenType),
            "IsNotChosenType" => return no(Prop::ChosenType),
            _ if name.starts_with("ChosenMode") => return yes(Prop::ChosenMode(name["ChosenMode".len()..].to_owned())),
            "ChosenColor" => return yes(Prop::ChosenColor(false)),
            "AnyChosenColor" => return yes(Prop::ChosenColor(true)),
            "AssociatedWithChosenColor" => return yes(Prop::ChosenLand),
            "ChosenCtrl" => return yes(Prop::ControlledBy(Whose::Defined(Defined::ChosenPlayer))),
            "BackSide" => return yes(Prop::BackSide),
            // only asked of what is phased out, by `Quirk::CantPhaseIn`
            "phasedOutPermanent" => return yes(Prop::PermanentCard),
            "phasedOutIsRemembered" => return yes(Prop::Remembered),
            "FrontSide" => return no(Prop::BackSide),
            "Transformed" => return yes(Prop::Transformed),
            "DoubleFaced" => return yes(Prop::DoubleFaced),
            "CanTransform" => return yes(Prop::CanTransform),
            "AdventureCard" => return yes(Prop::AdventureCard),
            "BorderColorBlack" => return yes(Prop::Border(Border::Black)),
            "BorderColorWhite" => return yes(Prop::Border(Border::White)),
            "BorderColorSilver" => return yes(Prop::Border(Border::Silver)),
            "couldAttackButNotAttacking" => return yes(Prop::CouldAttack),
            "canBeBeamedUp" => return yes(Prop::CanBeBeamedUp),
            "setARN" | "setATQ" | "setHML" | "setWAR" => return yes(Prop::FirstIn(name["set".len()..].to_owned())),
            "IsPrepared" => return yes(Prop::Prepared),
            "faceDown" => return yes(Prop::FaceDown),
            "faceUp" => return no(Prop::FaceDown),
            "escaped" => return yes(Prop::CastFor(Alt::Escape)),
            "dashed" => return yes(Prop::CastFor(Alt::Dash)),
            "blitzed" => return yes(Prop::CastFor(Alt::Blitz)),
            "evoked" => return yes(Prop::CastFor(Alt::Evoke)),
            "sharesOwnerWith" => return yes(Prop::SharesOwner),
            "suspended" => return yes(Prop::Suspended),
            "HauntedBy" => return yes(Prop::Haunted),
            "OppProtect" => return yes(Prop::ProtectedBy(None)),
            "EncodedWithSource" => return yes(Prop::Encoded),
            "CastSa Spell.MayPlaySource" => return yes(Prop::CastThanksToSource),
            "CastSa Spell.Mayhem" => return yes(Prop::CastFor(Alt::Mayhem)),
            "CastSa Spell.Warp" => return yes(Prop::CastFor(Alt::Warp)),
            "impended" => return yes(Prop::CastFor(Alt::Impending)),
            "prowled" => return yes(Prop::CastFor(Alt::Prowl)),
            "freerunning" => return yes(Prop::CastFor(Alt::Freerunning)),
            "spectacle" => return yes(Prop::CastFor(Alt::Spectacle)),
            "sneaked" => return yes(Prop::CastFor(Alt::Sneak)),
            "foretold" => return yes(Prop::Foretold),
            "madness" => return yes(Prop::CastFor(Alt::Madness)),
            "IsImprinted" => return yes(Prop::In(Defined::Imprinted)),
            "ExiledWithSource" => return yes(Prop::ExiledWithSource),
            "ThisTurnCast" => return yes(Prop::CastThisTurn),
            "CastSaSource" => return yes(Prop::SameCast),
            "ExiledWithEffectSource" if self.in_effect => return yes(Prop::ExiledWithEffectSource),
            "TargetedPlayerCtrl" => return yes(Prop::ControlledBy(Whose::Defined(Defined::AllTargets))),
            "TargetedPlayerOwn" => return yes(Prop::OwnedBy(Whose::Defined(Defined::AllTargets))),
            "RememberedPlayerCtrl" => return yes(Prop::ControlledBy(Whose::Defined(Defined::Remembered))),
            "RememberedPlayerOwn" => return yes(Prop::OwnedBy(Whose::Defined(Defined::Remembered))),
            "EnchantedControllerCtrl" => {
                let controller = Defined::ControllerOf(Box::new(Defined::AttachedTo));
                return yes(Prop::ControlledBy(Whose::Defined(controller)));
            }
            "ActivePlayerCtrl" => return yes(Prop::ControlledBy(self.whose("Player.Active")?)),
            "Attached" => return yes(Prop::AttachedTo(Box::new(Whose::Defined(Defined::Source)))),
            "TopLibrary" => return yes(Prop::TopLibrary),
            "TopGraveyard" => return yes(Prop::TopGraveyard),
            "milledThisTurn" => return yes(Prop::Milled),
            "DiscardedThisTurn" => return yes(Prop::Discarded),
            "surveilledThisTurn" => return yes(Prop::Surveilled),
            "hasABasicLandType" => return yes(Prop::HasBasicLandType),
            "hasXCost" => return yes(Prop::HasXCost),
            "targetedBy" => return yes(Prop::In(Defined::AllTargets)),
            "NotDefinedTargeted" => return no(Prop::In(Defined::AllTargets)),
            "Permanent" => return yes(Prop::PermanentCard),
            "sameName" => return yes(Prop::Shares(Shared::Name, None)),
            _ => {}
        }
        if name == "notExertedThisTurn" {
            return no(Prop::Look(Box::new(Look::Exerted)));
        }
        if let Some(look) = self.look(name)? {
            return yes(Prop::Look(Box::new(look)));
        }
        // Musician, whose text is found by how it begins
        if name == "withoutAt the beginning of your upkeep" {
            return no(Prop::Fact(Fact::Keyword(name["without".len()..].to_owned())));
        }
        for (prefix, negated) in [("without", true), ("with", false)] {
            let keyword = name.strip_prefix(prefix).and_then(|k| crate::ways::KEYWORDS.iter().find(|w| **w == k));
            if let Some(keyword) = keyword {
                return Ok((negated, Prop::Keyword(keyword)));
            }
        }
        if let Some(p) = self.cast_prop(name) {
            return yes(p);
        }
        for (prefix, negated, what) in [
            ("sharesNameWith", false, Shared::Name),
            ("doesNotShareNameWith", true, Shared::Name),
            ("SharesColorWith", false, Shared::Color),
            ("sharesCreatureTypeWith", false, Shared::CreatureType),
            ("sharesCardTypeWith", false, Shared::CardType),
            ("SharesCMCWith", false, Shared::ManaValue),
        ] {
            let Some(rest) = name.strip_prefix(prefix) else { continue };
            let card = || Filter(vec![alternative(Base::Card)]);
            let prop = match rest.strip_prefix(' ') {
                None if rest.is_empty() => Prop::Shares(what, None),
                None => break,
                Some("MostProminentColor") if what == Shared::Color => Prop::SharesMostCommonColor,
                Some("TriggeredProduced") if what == Shared::Color => Prop::SharesMadeColor,
                Some("YourGraveyard") => Prop::SharesWithAny(what, Zone::Graveyard, self.filter("Card.YouOwn")?),
                Some("Graveyard") => Prop::SharesWithAny(what, Zone::Graveyard, card()),
                Some("Battlefield") => Prop::SharesWithAny(what, Zone::Battlefield, card()),
                Some("NonToken") => Prop::SharesWithAny(what, Zone::Battlefield, self.filter("Card.!token")?),
                Some("LastCastThisTurn") if what == Shared::Color => Prop::Look(Box::new(Look::LikeLastCast)),
                Some("OtherYourBattlefield") => Prop::Look(Box::new(Look::NamedLikeYours)),
                // Java takes anything else here for a filter
                Some(text) if negated && !text.starts_with("Remembered") && !text.starts_with("Imprinted") => {
                    Prop::SharesWithAny(what, Zone::Battlefield, self.filter(text)?)
                }
                Some(text) => Prop::Shares(what, Some(self.defined_in_filter(text)?)),
            };
            return Ok((negated, prop));
        }
        if let Some(d @ ("TriggeredSpellAbility" | "TriggeredSourceSA")) = name.strip_prefix("CanBeTargetedBy") {
            return yes(Prop::FitsSpell(self.defined(d)?));
        }
        if let Some(who) = name.strip_prefix("ControlledBy ") {
            return yes(Prop::ControlledBy(self.whose(who)?));
        }
        if let Some(who) = name.strip_prefix("OwnedBy ") {
            return yes(Prop::OwnedBy(self.whose(who)?));
        }
        if let Some(what) = name.strip_prefix("AttachedTo ") {
            let whose = match self.filter(what) {
                Ok(f) => Whose::Matching(f),
                Err(_) => Whose::Defined(self.defined_in_filter(what)?),
            };
            return yes(Prop::AttachedTo(Box::new(whose)));
        }
        if let Some(z) = name.strip_prefix("inZone") {
            let [zone] = any_zones(z)?[..] else { return Err(format!("filter {name}")) };
            return yes(Prop::InZone(zone));
        }
        if let Some(z) = name.strip_prefix("ThisTurnEnteredFrom_") {
            return yes(Prop::EnteredFrom(zone(z)?));
        }
        if let Some(n) = name.strip_prefix("named") {
            return yes(Prop::Named(n.replace(';', ",").replace('_', " ")));
        }
        for (prefix, make) in [
            ("power", Prop::Power as fn(Cmp, Amount) -> Prop),
            ("toughness", Prop::Toughness),
            ("cmc", Prop::ManaValue),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                let (cmp, to) = match rest {
                    // Java takes the remainder, which is negative for odd numbers below zero
                    "Even" => (Cmp::SameParity, Amount::Fixed(0)),
                    "Odd" => (Cmp::SameParity, Amount::Fixed(1)),
                    _ => self.compare(rest)?,
                };
                return yes(make(cmp, to));
            }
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
        if let Some(what) = name.strip_prefix("hasKeywordEnchant:") {
            return yes(Prop::Enchants(self.filter(what)?));
        }
        if let Some(walk) = name.strip_prefix("hasKeyword").filter(|k| k.starts_with("Landwalk:")) {
            return yes(Prop::Landwalk(walk.to_owned()));
        }
        // scripts always ask for both, so it does not matter which of them an ability is
        if matches!(name, "withCycling" | "withTypeCycling") {
            return yes(Prop::Cycles);
        }
        if let Some(who) = name.strip_prefix("ProtectedBy ") {
            return yes(Prop::ProtectedBy(Some(Box::new(self.defined(who)?))));
        }
        // "withFlash" would find flashback in Java
        let hidden = |k: &str| special_flags(k).and_then(|set| set.iter().next());
        if let Some(k) = name.strip_prefix("hasKeyword").and_then(|k| evergreen(k).or_else(|| hidden(k))) {
            return yes(Prop::Kw(k));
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
        if name.starts_with("Triggered")
            && self.trigger.is_some()
            && let Ok(d) = self.defined(name)
        {
            return yes(Prop::In(d));
        }
        if let Some(d) = name.strip_prefix("NotDefined") {
            return no(Prop::In(self.defined(d)?));
        }
        if let Some(fact) = self.fact(name)? {
            return yes(Prop::Fact(fact));
        }
        Err(format!("filter {}", name.split(' ').next().unwrap_or(name)))
    }

    /// `UnlessDefender$`, one property of a player. Java gives all of it to `Player.hasProperty`, so a `+`
    /// in it belongs to the filter for what the player controls.
    pub(crate) fn defender_is(self, name: &str) -> Lowered<Filter> {
        let (no, name) = name.strip_prefix('!').map_or((false, name), |name| (true, name));
        let mut who = alternative(Base::Player);
        who.props.push((no, self.player_prop(name)?));
        Ok(Filter(vec![who]))
    }

    pub(crate) fn player_prop(self, name: &str) -> Lowered<Prop> {
        if let Some(what) = name.strip_prefix("controls") {
            // Java: `PlayerProperty`, where a `\\` before a `_` keeps it in the filter
            let end = what.match_indices('_').map(|(i, _)| i).find(|i| !what[..*i].ends_with('\\'));
            let (filter, compare) = end.map_or((what, "GE1"), |i| (&what[..i], &what[i + 1..]));
            let (cmp, n) = self.compare(compare)?;
            return Ok(Prop::Controls(self.filter(&filter.replace("\\_", "_"))?, cmp, n));
        }
        if let Some(compare) = name.strip_prefix("life") {
            let (cmp, n) = self.compare(compare)?;
            return Ok(Prop::LifeTotal(cmp, n));
        }
        if let Some(prop) = self.player_is(name)? {
            return Ok(prop);
        }
        if let Some(compared) = self.compared(name)? {
            return Ok(Prop::Fact(compared));
        }
        Ok(match name {
            "You" => Prop::IsYou,
            "Opponent" | "Other" => Prop::IsOpponent,
            "IsRemembered" => Prop::Remembered,
            "IsTriggerRemembered" if self.recalls => Prop::Is(Box::new(Defined::Recalled)),
            "Active" => Prop::ActivePlayer,
            "descended" => Prop::Descended,
            "EnchantedController" => Prop::Is(Box::new(Defined::ControllerOf(Box::new(Defined::AttachedTo)))),
            "Chosen" => Prop::ChosenPlayer,
            _ if name.starts_with("PlayerUID_") => {
                let seat = name["PlayerUID_".len()..].parse().map_err(|_| format!("filter {name}"))?;
                Prop::Seat(seat)
            }
            "LostLifeThisTurn" => Prop::Fact(Fact::LostLife),
            "wasDealtDamageThisTurn" => Prop::Fact(Fact::DealtDamageThisTurn),
            "committedCrimeThisTurn" => Prop::Fact(Fact::Criminal),
            "CardOwner" => Prop::OwnsSource,
            "Activator" => Prop::ControlsSource,
            "isMonarch" => Prop::Monarch,
            "hasInitiative" => Prop::Initiative,
            "VenturedThisTurn" => Prop::Ventured,
            "BeenAttackedThisCombat" => Prop::Attacked,
            "attackedBySourceThisTurn" => Prop::Fact(Fact::AttackedBySource),
            _ if name.starts_with("Condition") => {
                let (head, stat) = name.split_once(' ').ok_or_else(|| format!("filter player {name}"))?;
                let (cmp, calc) = match head.strip_prefix("Condition").filter(|c| !c.is_empty()) {
                    Some(c) => (c[..2].to_owned(), c[2..].to_owned()),
                    None => ("GE".to_owned(), "1".to_owned()),
                };
                let (cmp, to) = self.compare(&format!("{cmp}{calc}"))?;
                let what = match self.player_count(Defined::You, false, stat) {
                    Some(Ok(Amount::Count(c))) => match *c {
                        Count::OfPlayers(_, _, what) => what,
                        _ => return Err(format!("filter player {head}")),
                    },
                    _ => return Err(format!("filter player {head}")),
                };
                Prop::Fact(Fact::PlayerIs { what, cmp, to })
            }
            _ if name.starts_with("wasDealtCombatDamageThisCombatBy ") => Prop::Fact(Fact::HitThisCombatBy(
                self.defined(name["wasDealtCombatDamageThisCombatBy ".len()..].trim())?,
            )),
            _ if name.starts_with("wasDealtCombatDamageThisTurnBy") => {
                let by = name["wasDealtCombatDamageThisTurnBy".len()..].trim();
                let (by, compare) = by.rsplit_once(' ').unwrap_or((by, "GE1"));
                let (cmp, n) = self.compare(compare)?;
                let by = self.filter(if by == "Source" { "Card.Self" } else { by })?;
                Prop::Fact(Fact::HitBy { by, cmp, n })
            }
            "withMostLife" => Prop::Fact(Fact::MostLife),
            "withMostCardsInHand" => Prop::Fact(Fact::MostCardsInHand),
            _ if name.starts_with("OpponentOf ") => {
                Prop::Fact(Fact::OpponentOf(self.defined(&name["OpponentOf ".len()..])?))
            }
            _ if name.starts_with("NotedFor") => Prop::Noted(name["NotedFor".len()..].to_owned()),
            "hasBlessing" => Prop::Blessed,
            "IsPoisoned" => Prop::HasPoison(1),
            "IsCorrupted" => Prop::HasPoison(3),
            "EnchantedBy" => Prop::Is(Box::new(Defined::EnchantedPlayer)),
            "TriggeredTarget" | "TriggeredDefendingPlayer" if self.trigger.is_some() => {
                Prop::Is(Box::new(self.defined(name)?))
            }
            // `HasCardsInCommand_Effect.namedSomething_GE1`
            _ if name.starts_with("HasCardsIn") && name.contains('_') => {
                let (place, rest) = name["HasCardsIn".len()..].split_once('_').unwrap_or_default();
                let (filter, compare) = rest.rsplit_once('_').ok_or_else(|| format!("filter player {name}"))?;
                let (cmp, n) = self.compare(compare)?;
                Prop::Fact(Fact::Holds { zone: zone(place)?, what: self.filter(filter)?, cmp, n })
            }
            _ if name.starts_with("HasCardsIn") => Prop::HasCardsIn(zone(&name["HasCardsIn".len()..])?),
            _ => return Err(format!("filter player {}", name.split(' ').next().unwrap_or(name))),
        })
    }

    pub(crate) fn type_or_color(self, name: &str) -> Option<Prop> {
        // `RedSource` is about where damage comes from
        let name = match name.strip_suffix("Source") {
            // Java: `CardStateProperty`, where something can make it colorless only for that
            Some(color @ ("White" | "Blue" | "Black" | "Red" | "Green")) => {
                return Colors::from_name(color).map(Prop::SourceColor);
            }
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

    /// `Defined$ You & Targeted`, for the parameters where Forge allows that.
    pub(crate) fn defined_list(self, text: &str) -> Lowered<Defined> {
        if !text.contains(" & ") {
            return self.defined(text);
        }
        text.split(" & ").map(|d| self.defined(d)).collect::<Lowered<_>>().map(Defined::All)
    }

    /// Something a filter refers to. It is asked without knowing which effect asks, so it cannot
    /// depend on that.
    fn defined_in_filter(self, text: &str) -> Lowered<Defined> {
        let d = self.defined(text)?;
        if depends_on_step(&d) { Err(format!("filter about {text}")) } else { Ok(d) }
    }

    /// Players or cards that either match a filter or are referred to by name.
    fn whose(self, text: &str) -> Lowered<Whose> {
        let base = text.split(['.', ',']).next().unwrap_or_default();
        if ["Player", "You", "Opponent"].contains(&base) {
            return self.filter(text).map(Whose::Matching);
        }
        self.defined_in_filter(text).map(Whose::Defined)
    }

    /// `targets` says whether the effect has targets of its own.
    pub(crate) fn defined_with(self, text: &str, targets: bool) -> Lowered<Defined> {
        // Java: `AbilityUtils.adjustTriggerContext`
        if let Some(rest) = text.strip_prefix("Spawner>")
            && self.reflexive
        {
            return self.defined_with(rest, targets);
        }
        if let Some(rest) = text.strip_prefix("Spawner>")
            && self.spawner.is_some()
        {
            let then = Lower { trigger: self.spawner, spawner: None, recalls: false, ..self };
            return Ok(Defined::Spawned(Box::new(then.defined_with(rest, false)?)));
        }
        if let Some(how) = text.strip_prefix("TriggeredSpellAbility>").and_then(paid)
            && self
                .trigger
                .and_then(crate::watched::keys)
                .is_some_and(|k| k.contains(&crate::watched::Key::SpellAbility))
        {
            return Ok(Defined::PaidForEvent(how));
        }
        // Java: the end of `AbilityUtils.getDefinedPlayers`
        if let Some(them) = text.strip_suffix("AndYou")
            && text.starts_with("Triggered")
        {
            return Ok(Defined::All(vec![Defined::You, self.defined_with(them, targets)?]));
        }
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
            "Targeted" | "TargetedCard" => Defined::AllTargets,
            "TargetedPlayer" => Defined::AllTargetedPlayers,
            "TargetedController" => controller(Defined::AllTargets),
            "TargetedOwner" => owner(Defined::AllTargets),
            "ThisTargetedPlayer" | "ThisTargetedCard" if targets => Defined::Targets,
            "ThisTargetedController" if targets => controller(Defined::Targets),
            "ThisTargetedOwner" if targets => owner(Defined::Targets),
            // in a filter, which does not know the parts
            "ThisTargetedPlayer" | "ThisTargetedCard" => Defined::ThisTargets,
            "ThisTargetedController" => controller(Defined::ThisTargets),
            "ThisTargetedOwner" => owner(Defined::ThisTargets),
            "ParentTarget" => Defined::ParentTargets,
            "TargetedSource" => Defined::TargetedSources,
            "ParentTargetedController" => controller(Defined::ParentTargets),
            "Remembered" | "RememberedCard" | "Player.IsRemembered" => Defined::Remembered,
            "RememberedLKI" => Defined::RememberedLki,
            "RememberedLast" => Defined::LastRemembered,
            "Imprinted" => Defined::Imprinted,
            // an effect made by `DamagePreventEffect` keeps it there
            "ShieldEffectTarget" if self.in_effect => Defined::Imprinted,
            "ImprintedLKI" => Defined::ImprintedLki,
            "RememberedPlayer" => Defined::RememberedPlayers,
            "ExiledWithSource" => Defined::ExiledWith,
            "CardController" => controller(Defined::Source),
            "CastSA>Collected" => Defined::PaidWhenCast(Paid::Collected),
            "Convoked" => Defined::Convoked,
            "CardOwner" => owner(Defined::Source),
            "CorrectedSelf" => now(Defined::Source),
            "ImprintedController" => controller(Defined::ImprintedLki),
            "ImprintedOwner" => owner(Defined::Imprinted),
            "ExiledWith" => Defined::ExiledWith,
            "TopOfLibrary" => Defined::TopOfLibrary(Box::new(Amount::Fixed(1))),
            "EachTopLibrary" => Defined::EachTopLibrary,
            "BottomOfLibrary" => Defined::BottomOfLibrary,
            "TopThirdOfLibrary" => Defined::TopThird { down: false },
            "TopThirdRoundedDownOfLibrary" => Defined::TopThird { down: true },
            "TopOfGraveyard" => Defined::TopOfGraveyard,
            "ParentTargetedOwner" => owner(Defined::ParentTargets),
            "TargetedOrController" => Defined::All(vec![Defined::AllTargets, controller(Defined::AllTargets)]),
            "TargetedAndYou" => Defined::All(vec![Defined::You, Defined::AllTargets]),
            // Java asks the card that was remembered, not what it has become
            "RememberedController" => controller(Defined::RememberedLki),
            "RememberedOwner" => owner(Defined::Remembered),
            "Enchanted" | "Equipped" => Defined::AttachedTo,
            "EnchantedPlayer" => Defined::EnchantedPlayer,
            "Promised" => Defined::Promised,
            "EnchantedController" | "EquippedController" => controller(Defined::AttachedTo),
            "EnchantedOwner" | "EquippedOwner" => owner(Defined::AttachedTo),
            // where they are now
            "SacrificedCards" => Defined::Now(Box::new(Defined::PaidWith(Paid::Sacrificed))),
            "ExiledCards" => Defined::Now(Box::new(Defined::PaidWith(Paid::Exiled))),
            "DiscardedCards" => Defined::Now(Box::new(Defined::PaidWith(Paid::Discarded))),
            _ if paid(text).is_some() => paid(text).map_or(Defined::You, Defined::PaidWith),
            "DirectRemembered" => Defined::RememberedLki,
            "ChosenCard" => now(Defined::ChosenCards),
            "ChosenCardController" => controller(Defined::ChosenCards),
            "ChosenCardOwner" => owner(Defined::ChosenCards),
            "ChosenPlayer" | "Player.Chosen" => Defined::ChosenPlayer,
            "ChoosingPlayer" => Defined::ModeChooser,
            // whoever controlled it before
            "TriggeredOriginalController" if self.trigger == Some(T::ChangesController) => Defined::TriggerPlayer,
            "TriggeredCauseController" if self.trigger == Some(T::Discarded) => {
                controller(Defined::Event(crate::watched::Key::Cause))
            }
            "ActivePlayer" | "Player.Active" => Defined::ActivePlayer,
            // there are no teams, and it is only asked about damage in combat
            "AttackingPlayer" if matches!(self.trigger, Some(T::DamageDoneOnce | T::DamageDone)) => {
                Defined::ActivePlayer
            }
            "EffectSource" if self.in_effect => Defined::EffectSource,
            "Caster" => Defined::Caster,
            "OriginalHost" => Defined::OriginalHost,
            "OriginalHostController" => controller(Defined::OriginalHost),
            "RememberedFirst" => Defined::First(Box::new(Defined::Remembered)),
            "DelayTriggerRememberedLKI" if self.recalls => Defined::Recalled,
            "DelayTriggerRemembered" if self.recalls => now(Defined::Recalled),
            "DelayTriggerRememberedController" if self.recalls => controller(Defined::Recalled),
            "ReplacedCard" | "ReplacedCardLKI" | "ReplacedPlayer" | "ReplacedTarget" if self.replacing.is_some() => {
                Defined::Replaced
            }
            "ReplacedCardController" | "ReplacedCardLKIController" | "ReplacedTargetController"
                if self.replacing.is_some() =>
            {
                controller(Defined::Replaced)
            }
            "ReplacedCards" if self.replaces(ReplacementType::Cascade) => Defined::ReplacedCards,
            "ReplacedSource" if self.replaces(ReplacementType::DamageDone) || self.replaces(ReplacementType::Draw) => {
                Defined::ReplacedSource
            }
            "ReplacedCause" if self.replaces(ReplacementType::AssembleContraption) => Defined::ReplacedSource,
            "ReplacedSourceController" if self.replaces(ReplacementType::DamageDone) => {
                controller(Defined::ReplacedSource)
            }
            _ if text.contains(" & ") => {
                let parts = text.split(" & ").map(|one| self.defined_with(one, targets));
                Defined::All(parts.collect::<Lowered<_>>()?)
            }
            _ if text.starts_with("Top_") && text.ends_with("OfLibrary") => {
                let n = text.split('_').nth(1).unwrap_or_default();
                Defined::TopOfLibrary(Box::new(self.amount(n)?))
            }
            _ if text.starts_with("TriggeredLastStateBattlefieldLKICopy.") && self.trigger == Some(T::LosesGame) => {
                // Java puts "Card." before each of them
                let valids = text["TriggeredLastStateBattlefieldLKICopy.".len()..].split(',');
                let valids: Vec<_> = valids.map(|v| format!("Card.{v}")).collect();
                Defined::LastField(self.filter(&valids.join(","))?)
            }
            _ if text.starts_with("ValidAll ") => {
                let filter = self.filter(&text["ValidAll ".len()..])?;
                let places = zones("All")?;
                Defined::All(places.into_iter().map(|z| Defined::Valid(z, filter.clone())).collect())
            }
            _ if text.starts_with("Valid") && text.contains(' ') => {
                let (place, filter) = text.split_once(' ').unwrap_or_default();
                let place = match &place["Valid".len()..] {
                    "" => Zone::Battlefield,
                    name => zone(name)?,
                };
                Defined::Valid(place, self.filter(filter)?)
            }
            // what comes after the first dot is asked of the result
            _ if (text.starts_with("AttachedTo ") || text.starts_with("AttachedBy ")) && text.contains('.') => {
                let (of, rest) = text.split_once('.').unwrap_or_default();
                let parts: Vec<_> = rest.split(',').map(|p| format!("Card.{p}")).collect();
                Defined::Where(Box::new(self.defined_with(of, targets)?), self.filter(&parts.join(","))?)
            }
            _ if text.starts_with("AttachedTo ") => {
                Defined::AttachmentsOf(Box::new(self.defined(&text["AttachedTo ".len()..])?))
            }
            _ if text.starts_with("AttachedBy ") => {
                Defined::HostOf(Box::new(self.defined(&text["AttachedBy ".len()..])?))
            }
            // Java looks at all players if it does not know what comes before the dot, and at no cards
            _ if text.starts_with('.') => self.defined_with(&format!("Player{text}"), targets)?,
            _ if text.contains('.')
                && (!text.contains(' ') || text.starts_with("Remembered.") || text.starts_with("RememberedLKI.")) =>
            {
                let (name, rest) = text.split_once('.').unwrap_or_default();
                // what an attacker attacks can be a planeswalker as well, but these are only about players
                let defender = name == "TriggeredDefender" && rest == "Opponent";
                let players = defender
                    || ["Player", "Opponent", "You", "Registered"].contains(&name)
                    || ["Owner", "Controller", "Player", "ManaSpender"].iter().any(|end| name.ends_with(end));
                let of = self.defined_with(name, targets)?;
                let base = if players { "Player" } else { "Card" };
                let parts: Vec<_> = rest.split(',').map(|p| format!("{base}.{p}")).collect();
                Defined::Where(Box::new(of), self.filter(&parts.join(","))?)
            }
            "Registered" => Defined::Players,
            "SourceController" => controller(Defined::Source),
            // everybody else is an opponent
            "NextPlayerToYourLeft" | "NextOpponentToYourLeft" => Defined::NextTo(true),
            "NextPlayerToYourRight" | "NextOpponentToYourRight" => Defined::NextTo(false),
            _ if text.starts_with("Opponent.HasCardsIn") => {
                Defined::Where(Box::new(Defined::Opponents), self.filter(text)?)
            }
            // a seat
            _ if text.starts_with("PlayerUID_") => {
                Defined::Where(Box::new(Defined::Players), self.filter(&format!("Player.{text}"))?)
            }
            // players by what is true of them, even if that is about other players
            _ if ["Player.", "Opponent.", "You."].iter().any(|b| text.starts_with(b))
                && text.contains(' ')
                && !text.contains(" & ") =>
            {
                Defined::Where(Box::new(Defined::Players), self.filter(text)?)
            }
            _ if let Some((all, some)) = all_but(text) => {
                Defined::Except(Box::new(all), Box::new(self.defined_with(some, targets)?))
            }
            // Decaying Soil gives itself the ability of its trigger as one to activate, which then finds nothing
            "TriggeredNewCardLKICopy" if self.trigger.is_none() => Defined::All(Vec::new()),
            _ if text.starts_with("Flipped") => Defined::Flipped { heads: text == "FlippedHeads" },
            _ if self.trigger.is_none() => return Err(format!("defined {text}")),
            _ if let Some(d) = self.trigger.and_then(|t| self.watched_object(t, text)) => d?,
            "TriggeredCardLKILKICopy" if self.trigger == Some(T::ChangesZone) => Defined::TriggerCardBefore,
            // Java: effects call `Card.setController` before `GameAction.changeZone` copies the card
            "TriggeredCardLKIController" if self.trigger == Some(T::ChangesZone) => controller(Defined::TriggerCard),
            "TriggeredNewCardLKICopy" | "TriggeredNewCard" => Defined::NewTriggerCard,
            "TriggeredCardLKICopy" => Defined::TriggerCard,
            // a spell is what it was when it was cast
            "TriggeredCardLKILKICopy" if self.trigger == Some(T::SpellCast) => Defined::TriggerCard,
            "TriggeredExploitedLKICopy" if self.trigger == Some(T::Exploited) => Defined::TriggerTarget,
            "TriggeredCard" => now(Defined::TriggerCard),
            "TriggeredCardController" => controller(Defined::TriggerCard),
            "TriggeredCardOpponent" => {
                Defined::Except(Box::new(Defined::Players), Box::new(controller(Defined::TriggerCard)))
            }
            "TriggeredCardOwner" => owner(Defined::TriggerCard),
            "TriggeredAttackerLKICopy" if blocks => Defined::TriggerTarget,
            "TriggeredAttacker" if blocks => now(Defined::TriggerTarget),
            "TriggeredAttackerLKICopy" | "TriggeredSourceLKICopy" => Defined::TriggerCard,
            "TriggeredAttacker" | "TriggeredSource" => now(Defined::TriggerCard),
            "TriggeredBlockerLKICopy" if blocks => Defined::TriggerCard,
            "TriggeredBlocker" if blocks => now(Defined::TriggerCard),
            "TriggeredBlockersLKICopy" if self.trigger == Some(T::AttackerBlocked) => Defined::Event(Key::Blockers),
            "TriggeredBlockers" if self.trigger == Some(T::AttackerBlocked) => now(Defined::Event(Key::Blockers)),
            "TriggeredAttackersLKICopy" if blocks => Defined::Event(Key::Attackers),
            "TriggeredAttackers" if blocks => now(Defined::Event(Key::Attackers)),
            "TriggeredSourceController" => controller(Defined::TriggerCard),
            "TriggeredTargetLKICopy" => Defined::TriggerTarget,
            "TriggeredObjectLKICopy" if self.trigger == Some(TriggerType::Unattached) => Defined::TriggerTarget,
            "TriggeredTarget" => now(Defined::TriggerTarget),
            "TriggeredTargetController" => controller(Defined::TriggerTarget),
            "TriggeredPlayer" | "TriggeredActivator" => Defined::TriggerPlayer,
            "TriggeredDefendingPlayer" => Defined::DefendingPlayer,
            "DefendingPlayer" => Defined::AttackedBySource,
            "AttackingPlayer" => Defined::AttackingPlayer,
            "TriggeredAttackerController" if blocks => controller(Defined::TriggerTarget),
            "TriggeredAttackerController" => controller(Defined::TriggerCard),
            "TriggeredAttackerOwner" if !blocks => owner(Defined::TriggerCard),
            "TriggeredEnlisted" if self.trigger == Some(T::Enlisted) => now(Defined::TriggerTarget),
            "TriggeredBlockerController" if blocks => controller(Defined::TriggerCard),
            "TriggeredCards" if self.trigger == Some(T::SeekAll) => now(Defined::Event(Key::Cards)),
            "TriggeredDefender" if matches!(self.trigger, Some(T::Attacks | T::AttackerBlocked)) => {
                now(Defined::TriggerTarget)
            }
            _ => return Err(format!("defined {text}")),
        })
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

    /// A sub-ability that another effect contains. It gets no targets of its own.
    pub(crate) fn nested(self, name: &str) -> Lowered<Arc<Effect>> {
        let effect = self.sub(name)?;
        if effect.chain().any(|e| e.target.is_some()) {
            return Err(format!("sub-ability {name} with targets"));
        }
        if effect.chain().any(|e| matches!(e.op, Op::Charm { .. })) {
            return Err(format!("sub-ability {name} with modes"));
        }
        Ok(effect)
    }

    /// A sub-ability that another effect contains, which may have targets that nobody ever chooses. Java:
    /// `SpellAbility.setupTargets` only goes through `SubAbility$`, and so an ability that is run as part of
    /// another one (`WinSubAbility$` of a coin flip) has none when it resolves, and does what it does to nothing.
    pub(crate) fn nested_untargeted(self, name: &str) -> Lowered<Arc<Effect>> {
        let effect = self.sub(name)?;
        if effect.chain().any(|e| matches!(e.op, Op::Charm { .. })) {
            return Err(format!("sub-ability {name} with modes"));
        }
        Ok(effect)
    }

    /// A sub-ability that can only be chosen if some requirements are met.
    pub(crate) fn restricted(self, name: &str) -> Lowered<(Arc<Effect>, Vec<Condition>)> {
        const THESE: [&str; 6] =
            ["IsPresent", "PresentDefined", "PresentCompare", "PresentZone", "CheckSVar", "SVarCompare"];
        let Some(SVar::Ability(a)) = self.face.svars.get(name) else { return Ok((self.nested(name)?, Vec::new())) };
        if !THESE.iter().any(|key| a.params.contains(key)) {
            return Ok((self.nested(name)?, Vec::new()));
        }
        let conditions = self.conditions(&Reader::new(a.api.name(), &a.params), "")?;
        let (mut face, mut rest) = (Face::clone(self.face), a.clone());
        for key in THESE {
            rest.params.remove(key);
        }
        face.svars.insert(name, SVar::Ability(rest));
        let effect = self.with_face(&face).nested(name)?;
        Ok((effect, conditions))
    }

    /// What the script says a sub-ability does.
    pub(crate) fn description(self, name: &str) -> String {
        match self.face.svars.get(name) {
            Some(SVar::Ability(a)) => a.params.get("SpellDescription").unwrap_or(name).to_owned(),
            _ => name.to_owned(),
        }
    }

    pub(crate) fn token(self, script: &str) -> Lowered<Arc<CardRules>> {
        (self.tokens)(script)
    }

    /// The types to choose from for `Type$ kind`. Java: `ChooseTypeEffect`.
    pub(crate) fn types_to_choose(self, kind: &str) -> Option<Vec<String>> {
        let section = |name: &str| self.types.section(name).to_vec();
        Some(match kind {
            "Card" => CoreType::ALL.iter().map(|t| t.name().to_owned()).collect(),
            "Creature" => section("CreatureTypes"),
            "Basic Land" => section("BasicTypes"),
            "Nonbasic Land" => section("LandTypes"),
            "Land" => [section("BasicTypes"), section("LandTypes")].concat(),
            "Planeswalker" => section("WalkerTypes"),
            _ => return None,
        })
    }

    /// An effect that Forge writes itself, in the language of scripts.
    pub(crate) fn scripted_effect(self, api: ApiType, params: &str) -> Lowered<Arc<Effect>> {
        let params = Params::parse(params).0;
        self.effect(&Ability { kind: AbilityKind::Sub, api, cost: None, targets: None, params, links: Vec::new() })
    }

    /// What a trigger does, and what has to be paid for it. `AB$` with a cost there is not an
    /// activated ability.
    pub(crate) fn executed(self, name: &str) -> Lowered<(Arc<Effect>, Option<Cost>)> {
        let Some(SVar::Ability(a)) = self.face.svars.get(name) else { return Err(format!("sub-ability {name}")) };
        if a.kind == AbilityKind::Sub && a.cost.is_none() {
            return self.running(name, || self.effect(a)).map(|effect| (effect, None));
        }
        if a.kind == AbilityKind::Spell {
            return Err(format!("sub-ability {name}"));
        }
        let r = Reader::new(a.api.name(), &a.params);
        let free = r.get("Cost") == Some("0");
        let announced = r.get("Announce");
        let l = Lower { x_names: announced.as_slice(), ..self };
        let mut cost = a.cost.as_ref().map(|c| l.cost(c)).transpose()?;
        if announced.is_some() && cost.as_ref().is_none_or(|c| c.times_x.is_none()) {
            return Err(format!("param {} Announce", a.api));
        }
        if let Some(cost) = &mut cost {
            l.own_changes(&r, cost)?;
        }
        let own_x = cost.as_ref().is_some_and(Cost::asks_x);
        let effect = Lower { own_x, ..l }.effect_from(a, &r)?;
        r.finish()?;
        Ok((effect, cost.filter(|_| !free)))
    }

    /// Translates what an SVar does, unless that is being translated already in the same way, around this. Java looks
    /// an SVar up by name each time it runs it, so an ability can run itself again: Discord, Lord of Disharmony
    /// makes an effect whose ability ends in an immediate trigger that runs the ability that made the effect. Such a
    /// reference is only filled in once the translation around it is done, and found by name as it runs.
    fn running(self, name: &str, translate: impl FnOnce() -> Lowered<Arc<Effect>>) -> Lowered<Arc<Effect>> {
        type Slot = Arc<std::sync::OnceLock<Arc<Effect>>>;
        thread_local! {
            static RUNNING: RefCell<Vec<(String, Slot, Cell<bool>)>> = const { RefCell::new(Vec::new()) };
        }
        /// Takes this translation off the list again, also if it panics.
        struct Done(bool);
        impl Drop for Done {
            fn drop(&mut self) {
                if !self.0 {
                    RUNNING.with_borrow_mut(Vec::pop);
                }
            }
        }
        // everything that makes the translation come out differently
        let key = format!(
            "{name} {:p} {:?} {:?} {} {} {} {} {} {} {:?} {} {:?} {}",
            self.face,
            self.trigger,
            self.replacing,
            self.replaces_self,
            self.in_effect,
            self.recalls,
            self.reflexive,
            self.giving,
            self.inside,
            self.x_names,
            self.own_x,
            self.spawner,
            self.of_copies,
        );
        let again = RUNNING.with_borrow(|running| {
            running.iter().find(|(k, ..)| *k == key).map(|(_, slot, used)| {
                used.set(true);
                Arc::clone(slot)
            })
        });
        if let Some(slot) = again {
            return Ok(simple(Op::Act(Arc::new(crate::effects::Again { name: name.to_owned(), slot }))));
        }
        let slot = Arc::new(std::sync::OnceLock::new());
        RUNNING.with_borrow_mut(|running| running.push((key, Arc::clone(&slot), Cell::new(false))));
        let mut done = Done(false);
        let effect = translate();
        done.0 = true;
        let used = RUNNING.with_borrow_mut(|running| running.pop().is_some_and(|(_, _, used)| used.get()));
        let effect = effect?;
        if used {
            // `Again` runs it as part of another effect, which has no targets of its own for it
            if effect.chain().any(|e| e.target.is_some() || matches!(e.op, Op::Charm { .. })) {
                return Err(format!("sub-ability {name} that runs itself with targets"));
            }
            let _ = slot.set(Arc::clone(&effect));
        }
        Ok(effect)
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
        // Java: `AbilityFactory.parseAbilityCost`. What belongs to another ability has no cost, whatever it says
        if a.kind == AbilityKind::Sub {
            r.get("Cost");
        }
        if self.face.types.core.contains(&CoreType::Dungeon) {
            // see `Lower::rooms`
            r.get("RoomName");
            r.get("NextRoom");
        }
        let target = self.target_spec(a.api, r)?;
        // read with the keyword that makes them count
        let has = |k| self.face.keywords.iter().any(|line| line.keyword == Some(k));
        // the same for what a mode is worth
        let worth = |a: &Ability| a.api == ApiType::Charm && a.params.contains("Pawprint");
        if self.face.abilities.iter().any(worth) {
            r.get("Pawprint");
        }
        if r.get("ModeCost").is_some() && !has(Keyword::Spree) && !has(Keyword::Tiered) {
            return Err(format!("param {} ModeCost", a.api));
        }
        let op = self.op(a.api, r, target.is_some())?;
        let mut conditions = self.conditions(r, "Condition")?;
        // Java only looks for names that it knows, and one script has its text there
        if let Some(name) = r.get("Condition").filter(|name| !name.starts_with("Add one mana")) {
            let mut condition = self.named_condition(name)?;
            if name == "OptionalCost" && !r.flag("ConditionOptionalPaid")? {
                condition.cmp = Cmp::Lt;
            }
            conditions.push(condition);
        }
        let unless = match r.get("UnlessCost") {
            None => None,
            Some(text) => {
                let (cost, cost_of) = match text.strip_prefix("DefinedCost_") {
                    None => (self.unless_cost(text, r)?, None),
                    Some(of) => {
                        let (d, change) = of.split_once('_').unwrap_or((of, "Plus0"));
                        let sign = if change.starts_with("Minus") { -1 } else { 1 };
                        let n: i32 = change
                            .trim_start_matches(char::is_alphabetic)
                            .parse()
                            .map_err(|_| r.bad("UnlessCost", text))?;
                        (Cost::default(), Some((self.defined_with(d, target.is_some())?, sign * n)))
                    }
                };
                let payer =
                    self.defined_with(r.get("UnlessPayer").unwrap_or("TargetedController"), target.is_some())?;
                // only for people
                r.get("ShowCurrentCard");
                let then = match r.get("UnlessResolveSubs") {
                    None => None,
                    Some("WhenPaid") => Some(true),
                    Some("WhenNotPaid") => Some(false),
                    Some(w) => return Err(r.bad("UnlessResolveSubs", w)),
                };
                Some(Unless {
                    cost,
                    cost_of,
                    payer,
                    switched: r.flag("UnlessSwitched")?,
                    then,
                    remember: r.get("RememberDiscarded").is_some(),
                })
            }
        };
        let next = r.get("SubAbility").map(|name| self.sub(name)).transpose()?;
        // Java: `CharmEffect.makeChoices` starts by taking away whatever follows, so only the modes are left
        let next = next.filter(|_| !matches!(op, Op::Charm { .. }));
        let remember_targets = r.flag("RememberTargets")?;
        let forget_others = r.flag("ForgetOtherTargets")?;
        let mana = a.cost.as_ref().and_then(|c| c.mana.as_ref());
        let remember_mana = match (r.flag("RememberCostMana")?, mana) {
            (false, _) => None,
            (true, None) => return Err(format!("param {} RememberCostMana", a.api)),
            (true, Some(mana)) => {
                let xs = mana.symbols.iter().filter(|s| **s == ManaSymbol::X).count() as i32;
                Some((mana.mana_value(), xs))
            }
        };
        let effect = Effect { op, target, conditions, unless, remember_targets, remember_mana, forget_others, next };
        let effect = Arc::new(effect);
        if a.kind == AbilityKind::Sub {
            r.finish()?;
        }
        Ok(effect)
    }

    fn target_spec(self, api: ApiType, r: &Reader<'_>) -> Lowered<Option<TargetSpec>> {
        let divide = match r.peek("DividedAsYouChoose") {
            Some(n) if api != ApiType::DealDamage => Some(self.amount(n)?),
            _ => None,
        };
        if api == ApiType::PutCounter && r.peek("Support").is_some() && r.peek("ValidTgts").is_none() {
            let others = self.face.types.core.iter().any(|t| !matches!(t, CoreType::Instant | CoreType::Sorcery));
            return Ok(Some(TargetSpec {
                filter: self.filter(if others { "Creature.Other" } else { "Creature" })?,
                zones: vec![Zone::Battlefield],
                min: Amount::Fixed(0),
                max: self.amount(r.need("Support")?)?,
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
            }));
        }
        // Java: `EarthbendEffect.buildSpellAbility`
        let own = (api == ApiType::Earthbend).then_some("Land.YouCtrl");
        let Some(filter) = r.get("ValidTgts").or(own) else { return Ok(None) };
        // Java: `CardProperty`, `NotDefined`, where only this one is in any script
        let other = filter.contains(".NotDefinedParentTarget");
        let filter_text = filter;
        let filter = self.filter(&filter.replace(".NotDefinedParentTarget", ""))?;
        let moves = matches!(api, ApiType::ChangeZone | ApiType::ChangeZoneAll);
        let players = filter.0.iter().any(|a| matches!(a.base, Base::Player | Base::You | Base::Opponent | Base::Any));
        let zones = match (r.get("TgtZone"), r.get("Origin")) {
            _ if matches!(
                api,
                ApiType::Counter | ApiType::CopySpellAbility | ApiType::ChangeTargets | ApiType::ControlSpell
            ) =>
            {
                vec![Zone::Stack]
            }
            // where the cards are moved from is also where they are targeted
            (_, Some(origin)) if moves && !players => zones(origin)?,
            (Some(z), _) => zones(z)?,
            _ => vec![Zone::Battlefield],
        };
        let mut limits = Vec::new();
        // the part before is the last one with targets when these are chosen
        let seen_before = |d: &str| match d {
            "ParentTarget" => Ok(Defined::Targets),
            "ParentTargetedController" => Ok(Defined::ControllerOf(Box::new(Defined::Targets))),
            d => self.defined(d),
        };
        if let Some(d) = r.get("TargetsWithDefinedController") {
            limits.push(TargetLimit::ControllerIn(seen_before(d)?));
        }
        for (key, limit) in [
            ("TargetsWithSameController", TargetLimit::SameController),
            ("TargetsWithDifferentControllers", TargetLimit::DifferentControllers),
            ("TargetsForEachPlayer", TargetLimit::EachPlayer),
            ("TargetingPlayerControls", TargetLimit::Choosers),
            ("TargetsWithDifferentCMC", TargetLimit::DifferentManaValue),
            ("TargetsWithDifferentNames", TargetLimit::DifferentNames),
            ("TargetsWithSameCreatureType", TargetLimit::SameCreatureType),
            ("TargetsWithoutSameCreatureType", TargetLimit::NoSharedCreatureType),
            ("TargetsWithSameCardType", TargetLimit::SameCardType),
            ("TargetsWithEqualToughness", TargetLimit::SameToughness),
        ] {
            if r.flag(key)? {
                limits.push(limit);
            }
        }
        if let Some(d) = r.get("TargetsWithSharedCardType") {
            let d = if d == "ParentTarget" { Defined::Targets } else { self.defined(d)? };
            let kinds = r.get("TargetsWithSharedTypes").into_iter().flat_map(|t| t.split(','));
            let kinds = kinds.map(|t| CoreType::from_script(t).ok_or_else(|| r.bad("TargetsWithSharedTypes", t)));
            limits.push(TargetLimit::TypeOf(d, kinds.collect::<Lowered<_>>()?));
        }
        match r.get("TargetsWithControllerProperty") {
            None => {}
            Some("cmcLECardsInGraveyard") => limits.push(TargetLimit::ManaValueUpToGraveyard),
            Some("powerLECardsInGraveyard") => limits.push(TargetLimit::PowerUpToGraveyard),
            Some(p) => return Err(r.bad("TargetsWithControllerProperty", p)),
        }
        match r.get("TargetsWithRelatedProperty") {
            None => {}
            Some("LEPower") => limits.push(TargetLimit::PowerUpTo),
            Some("LECMC") => limits.push(TargetLimit::ManaValueUpTo),
            Some(p) => return Err(r.bad("TargetsWithRelatedProperty", p)),
        }
        if let Some(n) = r.get("MaxTotalTargetCMC") {
            limits.push(TargetLimit::TotalManaValue(self.amount(n)?));
        }
        if let Some(n) = r.get("MaxTotalTargetPower") {
            limits.push(TargetLimit::TotalPower(self.amount(n)?));
        }
        if other {
            limits.push(TargetLimit::NoneOf(seen_before("ParentTarget")?));
        }
        // Java: `StaticAbilityCantTarget` looks at the text of `ValidTgts`; only Wall of Shadows asks, for Walls
        if filter_text.contains("Wall") {
            limits.push(TargetLimit::Written(filter_text.to_string()));
        }
        if moves && let Some(kind) = r.get("TargetType") {
            limits.push(TargetLimit::Kind(self.filter(kind)?));
        }
        Ok(Some(TargetSpec {
            filter,
            min: r.get("TargetMin").map_or(Ok(Amount::Fixed(1)), |v| self.amount(v))?,
            max: r.get("TargetMax").map_or(Ok(Amount::Fixed(1)), |v| self.amount(v))?,
            at_first: match r.get("ValidAfterStack") {
                None => None,
                // Java: `SpellAbility.isLegalAfterStack`, and the ability is taken back otherwise
                Some(text) => match text.strip_prefix("Ability.IsTargeting ") {
                    Some(f) => Some(self.filter(f)?),
                    None => return Err(r.bad("ValidAfterStack", text)),
                },
            },
            unique: r.flag("TargetUnique")?,
            limits,
            divide,
            at_random: r.get("TargetsAtRandom").is_some(),
            random_number: r.get("RandomNumTargets").is_some(),
            radiance: r.peek("Radiance").is_some(),
            chooser: r.get("TargetingPlayer").map(seen_before).transpose()?,
            targeting: r.get("TargetValidTargeting").map(|f| self.filter(f)).transpose()?,
            any_ability: zones[..] == [Zone::Stack] && r.peek("TargetType").is_none(),
            zones,
            spells: r
                .get("TargetType")
                .filter(|t| !moves && *t != "Spell")
                .map(|t| self.spell_filter(t))
                .transpose()?,
        }))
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
            ApiType::Nothing => Op::Nothing,
            // only there for how the text looks
            ApiType::BlankLine => Op::Nothing,
            ApiType::TargetOnly if !["RememberObjects", "ImprintCards"].iter().any(|key| r.peek(key).is_some()) => {
                aim.mark();
                Op::Nothing
            }
            ApiType::DealDamage
            | ApiType::DamageAll
            | ApiType::Tap
            | ApiType::Untap
            | ApiType::Sacrifice
            | ApiType::Destroy
            | ApiType::DestroyAll
                if let Some(op) = crate::effects::richer(self, api, r, &aim)? =>
            {
                op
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
                cards: r.get("ValidCards").map(|f| self.filter_by_type(f)).transpose()?,
                players: r.get("ValidPlayers").map(|p| self.defined(p)).transpose()?,
                amount: self.amount(r.need("NumDmg")?)?,
            },
            ApiType::GainLife => {
                Op::GainLife { who: aim.defined_first("You")?, amount: self.amount(r.need("LifeAmount")?)? }
            }
            ApiType::LoseLife => Op::LoseLife { who: who("You")?, amount: self.amount(r.need("LifeAmount")?)? },
            ApiType::PutCounter | ApiType::PutCounterAll
                if let Some(op) = crate::effects::richer(self, api, r, &aim)? =>
            {
                op
            }
            ApiType::PutCounter => Op::PutCounters {
                // Java: `AbilityUtils.getDefinedPlayers` takes a name that it does not know for everyone
                what: match aim.defined_first("Self")? {
                    what if r.get("Defined").is_some_and(|d| d.starts_with("AttachedBy ")) => {
                        Defined::All(vec![Defined::Players, what])
                    }
                    // `TargetedCard` is no player, although the same spell can have targeted one
                    what if r.get("Defined").is_some_and(|d| d.ends_with("Card")) => Defined::OnlyCards(Box::new(what)),
                    what => what,
                },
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
                filter: self.filter_by_type(r.need("ValidCards")?)?,
                regenerate: r.get("NoRegen").is_none(),
            },
            // equip and fortify; nothing else may say this
            ApiType::Attach if targets && r.flag("FromKeyword")? => {
                aim.mark();
                Op::AttachSource
            }
            ApiType::Unattach => {
                // Java: `getDefinedCardsOrTargeted`, and the creature that the spell targets is the target here
                let what = match r.get("Defined") {
                    Some("Valid Equipment.AttachedTo Card.targetedBy") if targets => {
                        aim.mark();
                        let all = Defined::AttachmentsOf(Box::new(Defined::TargetedCards));
                        Defined::Where(Box::new(all), self.filter("Equipment")?)
                    }
                    Some(d) if targets => return Err(r.bad("Defined", d)),
                    _ => who("Self")?,
                };
                Op::Act(Arc::new(crate::effects::Unattach(what)))
            }
            ApiType::Sacrifice if r.get("Echo").or_else(|| r.get("CumulativeUpkeep")).is_some() => {
                r.get("SacValid");
                let cumulative = r.get("Echo").is_none();
                let text = r.get("Echo").or_else(|| r.get("CumulativeUpkeep")).unwrap_or_default();
                let cost = self.cost(&ScriptCost::parse(text).map_err(|e| format!("cost {e}"))?)?;
                if cumulative && !crate::effects::upkeep::can_add_up(&cost) {
                    return Err("cost of cumulative upkeep that is worked out".to_owned());
                }
                Op::Act(Arc::new(crate::effects::upkeep::Keep { cost, cumulative }))
            }
            // Java does not look at `ChangeNum$` here; it is `Amount$` that says how many
            ApiType::Sacrifice => {
                r.get("ChangeNum");
                match r.get("SacValid") {
                    None | Some("Self") if !targets => {
                        if r.get("Defined").is_some_and(|d| !["Self", "Card.Self", "You"].contains(&d)) {
                            return Err("param Sacrifice Defined".to_owned());
                        }
                        Op::SacrificeSource
                    }
                    Some(f) => {
                        let filter = self.filter_by_type(f)?;
                        Op::Sacrifice { who: who("You")?, filter, amount: amount("Amount", "1")? }
                    }
                    None => return Err("param Sacrifice without SacValid".to_owned()),
                }
            }
            ApiType::Tap => Op::Tap { what: who("Self")? },
            ApiType::Untap if r.params.get("UntapUpTo").is_none() => Op::Untap { what: who("Self")? },
            ApiType::TapAll | ApiType::UntapAll
                if ["RememberTapped", "TapperController", "RememberUntapped", "ControllerUntaps"]
                    .iter()
                    .all(|key| r.peek(key).is_none())
                    && !(api == ApiType::UntapAll && targets && r.peek("Defined").is_some()) =>
            {
                Op::TapAll {
                    whose: whose()?,
                    filter: self.filter_by_type(r.need("ValidCards")?)?,
                    untap: api == ApiType::UntapAll,
                }
            }
            ApiType::Counter
                if [
                    "Defined",
                    "Destination",
                    "Optional",
                    "RememberCountered",
                    "RememberForCounter",
                    "RememberCounteredCMC",
                    "RememberSplicedOntoCounteredSpell",
                    "RememberCounteredSA",
                    "ConditionWouldDestroy",
                    "DestroyPermanent",
                    "DestinationChoice",
                ]
                .iter()
                .any(|key| r.peek(key).is_some())
                    || r.peek("TargetType").is_some_and(|t| t != "Spell") =>
            {
                crate::effects::richer(self, api, r, &aim)?.ok_or("effect Counter")?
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
                // only for the text people see
                r.get("AdditionalDescription");
                let fresh = match r.get("ChoiceRestriction") {
                    None => None,
                    Some("ThisTurn") => Some(Fresh::ThisTurn),
                    Some("ThisGame") => Some(Fresh::EverSince),
                    Some("YourLastCombat") => Some(Fresh::LastCombat),
                    Some(other) => return Err(r.bad("ChoiceRestriction", other)),
                };
                let repeat = r.flag("CanRepeatModes")?;
                let random = match r.get("Random") {
                    None => None,
                    Some("Compare") => {
                        let (cmp, to) = self.compare(r.need("RandomCompare")?)?;
                        Some(vec![Condition { value: self.amount(r.need("RandomCompareSVar")?)?, cmp, to }])
                    }
                    Some(_) => Some(Vec::new()),
                };
                let modes = r.need("Choices")?.split(',').map(|name| match self.face.svars.get(name) {
                    Some(SVar::Ability(a)) => {
                        Ok((self.sub(name)?, a.params.get("SpellDescription").unwrap_or(name).to_owned()))
                    }
                    _ => Err(format!("sub-ability {name}")),
                });
                let print = |name: &str| match self.face.svars.get(name) {
                    Some(SVar::Ability(a)) => {
                        let n = a.params.get("Pawprint").unwrap_or("1");
                        n.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| r.bad("Pawprint", n))
                    }
                    _ => Err(format!("sub-ability {name}")),
                };
                let prints = match r.get("Pawprint") {
                    None => Vec::new(),
                    Some(_) => r.need("Choices")?.split(',').map(print).collect::<Lowered<_>>()?,
                };
                Op::Charm {
                    prints,
                    modes: modes.collect::<Lowered<_>>()?,
                    min: self.amount(min)?,
                    max: self.amount(max)?,
                    repeat,
                    fresh,
                    random,
                    optional: r.flag("Optional")?,
                    // Java: `CharmEffect.makeChoices` only knows opponents
                    by_opponent: match r.get("Chooser") {
                        None => false,
                        Some("Opponent") => true,
                        Some(who) => return Err(r.bad("Chooser", who)),
                    },
                }
            }
            ApiType::Mana | ApiType::ManaReflected => {
                aim.mark();
                let optional = api == ApiType::Mana && r.get("Optional").is_some();
                let made = self.produced(r, targets)?;
                if optional { Op::Act(Arc::new(crate::effects::MayMakeMana(made))) } else { Op::Mana(made) }
            }
            _ => crate::effects::lower(self, api, r, &aim)?,
        };
        // targets that nothing looks at would make the card do something else
        if targets && !aim.used.get() {
            return Err(format!("param {} ValidTgts", r.what));
        }
        crate::effects::then_dying(self, api, r, targets, op)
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
        let not = if prefix.is_empty() { None } else { r.get("ConditionNotPresent") };
        if !prefix.is_empty() && not.is_none() && r.peek("ConditionPresent").is_none() {
            // it only says how many of those there have to be
            r.get("ConditionCompare");
        }
        // Forge only looks at this if there is something that has to be present
        r.get(if prefix.is_empty() { "PresentDefined" } else { "ConditionDefined" });
        if let (false, Some(text), Some(d)) = (prefix.is_empty(), r.get(names[0]), r.get("ConditionDefined"))
            && self.asks_spells(d, text)
        {
            let (cmp, to) = self.compare(r.get(names[1]).unwrap_or("GE1"))?;
            r.get(names[2]);
            let spells = self.defined_with(d, r.get("ValidTgts").is_some())?;
            let found = Measured::Spells(spells, Box::new(self.spell_filter(text)?));
            out.push(Condition { value: Amount::Count(Box::new(Count::Measured(found))), cmp, to });
        } else if let Some(filter) = r.get(names[0]).or(not) {
            let mut filter = self.filter(filter)?;
            let compare = if not.is_some() { "EQ0" } else { r.get(names[1]).unwrap_or("GE1") };
            let (cmp, to) = self.compare(compare)?;
            let about = r.get(if prefix.is_empty() { "PresentDefined" } else { "ConditionDefined" });
            if prefix.is_empty() {
                filter = self.controlled(r, "PresentPlayer", filter)?;
            }
            let group = match about {
                Some(d) => {
                    // Forge does not look at the zone then
                    r.get(names[2]);
                    let targets = !prefix.is_empty() && r.get("ValidTgts").is_some();
                    Group::Where(Box::new(Group::Defined(self.defined_with(d, targets)?)), filter)
                }
                None => {
                    let zones = r.get(names[2]).map_or(Ok(vec![Zone::Battlefield]), zones)?;
                    if let [zone] = zones[..] {
                        let value = Amount::Count(Box::new(Count::Cards(zone, filter)));
                        out.push(Condition { value, cmp, to });
                        return self.more_conditions(r, prefix, names, out);
                    }
                    Group::Cards(zones, filter)
                }
            };
            out.push(Condition { value: Amount::Count(Box::new(Count::Of(group, Measure::Count))), cmp, to });
        }
        self.more_conditions(r, prefix, names, out)
    }

    /// Whether a condition is about spells and not about their cards. Java: `AbilityUtils.getDefinedObjects`
    /// finds both, and each of them looks at the filter in its own way.
    fn asks_spells(self, about: &str, filter: &str) -> bool {
        let copies = || {
            let mut svars = self.face.svars.iter();
            svars.any(|(_, s)| matches!(s, SVar::Ability(a) if a.params.contains("RememberCopies")))
        };
        let only_spells = ["IsTargeting ", "ManaSpent "].iter().any(|p| filter.contains(p));
        only_spells || about == "Remembered" && filter.starts_with("Spell") && copies()
    }

    /// Only those of the player that is named there, if one is.
    fn controlled(self, r: &Reader<'_>, key: &str, mut filter: Filter) -> Lowered<Filter> {
        let prop = match r.get(key) {
            None | Some("Any") => None,
            Some("You") => Some(self.whose("You")?),
            Some("Opponent") => Some(self.whose("Opponent")?),
            Some(who) => return Err(r.bad(key, who)),
        };
        for a in &mut filter.0 {
            a.props.extend(prop.clone().map(|p| (false, Prop::ControlledBy(p))));
        }
        Ok(filter)
    }

    fn more_conditions(
        self,
        r: &Reader<'_>,
        prefix: &str,
        names: [&str; 5],
        mut out: Vec<Condition>,
    ) -> Lowered<Vec<Condition>> {
        if r.flag(&format!("{prefix}FirstCombat"))? {
            let value = Amount::Count(Box::new(Count::Combats));
            out.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
        }
        if prefix.is_empty() {
            for name in [
                "Threshold",
                "Metalcraft",
                "Delirium",
                "Hellbent",
                "Revolt",
                "Monarch",
                "Blessing",
                "EnduringStory",
                "MaxSpeed",
            ] {
                if let Some(value) = r.get(name) {
                    // nobody at all, which is more than not you
                    let none = value.eq_ignore_ascii_case("None");
                    if none && name != "Revolt" {
                        return Err(r.bad(name, value));
                    }
                    let cmp = if value.eq_ignore_ascii_case("True") { Cmp::Ge } else { Cmp::Lt };
                    let what = if none { Some(Milestone::SomeRevolt) } else { milestone(name) };
                    out.extend(what.map(|m| Condition { cmp, ..reached(m) }));
                }
            }
            if let Some(phases) = r.get("ActivationPhases") {
                out.push(during(phases)?);
            }
            if let Some(name) = r.get("Activation") {
                out.push(self.named_condition(name)?);
            }
            if r.flag("ActivationAfterBlockers")? {
                let value = Amount::Count(Box::new(Count::Measured(Measured::BlocksDeclared)));
                out.push(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) });
            }
            if let Some(text) = r.get("IsPresent2") {
                let (cmp, to) = self.compare(r.get("PresentCompare2").unwrap_or("GE1"))?;
                let from = zone(r.get("PresentZone2").unwrap_or("Battlefield"))?;
                let filter = self.controlled(r, "PresentPlayer2", self.filter(text)?)?;
                out.push(Condition { value: Amount::Count(Box::new(Count::Cards(from, filter))), cmp, to });
            }
            // Java: `CardTraitBase.meetsCommonRequirements` and `Trigger.requirementsCheck`
            let conditions = [
                ("WerewolfTransformCondition", Count::SpellsLastTurn { by_one: false }, Cmp::Eq, 0),
                ("WerewolfUntransformCondition", Count::SpellsLastTurn { by_one: true }, Cmp::Ge, 2),
                ("APlayerHasMoreLifeThanEachOther", Count::Leaders { hand: false }, Cmp::Eq, 1),
                ("APlayerHasMostCardsInHand", Count::Leaders { hand: true }, Cmp::Eq, 1),
            ];
            for (name, count, cmp, n) in conditions {
                if r.get(name).is_some() {
                    out.push(Condition { value: Amount::Count(Box::new(count)), cmp, to: Amount::Fixed(n) });
                }
            }
            if let Some(value) = r.get("FatefulHour") {
                let cmp = if value.eq_ignore_ascii_case("True") { Cmp::Le } else { Cmp::Gt };
                let value = Amount::Count(Box::new(Count::Life(Defined::You)));
                out.push(Condition { value, cmp, to: Amount::Fixed(5) });
            }
            if let Some(who) = r.get("LifeTotal") {
                let who = match who {
                    "You" => Defined::You,
                    // with one opponent they are the same
                    "OpponentSmallest" | "OpponentGreatest" => Defined::Opponents,
                    _ => return Err(r.bad("LifeTotal", who)),
                };
                let (cmp, to) = self.compare(r.get("LifeAmount").unwrap_or("GE1"))?;
                out.push(Condition { value: Amount::Count(Box::new(Count::Life(who))), cmp, to });
            }
            if let Some(who) = r.get("CheckDefinedPlayer") {
                let (cmp, to) = self.compare(r.get("DefinedPlayerCompare").unwrap_or("GE1"))?;
                let (who, anyone) = match who.split_once('.') {
                    Some((who, like)) if who.starts_with("Triggered") => (who, self.filter(&format!("Player.{like}"))?),
                    _ => (who, Filter(vec![alternative(Base::Player)])),
                };
                let value = Count::Matching(self.defined(who)?, anyone);
                out.push(Condition { value: Amount::Count(Box::new(value)), cmp, to });
            }
        } else {
            // without `ConditionPresent$` Forge does not look at it
            r.get("ConditionDefined");
            if let Some(phases) = r.get("ConditionPhases") {
                out.push(during(phases)?);
            }
            out.extend(r.get("ConditionPlayerTurn").map(|v| your_turn(v != "False")));
            if let Some(text) = r.get("ConditionActivationLimit") {
                let (cmp, to) = self.compare(text)?;
                let value = Amount::Count(Box::new(Count::Measured(Measured::ActivationsOfThis)));
                out.push(Condition { value, cmp, to });
            }
            if let Some(them) = r.get("ConditionPlayerContains") {
                let targets = r.get("ValidTgts").is_some();
                let list = self.defined_with(r.need("ConditionPlayerDefined")?, targets)?;
                let players = |d| Amount::Count(Box::new(Count::Players(d)));
                let them = self.defined_with(them, targets)?;
                // all of them, and there is one
                let none = Amount::Fixed(0);
                let missing = Defined::Except(Box::new(them.clone()), Box::new(list));
                out.push(Condition { value: players(missing), cmp: Cmp::Eq, to: none.clone() });
                out.push(Condition { value: players(them), cmp: Cmp::Gt, to: none });
            }
            // with two players, whose turn it is if it is not yours
            out.extend(r.get("ConditionOpponentTurn").map(|_| your_turn(false)));
            self.seldom_conditions(r, &mut out)?;
        }
        if let Some(value) = r.get(names[3]) {
            let (cmp, to) = self.compare(r.get(names[4]).unwrap_or("GE1"))?;
            let first = Condition { value: self.amount(value)?, cmp, to };
            let other = if prefix.is_empty() { None } else { r.get("OrOtherConditionSVarCompare") };
            out.push(match other {
                None => first,
                // another number for the same thing will do as well
                Some(other) => {
                    let (cmp, to) = self.compare(other)?;
                    let value = self.amount(r.get("OrConditionCheckSVar").unwrap_or(value))?;
                    let either = Count::AnyHolds(vec![first, Condition { value, cmp, to }]);
                    Condition { value: Amount::Count(Box::new(either)), cmp: Cmp::Eq, to: Amount::Fixed(1) }
                }
            });
        }
        for (name, cmp) in [("ManaSpent", Cmp::Eq), ("ManaNotSpent", Cmp::Lt)] {
            if let Some(colors) = r.get(&format!("{prefix}{name}")) {
                let set = mana_kinds(colors).ok_or_else(|| r.bad(name, colors))?;
                let value = Amount::Count(Box::new(Count::SpentToCast(Spent::Among(set))));
                out.push(Condition { value, cmp, to: Amount::Fixed(set.count_ones() as i32) });
            }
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
            if r.flag("FatefulHour")? {
                out.push(self.named_condition("FatefulHour")?);
            }
        }
        if prefix.is_empty()
            && let Some(value) = r.get("CheckSecondSVar")
        {
            let (cmp, to) = self.compare(r.get("SecondSVarCompare").unwrap_or("GE1"))?;
            out.push(Condition { value: self.amount(value)?, cmp, to });
            if let Some(value) = r.get("CheckThirdSVar") {
                let (cmp, to) = self.compare(r.get("ThirdSVarCompare").unwrap_or("GE1"))?;
                out.push(Condition { value: self.amount(value)?, cmp, to });
            }
        }
        Ok(out)
    }

    /// What few cards ask before an effect. Java: `SpellAbilityCondition`.
    fn seldom_conditions(self, r: &Reader<'_>, out: &mut Vec<Condition>) -> Lowered<()> {
        let targets = r.get("ValidTgts").is_some();
        let holds =
            |m| Condition { value: Amount::Count(Box::new(Count::Measured(m))), cmp: Cmp::Ge, to: Amount::Fixed(1) };
        if let Some(f) = r.get("ConditionTargetValidTargeting") {
            let such = crate::watched::SpellFilter::aimed_at(self.filter(f)?);
            out.push(holds(Measured::Spells(Defined::Targets, Box::new(such))));
        }
        if r.get("ConditionTargetsSingleTarget").is_some() {
            let one = crate::watched::SpellFilter::with_one_target();
            out.push(holds(Measured::Spells(Defined::Targets, Box::new(one))));
        }
        // Java only looks for a second kind of card if there is a first
        if let (Some(_), Some(second)) = (r.get("ConditionPresent"), r.get("ConditionPresent2")) {
            let filter = self.filter(second)?;
            let (cmp, to) = self.compare(r.get("ConditionCompare2").unwrap_or("GE1"))?;
            let group = match r.get("ConditionDefined2") {
                Some(d) => Group::Where(Box::new(Group::Defined(self.defined_with(d, targets)?)), filter),
                None => Group::Cards(r.get("ConditionZone").map_or(Ok(vec![Zone::Battlefield]), zones)?, filter),
            };
            out.push(Condition { value: Amount::Count(Box::new(Count::Of(group, Measure::Count))), cmp, to });
        }
        if let Some(some) = r.get("ConditionPlayerContains") {
            let all = self.defined_with(r.need("ConditionPlayerDefined")?, targets)?;
            out.push(holds(Measured::Includes(all, self.defined_with(some, targets)?)));
        }
        if let Some(who) = r.get("ConditionLifeTotal") {
            let (cmp, to) = self.compare(r.get("ConditionLifeAmount").unwrap_or("GE1"))?;
            let value = Amount::Count(Box::new(Count::Life(self.defined_with(who, targets)?)));
            out.push(Condition { value, cmp, to });
        }
        if let Some(cards) = r.get("ConditionNoDifferentColors") {
            out.push(holds(Measured::SameColors(self.defined_with(cards, targets)?)));
        }
        if let Some(name) = r.get("ConditionChosenColor") {
            let color = Colors::from_name(name).ok_or_else(|| r.bad("ConditionChosenColor", name))?;
            out.push(holds(Measured::Chose(color)));
        }
        Ok(())
    }

    /// What an ability word stands for.
    pub(crate) fn plain_condition(self, name: &str) -> Lowered<Condition> {
        let cards = |zone, filter: &str| -> Lowered<Count> { Ok(Count::Cards(zone, self.filter(filter)?)) };
        if let Some(m) = milestone(name) {
            return Ok(reached(m));
        }
        if let Some(what) = name.strip_prefix("Presence_") {
            let there = amounts::Group::PresentWhenCast(self.filter(what)?);
            let value = Amount::Count(Box::new(Count::Measured(Measured::Cards(there, amounts::Measure::Amount))));
            return Ok(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) });
        }
        let (value, cmp, to) = match name {
            "CommittedCrimeThisTurn" => (Count::Crimes, Cmp::Ge, 1),
            "StartingPlayer" => (Count::Measured(Measured::First), Cmp::Ge, 1),
            "Void" => {
                // Java: `Game.isVoid`. Something that is no land left, or a spell was cast for its warp cost
                let any =
                    |group| Amount::Count(Box::new(Count::Measured(Measured::Cards(group, amounts::Measure::Amount))));
                let left = any(amounts::Group::Left(Zone::Battlefield, self.filter("Card.nonLand")?));
                let warped = any(amounts::Group::Cast(self.filter("Card.CastSa Spell.Warp")?));
                let one = Amount::Fixed(1);
                (Count::Compare { a: left, cmp: Cmp::Ge, b: one.clone(), yes: one, no: warped }, Cmp::Ge, 1)
            }
            "ExtraTurn" => (Count::Measured(Measured::Past(crate::annals::Past::ExtraTurn)), Cmp::Ge, 1),
            "PlayerTurn" => (Count::YourTurn, Cmp::Eq, 1),
            "NotPlayerTurn" => (Count::YourTurn, Cmp::Eq, 0),
            "Ferocious" => (cards(Zone::Battlefield, "Creature.YouCtrl+powerGE4")?, Cmp::Ge, 1),
            "FatefulHour" => (Count::Life(Defined::You), Cmp::Le, 5),
            "Solved" => {
                (Count::SourceIs(self.filter("Card.IsSolved")?, Amount::Fixed(1), Amount::Fixed(0)), Cmp::Ge, 1)
            }
            "Kicked" => {
                return Ok(Condition {
                    value: Amount::Count(Box::new(Count::TimesKicked)),
                    cmp: Cmp::Ge,
                    to: Amount::Fixed(1),
                });
            }
            _ => return Err(format!("condition {name}")),
        };
        Ok(Condition { value: Amount::Count(Box::new(value)), cmp, to: Amount::Fixed(to) })
    }

    // --- abilities ---

    pub(crate) fn ability(self, a: &Ability, rules: &mut CardRules) -> Lowered<()> {
        // the number that the player names as it is activated, under the name that the script has for it
        let number = |n: &&str| match self.face.svars.get(n) {
            Some(SVar::Number(_)) => true,
            Some(SVar::Expr(e)) => e.source == "Number",
            _ => false,
        };
        let named = a.params.get("Announce").filter(|n| *n != "X" && self.x_names.is_empty()).filter(number);
        // that of a spell is something that is said as it is cast
        let named = named.filter(|_| a.kind != AbilityKind::Spell);
        if let Some(name) = named {
            return Lower { x_names: &[name], ..self }.ability(a, rules);
        }
        // it costs showing a card that was noted in a draft, and here nobody has noted any
        if a.params.get("Cost").is_some_and(|c| c.contains("RevealFromExile<") && c.contains("NotedFor")) {
            return Ok(());
        }
        let r = Reader::new(a.api.name(), &a.params);
        r.get("Cost");
        if matches!(a.api, ApiType::PermanentCreature | ApiType::PermanentNoncreature) {
            // only there to say what has to be paid in addition
            r.get("SP");
            r.get("AdditionalDesc");
            self.spell_cost(a, &r, rules)?;
            return r.finish();
        }
        let effect = self.effect_from(a, &r)?;
        match a.kind {
            AbilityKind::Spell => {
                if r.flag("NonBasicSpell")? {
                    let cost = self.cost(a.cost.as_ref().ok_or("ability second spell")?)?;
                    r.finish()?;
                    rules.ways.push(Arc::new(crate::ways::cleave(cost, effect)));
                    return Ok(());
                }
                if rules.spell.is_some() {
                    return Err("ability second spell".to_owned());
                }
                self.spell_cost(a, &r, rules)?;
                let mut only = self.conditions(&r, "")?;
                for (key, yes) in [("PlayerTurn", true), ("OpponentTurn", false)] {
                    if r.flag(key)? {
                        only.push(your_turn(yes));
                    }
                }
                if r.flag("ActivationFirstCombat")? {
                    let value = Amount::Count(Box::new(Count::CombatsOver));
                    only.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(0) });
                }
                rules.cast_only = only;
                r.finish()?;
                rules.spell = Some(effect);
            }
            AbilityKind::Activated | AbilityKind::Static => {
                let ability = self.activated_ability(a, &r, effect)?;
                // Java: `MagicStack.add` resolves an `AbilityStatic` at once
                let immediate = a.kind == AbilityKind::Static;
                let ability = Activated { immediate, chooses: self.chosen_first(&r)?, ..ability };
                // Forge offers it once for each cost
                if let Some(text) = r.get("AlternateCost") {
                    let cost = self.cost(&ScriptCost::parse(text).map_err(|e| format!("cost {e}"))?)?;
                    let other = Activated { cost, cost_text: text.to_owned(), ..ability.clone() };
                    rules.activated.push(Arc::new(other));
                }
                r.finish()?;
                rules.activated.push(Arc::new(ability));
            }
            AbilityKind::Sub => return Err("ability kind".to_owned()),
        }
        Ok(())
    }

    /// `AnnounceType$`: what its player chooses before the targets. Java: `PlaySpellAbility.announceType`.
    fn chosen_first(self, r: &Reader<'_>) -> Lowered<Option<Arc<Effect>>> {
        let (api, params) = match r.get("AnnounceType") {
            None => return Ok(None),
            Some("CreatureType") => (ApiType::ChooseType, "Defined$ You | Type$ Creature".to_owned()),
            Some("ChooseNumber") => {
                let (min, max) = (r.need("Min")?, r.need("Max")?);
                (ApiType::ChooseNumber, format!("Defined$ You | Min$ {min} | Max$ {max}"))
            }
            Some("Opponent") => (ApiType::ChoosePlayer, "Defined$ You | Choices$ Opponent".to_owned()),
            Some(other) => return Err(r.bad("AnnounceType", other)),
        };
        self.scripted_effect(api, &params).map(Some)
    }

    /// What an `SP$` line says about the cost of its spell.
    fn spell_cost(self, a: &Ability, r: &Reader<'_>, rules: &mut CardRules) -> Lowered<()> {
        rules.chooses = self.chosen_first(r)?;
        if !self.announced().is_empty() {
            let title = r.get("AnnounceTitle");
            rules.announced_words = self.announced().iter().map(|name| self.how_many(name, title)).collect();
            let most = r.get("AnnounceMax").map(|n| self.amount(n)).transpose()?;
            rules.announced = vec![most; self.announced().len()];
        }
        let Some(c) = &a.cost else { return self.own_changes(r, &mut rules.extra_cost) };
        let mut cost = self.cost(c)?;
        self.own_changes(r, &mut cost)?;
        // the script repeats the mana cost
        if c.mana.is_some() && c.mana != self.face.mana_cost {
            rules.cast_for.clone_from(&c.mana);
        }
        cost.mana = Default::default();
        cost.x = cost.x.or_else(|| rules.extra_cost.x.take());
        cost.more.append(&mut rules.extra_cost.more);
        rules.extra_cost = cost;
        Ok(())
    }

    pub(crate) fn trigger(self, t: &rf_cards::ability::Trigger) -> Lowered<Trigger> {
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
        let shield = |start| Ok(Amount::Count(Box::new(Count::Shield(start))));
        match self.face.svars.get(text) {
            // what an effect stores for a permanent is not used up, it stores another number the next time
            Some(_) if self.is_named_by_effect(text) && !self.in_effect => self.amount(text),
            // another effect stores how much it is before this one begins
            Some(_) if self.is_named_by_effect(text) => shield(self.amount(text)?),
            Some(SVar::Number(n)) if text.parse::<i32>().is_err() => shield(Amount::Fixed(*n)),
            // Java: `ReplaceDamageEffect` takes away from what an SVar with `Number$` says
            Some(SVar::Expr(e)) if e.source == "Number" && e.operators.is_empty() && e.body.parse::<i32>().is_ok() => {
                shield(Amount::Fixed(e.body.parse().unwrap_or_default()))
            }
            Some(SVar::Expr(e)) => self.expr(e),
            _ => self.amount(text),
        }
    }

    /// For what the trigger of a `DelayedTrigger` effect does.
    pub(crate) fn recalling(self) -> Self {
        Self { recalls: true, ..self }
    }

    /// What triggers in an extra turn, and what that does.
    pub(crate) fn turn_trigger(self, trigger: &str, effect: &str) -> Lowered<Trigger> {
        let Some(SVar::Trigger(t)) = self.face.svars.get(trigger) else { return Err(format!("trigger {trigger}")) };
        let mut params = t.params.clone();
        params.set("Execute", effect);
        let r = Reader::new(t.mode.name(), &params);
        // it is gone after that turn anyway
        r.get("ThisTurn");
        let trigger = self.trigger_from(t.mode, &r)?;
        r.finish()?;
        Ok(Trigger { zones: None, ..trigger })
    }

    /// The trigger in a `DelayedTrigger` effect.
    pub(crate) fn delayed_trigger(self, r: &Reader<'_>) -> Lowered<Trigger> {
        let mode = r.need("Mode")?;
        let mode = TriggerType::from_script(mode).ok_or_else(|| format!("trigger {mode}"))?;
        Self { spawner: self.trigger, ..self.recalling() }.trigger_from(mode, r)
    }

    fn trigger_from(self, mode: TriggerType, r: &Reader<'_>) -> Lowered<Trigger> {
        use TriggerType as T;
        let cx = Self { trigger: Some(mode), reflexive: false, ..self };
        r.get("Mode");
        let filter = |key: &str| r.get(key).map(|f| cx.filter(f)).transpose();
        let need = |key: &str| cx.filter(r.need(key)?);
        let mut tests = cx.more_tests(mode, r)?;
        let event = match mode {
            T::Always => Event::State,
            T::ChangesZoneAll => {
                tests.extend(cx.watched(mode, r)?.unwrap_or_default());
                Event::Moves { from: zones_of(r, "Origin")?, to: zones_of(r, "Destination")? }
            }
            T::ChangesZone => {
                let (from, to) = (zones_of(r, "Origin")?, zones_of(r, "Destination")?);
                let from = but_not(from, zones_of(r, "ExcludedOrigins")?);
                let to = but_not(to, zones_of(r, "ExcludedDestinations")?);
                // Java looks for `ValidCard` only, so a script with another word for it means any card
                let card = match r.get("ValidCards") {
                    Some(_) => cx.filter("Card")?,
                    None => need("ValidCard")?,
                };
                match r.get("Fizzle") {
                    None => {}
                    Some("True") => tests.push(crate::watched::Test::Flag(crate::watched::Flag::Fizzled, true)),
                    Some(_) => tests.push(crate::watched::Test::Flag(crate::watched::Flag::Resolved, true)),
                }
                Event::ZoneChange { from, to, card }
            }
            T::Exiled => {
                let to = Some(vec![Zone::Exile]);
                if let Some(f) = r.get("WhileKeyword") {
                    tests.push(crate::watched::Test::WhilePaying(cx.spell_filter(f)?));
                }
                Event::ZoneChange { from: zones_of(r, "Origin")?, to, card: need("ValidCard")? }
            }
            T::Attacks => {
                if r.get("Alone").is_some_and(|a| a != "True") {
                    return Err("value Attacks Alone$ False".to_owned());
                }
                Event::Attacks { card: need("ValidCard")?, alone: r.flag("Alone")? }
            }
            T::Blocks => Event::Blocks {
                card: cx.filter(r.get("ValidCard").unwrap_or("Card"))?,
                attacker: filter("ValidBlocked")?,
            },
            T::AttackerBlocked => Event::Blocked { card: cx.filter(r.get("ValidCard").unwrap_or("Card"))? },
            T::Phase => Event::Phase {
                // Java looks at the untap step for this once the upkeep has begun but is not counted yet:
                // `PhaseHandler.isFirstUpkeep`. An additional upkeep has no such step before it
                phases: phases(if r.get("FirstUpkeep").is_some() || r.peek("FirstUpkeepThisGame").is_some() {
                    "Untap"
                } else {
                    r.need("Phase")?
                })?,
                player: cx.filter(r.get("ValidPlayer").unwrap_or("Player"))?,
                second_main: match r.get("PhaseCount") {
                    None => false,
                    Some("2") => true,
                    Some(n) => return Err(r.bad("PhaseCount", n)),
                },
                first_ever: {
                    // the same looking at the untap step as for `FirstUpkeep`, which the phase would say otherwise
                    if r.peek("FirstUpkeepThisGame").is_some() && r.peek("Phase").is_some() {
                        return Err("param Phase with FirstUpkeepThisGame".to_owned());
                    }
                    r.get("FirstUpkeepThisGame").is_some()
                },
            },
            T::SpellCast => Event::SpellCast { card: filter("ValidCard")?, player: filter("ValidActivatingPlayer")? },
            T::DamageDone => Event::Damage {
                source: filter("ValidSource")?,
                target: filter("ValidTarget")?,
                combat: r.get("CombatDamage").map(|v| v.eq_ignore_ascii_case("True")),
            },
            T::LifeGained => Event::LifeGained { player: filter("ValidPlayer")? },
            T::Drawn => Event::Drawn {
                card: filter("ValidCard")?,
                player: filter("ValidPlayer")?,
                number: match r.get("Number") {
                    None => None,
                    Some(n) => Some(n.parse().map_err(|_| r.bad("Number", n))?),
                },
                first: r.get("FirstCardInDrawStep").map(|v| v == "True"),
                reveals: r.get("ForReveal").is_some(),
            },
            T::Sacrificed => {
                // Java does not look at these
                r.get("Origin");
                r.get("Destination");
                Event::Sacrificed { card: filter("ValidCard")?, player: filter("ValidPlayer")? }
            }
            T::BecomeMonarch => {
                Event::Did { deed: Deed::BecomeMonarch, player: filter("ValidPlayer")?, card: None, first: false }
            }
            T::ClassLevelGained => Event::Did {
                deed: Deed::GainLevel(r.need("ClassLevel")?.parse().map_err(|_| r.bad("ClassLevel", ""))?),
                player: None,
                card: filter("ValidCard")?,
                first: false,
            },
            T::LifeLostAll => {
                Event::Did { deed: Deed::LoseLife, player: filter("ValidPlayer")?, card: None, first: false }
            }
            T::RingTemptsYou => Event::Did {
                deed: Deed::Tempt,
                player: filter("ValidPlayer")?,
                card: filter("ValidCard")?,
                first: false,
            },
            T::Scry | T::Surveil | T::Shuffled | T::SeekAll | T::MilledAll | T::ConjureAll => {
                // nothing shuffles a library but effects
                r.get("ShuffleFromEffect");
                if r.flag("ShuffleBySelfControlled")? {
                    tests.push(crate::watched::Test::ByThatPlayer);
                }
                let deed = match mode {
                    T::Scry => Deed::Scry,
                    T::Surveil => Deed::Surveil,
                    T::Shuffled => Deed::Shuffle,
                    T::SeekAll => Deed::Seek,
                    T::ConjureAll => Deed::Conjure,
                    _ => Deed::MillAll,
                };
                Event::Did {
                    deed,
                    // Forge does not look at whose library it was
                    player: filter("ValidPlayer")?.filter(|_| deed != Deed::MillAll),
                    card: filter("ValidCard")?,
                    first: deed == Deed::Surveil && r.flag("FirstTime")?,
                }
            }
            T::Exploited => Event::Used { how: Use::Exploit, by: filter("ValidSource")?, card: filter("ValidCard")? },
            T::Enlisted => Event::Used { how: Use::Enlist, by: filter("ValidCard")?, card: filter("ValidEnlisted")? },
            T::Crewed | T::Saddled | T::Stationed => Event::Used {
                how: match mode {
                    T::Crewed => Use::Crew,
                    T::Saddled => Use::Saddle,
                    _ => Use::Station,
                },
                by: filter("ValidCrew")?,
                card: filter("ValidCard")?,
            },
            T::BecomesCrewed => Event::Ridden(Box::new(Ridden {
                saddled: false,
                card: filter("ValidCard")?,
                by: filter("ValidCrew")?,
                first: r.get("FirstTimeCrewed").is_some(),
                number: r.get("ValidCrewAmount").map(|n| cx.amount(n)).transpose()?,
            })),
            T::BecomesSaddled => Event::Ridden(Box::new(Ridden {
                saddled: true,
                card: filter("ValidSaddled")?,
                by: None,
                first: r.get("FirstTimeSaddled").is_some(),
                number: None,
            })),
            T::CaseSolved => Event::Solved { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            T::DayTimeChanges => Event::Did { deed: Deed::ChangeTime, player: None, card: None, first: false },
            T::Explores => Event::Explored { explorer: filter("ValidCard")?, found: filter("ValidExplored")? },
            T::Taps => {
                if let Some(attacks) = r.get("Attacker") {
                    let attacks = attacks.eq_ignore_ascii_case("True");
                    tests.push(crate::watched::Test::Flag(crate::watched::Flag::Attacks, attacks));
                }
                Event::Tapped { card: filter("ValidCard")?.unwrap_or_else(Filter::any_card) }
            }
            T::Mutates => Event::Mutated { card: need("ValidCard")? },
            T::ManaExpend => {
                let n = r.need("Amount")?;
                let amount = n.parse().map_err(|_| r.bad("Amount", n))?;
                Event::Expended { player: filter("Player")?, amount }
            }
            T::Exerted => Event::Exerted { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            T::ManaAdded => Event::ManaAdded {
                card: filter("ValidSource")?,
                player: filter("Player")?,
                made: match r.get("Produced") {
                    None => Some(63),
                    Some("ChosenColor") => None,
                    Some(text) => Some(mana_kinds(text).ok_or_else(|| r.bad("Produced", text))?),
                },
                by_mana_ability: match r.get("ValidSA") {
                    None => None,
                    Some("SpellAbility.ManaAbility") => Some(true),
                    Some("SpellAbility.!ManaAbility") => Some(false),
                    Some(text) => return Err(r.bad("ValidSA", text)),
                },
            },
            T::TapsForMana => Event::TappedForMana {
                card: filter("ValidCard")?,
                player: filter("Activator")?,
                made: match r.get("Produced") {
                    None => Some(63),
                    Some("ChosenColor") => None,
                    Some(text) => Some(mana_kinds(text).ok_or_else(|| r.bad("Produced", text))?),
                },
            },
            T::Discarded => Event::Discarded {
                card: filter("ValidCard")?,
                player: filter("ValidPlayer")?,
                by: match r.get("ValidCause") {
                    None => None,
                    Some("SpellAbility.OppCtrl") => Some(cx.filter("Opponent")?),
                    Some("SpellAbility.YouCtrl") => Some(cx.filter("You")?),
                    Some(v) => return Err(r.bad("ValidCause", v)),
                },
            },
            T::ChangesController => {
                Event::ChangedSides { card: filter("ValidCard")?, from: filter("ValidOriginalController")? }
            }
            T::Transformed => Event::Transformed { card: need("ValidCard")? },
            T::BecomesPlotted => Event::Plotted { card: need("ValidCard")? },
            T::TurnFaceUp => Event::TurnedUp {
                card: need("ValidCard")?,
                by_you: match r.get("ValidCause") {
                    None => false,
                    Some("SpellAbility.YouCtrl") => true,
                    Some(v) => return Err(r.bad("ValidCause", v)),
                },
            },
            T::Attached => Event::Attached {
                what: filter("ValidSource")?,
                to: filter("ValidTarget")?,
                seen_from_it: filter("TargetRelativeToSource")?,
            },
            T::PhaseIn => Event::PhasedIn { card: filter("ValidCard")? },
            T::Unattached => Event::Unattached { what: filter("ValidAttachment")?, from: filter("ValidObject")? },
            T::FullyUnlock => Event::FullyUnlocked { card: filter("ValidCard")?, player: filter("ValidPlayer")? },
            T::UnlockDoor => Event::Unlocked {
                card: filter("ValidCard")?,
                player: filter("ValidPlayer")?,
                // which door this is comes from where the trigger is written
                door: r.flag("ThisDoor")?.then_some(crate::rules::Face::Original),
            },
            m => match cx.watched(m, r)? {
                Some(more) => {
                    tests.extend(more);
                    Event::Watched(m)
                }
                None => return Err(format!("trigger {m}")),
            },
        };
        // the turn cannot change before the ability resolves
        let turn = [("PlayerTurn", true), ("OpponentTurn", false)].into_iter();
        let turn: Vec<_> = turn.filter(|(key, _)| r.get(key).is_some()).map(|(_, yes)| your_turn(yes)).collect();
        // a phase is what the event of this one is about
        let during = if mode == T::Phase { None } else { r.get("Phase").map(phases).transpose()? };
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
        let mut conditions = cx.conditions(r, "")?;
        conditions.extend(turn);
        if let Some(color) = r.get("Adamant") {
            conditions.push(cx.adamant(color)?);
        }
        // only `Lower::scripted_keyword` writes that
        if r.flag("Increment")? {
            let value = Amount::Count(Box::new(Count::Outspent));
            conditions.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
        }
        match r.get("Condition") {
            None => {}
            Some("Evolve") => conditions.push(Condition {
                value: Amount::Count(Box::new(Count::Outgrown)),
                cmp: Cmp::Eq,
                to: Amount::Fixed(1),
            }),
            Some(c) => conditions.push(cx.named_condition(c)?),
        }
        let controller = r.get("TriggerController").map(|d| cx.defined(d)).transpose()?;
        // they are about who controls the source, also when the ability resolves: `Trigger.requirementsCheck`
        let decider = r.get("OptionalDecider").map(|d| cx.defined(d)).transpose()?;
        let (effect, cost) = cx.executed(r.need("Execute")?)?;
        let trigger = Trigger {
            name: r.need("Execute")?.to_owned(),
            event,
            effect,
            // who does not want to pay does not have to
            optional: decider.or_else(|| cost.as_ref().filter(|c| !c.mandatory).map(|_| Defined::You)),
            controller,
            cost,
            tests,
            chapter: None,
            tag: Tag::Plain,
            phases: during,
            recheck: r.get("NoResolvingCheck").is_none() && mode != T::Always,
            resolves_per_turn: match r.get("ResolvedLimit") {
                None => None,
                Some(n) => Some(n.parse().map_err(|_| r.bad("ResolvedLimit", n))?),
            },
            conditions,
            resolving: match r.get("ResolvingCheck") {
                None => Vec::new(),
                Some(key @ ("IsPresent" | "IsPresent2")) => {
                    let there = Count::Cards(Zone::Battlefield, cx.filter(r.need(key)?)?);
                    vec![Condition { value: Amount::Count(Box::new(there)), cmp: Cmp::Ge, to: Amount::Fixed(1) }]
                }
                Some(key) => return Err(r.bad("ResolvingCheck", key)),
            },
            lasts: match (r.get("BoonAmount"), cx.face.svars.get(r.need("Execute")?)) {
                (Some(n), _) => Some(n.parse().map_err(|_| r.bad("BoonAmount", n))?),
                // it only wants to know how often that was
                (None, Some(SVar::Ability(a))) if a.params.iter().any(|(_, v)| v == "Count$ActivatedThisGame") => {
                    Some(u32::MAX)
                }
                _ => None,
            },
            per_game: match r.get("GameActivationLimit") {
                None => None,
                Some(n) => Some(n.parse().map_err(|_| r.bad("GameActivationLimit", n))?),
            },
            per_turn: match r.get("ActivationLimit") {
                None => None,
                Some(n) => Some(n.parse().map_err(|_| r.bad("ActivationLimit", n))?),
            },
            text: self.trigger_text(r),
            zones,
            once: r.get("OneOff").is_some(),
            immediate,
            mixed_up: None,
            giver: None,
            java_fix: None,
            finds_aura: mode == T::ChangesZone
                && r.get("Origin") == Some("Battlefield")
                && r.get("ValidCard").is_some_and(|c| c.starts_with("Card.EnchantedBy")),
        };
        Ok(trigger)
    }

    /// Counters that a card of some type always enters with.
    pub(crate) fn enters_with_own(self, kind: CounterKind, n: Amount) -> Lowered<Replacement> {
        let text = format!("CARDNAME enters with {} counters.", kind.name());
        let put = simple(Op::Act(crate::effects::enters_with(vec![kind], n)));
        Ok(Replacement::entering(self.filter("Card.Self")?, put, Vec::new(), text))
    }

    /// Replacement effects that only say something simple about the card itself. False if it is
    /// another one.
    fn special_replacement(self, rep: &rf_cards::ability::Replacement, rules: &mut CardRules) -> bool {
        let has = |key: &str, value: &str| rep.params.get(key) == Some(value);
        if rep.event != ReplacementType::Moved || !has("ValidCard", "Card.Self") {
            return false;
        }
        let Some(SVar::Ability(a)) = rep.params.get("ReplaceWith").and_then(|name| self.face.svars.get(name)) else {
            return false;
        };
        let known = |keys: &[&str]| rep.params.iter().all(|(k, _)| is_cosmetic(k) || keys.contains(&k));
        let usual = ["Event", "ValidCard", "Destination", "ReplaceWith"];
        let only = [&usual[..], &["ReplacementResult"]].concat();
        if has("Destination", "Battlefield") && known(&only) && crate::effects::attributes::is_enters_prepared(a) {
            rules.enters.push(Enters::Prepared);
            return true;
        }
        let day = has("Destination", "Battlefield") && has("DayTime", "Neither") && a.api == ApiType::DayTime;
        let rest = rep.params.get("ReplacementResult").is_none_or(|v| v == "Updated");
        let only = [&usual[..], &["DayTime", "ReplacementResult"]].concat();
        if day && rest && known(&only) && a.params.get("Value") == Some("Day") && !a.params.contains("SubAbility") {
            rules.enters.push(Enters::Day);
            return true;
        }
        false
    }

    pub(crate) fn static_conditions(self, r: &Reader<'_>) -> Lowered<Vec<Condition>> {
        let mut conditions = self.conditions(r, "")?;
        match r.get("Condition") {
            None => {}
            Some(c) => conditions.push(self.named_condition(c)?),
        }
        if let Some(names) = r.get("Phases") {
            let value = Amount::Count(Box::new(Count::During(phases(names)?)));
            conditions.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
        }
        match r.get("PlayerTurn") {
            None => {}
            Some("You") => conditions.push(self.named_condition("PlayerTurn")?),
            Some("Opponent") => conditions.push(self.named_condition("NotPlayerTurn")?),
            Some(who) => return Err(r.bad("PlayerTurn", who)),
        }
        if let Some(n) = r.get("Station") {
            let to = Amount::Fixed(n.parse().map_err(|_| r.bad("Station", n))?);
            let value = Amount::Count(Box::new(Count::SourceCounters(counter_kind("CHARGE")?)));
            conditions.push(Condition { value, cmp: Cmp::Ge, to });
        }
        if let Some(text) = r.get("TopCardOfLibraryIs") {
            let mut filter = self.filter(text)?;
            for a in &mut filter.0 {
                a.props.extend([(false, Prop::TopLibrary), (false, Prop::YouOwn)]);
            }
            let value = Amount::Count(Box::new(Count::Cards(Zone::Library, filter)));
            conditions.push(Condition { value, cmp: Cmp::Ge, to: Amount::Fixed(1) });
        }
        Ok(conditions)
    }

    /// One for each of its modes.
    pub(crate) fn static_ability(self, s: &StaticAbility) -> Lowered<Vec<Static>> {
        let names: Vec<_> = s.modes.iter().map(|m| m.name()).collect();
        let r = Reader::new(names.join(","), &s.params);
        r.get("Mode");
        let mut conditions = self.static_conditions(&r)?;
        let ignore = |laws: &mut [Static]| {
            let Some(text) = r.get("IgnoreEffectCost") else { return Ok::<_, String>(()) };
            let who = match r.peek("AffectedDefined") {
                None => Some(self.filter(r.need("Affected")?)?),
                Some("Enchanted") => None,
                Some(_) => return Err("param Continuous IgnoreEffectCost for anybody else".to_owned()),
            };
            let cost = self.cost(&ScriptCost::parse(text).map_err(|e| format!("cost {e}"))?)?;
            for s in laws {
                if let Static::Law(law) = s {
                    law.ignore = Some(Box::new((cost.clone(), who.clone())));
                }
            }
            Ok(())
        };
        if let Some(mut laws) = self.laws(&s.modes, &r, &conditions)? {
            ignore(&mut laws)?;
            r.finish()?;
            return Ok(laws);
        }
        if s.modes.len() > 1 && s.modes.contains(&StaticMode::Continuous) {
            let others: Vec<_> = s.modes.iter().copied().filter(|m| *m != StaticMode::Continuous).collect();
            if let Some(mut out) = self.laws(&others, &r, &conditions)? {
                ignore(&mut out)?;
                out.push(self.continuous(&r, conditions)?);
                r.finish()?;
                return Ok(out);
            }
        }
        let [mode] = s.modes[..] else { return Err("static with several modes".to_owned()) };
        let out = match mode {
            // Java only asks whether `MayPlay$` is there, whatever it says (Windriddle Palaces has `MayPlay$ You`)
            StaticMode::Continuous if r.get("MayPlay").is_some() => {
                // it can also give the card something
                if r.peek("AddKeyword").is_some() {
                    let mut params = s.params.clone();
                    params.remove("MayPlay");
                    let rest = StaticAbility { params, ..s.clone() };
                    r.get("AddKeyword");
                    let mut both = self.static_ability(&rest)?;
                    both.push(crate::ways::may_play(self, &r, conditions)?);
                    r.finish()?;
                    return Ok(both);
                }
                crate::ways::may_play(self, &r, conditions)?
            }
            StaticMode::Continuous if r.get("MayLookAt").is_some() => crate::ways::may_look(self, &r, conditions)?,
            StaticMode::Continuous => {
                // Java: `StaticAbilityContinuous` only looks at this together with `MayPlay$`
                r.get("MayPlayWithoutManaCost");
                self.continuous(&r, conditions)?
            }
            StaticMode::AlternativeCost => crate::ways::cost_for_others(self, &r, conditions)?,
            StaticMode::CantAttackUnless => {
                r.get("Trigger");
                Static::AttackCost {
                    attacker: self.filter(r.need("ValidCard")?)?,
                    defender: r.get("Target").map(|t| self.filter(t)).transpose()?,
                    cost: self.price(r.need("Cost")?, r.flag("RememberingAttacker")?)?,
                    conditions,
                }
            }
            StaticMode::CantBlockUnless => Static::BlockCost {
                blocker: r.get("ValidCard").map_or_else(|| self.filter("Creature"), |f| self.filter(f))?,
                attacker: r.get("Attacker").map(|f| self.filter(f)).transpose()?,
                cost: self.price(r.need("Cost")?, r.flag("RememberingAttacker")?)?,
                conditions,
            },
            StaticMode::ReduceCost | StaticMode::RaiseCost | StaticMode::SetCost => {
                Static::Price(Box::new(self.price_change(mode, &r, std::mem::take(&mut conditions))?))
            }
            StaticMode::ActivateAbilityAsIfHaste => {
                Static::ActivateAsIfHaste(self.filter(r.need("ValidCard")?)?, std::mem::take(&mut conditions))
            }
            StaticMode::UnspentMana => Static::KeepMana {
                player: r.get("ValidPlayer").map(|f| self.filter(f)).transpose()?,
                kinds: match r.get("ManaType") {
                    None => 63,
                    Some(color) => Colors::from_name(color).ok_or_else(|| r.bad("ManaType", color))?.0,
                },
                conditions: std::mem::take(&mut conditions),
            },
            StaticMode::OptionalAttackCost => {
                let cost = r.need("Cost")?;
                if r.get("ValidCard") != Some("Card.Self") || !cost.starts_with("Exert<1/CARDNAME") {
                    return Err(format!("static {mode} {cost}"));
                }
                let then = r.get("Trigger").map(|name| {
                    let text = match self.face.svars.get(name) {
                        Some(SVar::Ability(a)) => a.params.get("SpellDescription").unwrap_or_default(),
                        _ => "",
                    };
                    let event = Event::Exerted { card: None, player: None };
                    Ok::<_, Missing>(Arc::new(Trigger::new(event, self.sub(name)?, text.to_owned())))
                });
                Static::ExertToAttack { then: then.transpose()?, conditions: std::mem::take(&mut conditions) }
            }
            m => return Err(format!("static {m}")),
        };
        r.finish()?;
        Ok(vec![out])
    }

    /// A cost to attack or block. Java: `StaticAbilityCantAttackBlock.getAttackCost`.
    fn price(self, text: &str, remembers: bool) -> Lowered<Price> {
        match self.face.svars.get(text) {
            // what the attacker has, which Java remembers while it looks
            Some(SVar::Expr(e)) if e.source == "Remembered" && remembers => {
                let own = Expr { source: "Count".to_owned(), ..e.clone() };
                return Ok(Price::OfAttacker(self.expr(&own)?));
            }
            Some(_) if !remembers => return Ok(Price::Mana(self.amount(text)?)),
            _ if remembers => return Err("param CantAttackUnless RememberingAttacker".to_owned()),
            _ => {}
        }
        let cost = self.cost(&ScriptCost::parse(text).map_err(|_| "cost to attack".to_owned())?)?;
        let simple = Cost { mana: cost.mana.clone(), parts: cost.parts.clone(), ..Cost::default() };
        // these are the parts that can be added up
        if cost != simple
            || cost
                .parts
                .iter()
                .any(|p| !matches!(p.pay, Pay::Sacrifice(_) | Pay::Return(_) | Pay::Life | Pay::TapOthers { .. }))
            || cost.mana.symbols.contains(&ManaSymbol::X)
        {
            return Err("cost to attack".to_owned());
        }
        Ok(Price::Cost(Box::new(cost)))
    }

    pub(crate) fn keyword(self, k: &KeywordLine, rules: &mut CardRules) -> Lowered<()> {
        let Some(keyword) = k.keyword else { return self.special_keyword(&k.raw, rules) };
        if crate::ways::keyword(self, k, rules)? {
            return Ok(());
        }
        if k.details.is_empty()
            && let Some(flag) = evergreen(keyword.name())
        {
            rules.kws = rules.kws.with(flag);
            return Ok(());
        }
        if self.cost_keyword(keyword, k, rules)? {
            return Ok(());
        }
        match (keyword, &k.args) {
            (Keyword::Trample, _) if k.details == "Planeswalker" => {
                rules.kws = rules.kws.with(Kw::Trample).with(Kw::TramplesOver);
            }
            (Keyword::Enchant, _) => rules.set_enchant(self.filter(k.details.split(':').next().unwrap_or_default())?),
            (Keyword::Riot, KeywordArgs::None) => {
                let (itself, act) = (self.filter("Card.Self")?, simple(Op::Act(crate::effects::riot())));
                rules.replacements.push(Arc::new(Replacement::entering(itself, act, Vec::new(), "Riot".to_owned())));
            }
            // Java: CardFactoryUtil.addReplacementEffect
            (Keyword::Unleash, KeywordArgs::None) => {
                let put = simple(Op::Act(crate::effects::enters_with(vec![CounterKind::P1P1], Amount::Fixed(1))));
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement {
                    optional: Some(Defined::Players),
                    ..Replacement::entering(itself, put, Vec::new(), "Unleash".to_owned())
                }));
                let marked = Some(self.filter("Creature.Self+counters_GE1_P1P1")?);
                let law = Law { rule: Rule::CantBlock(marked), conditions: Vec::new(), zones: None, ignore: None };
                rules.statics.push(Arc::new(Static::Law(law)));
            }
            (Keyword::Bloodthirst, _) if k.details.parse::<i32>().is_ok() => {
                let n = Amount::Fixed(k.details.parse().map_err(|_| "keyword Bloodthirst")?);
                let damaged = Amount::Count(Box::new(Count::DamageTaken(Defined::Opponents)));
                let condition = Condition { value: damaged, cmp: Cmp::Ge, to: Amount::Fixed(1) };
                let put = simple(Op::Act(crate::effects::enters_with(vec![CounterKind::P1P1], n)));
                let (itself, text) = (self.filter("Card.Self")?, format!("Bloodthirst {}", k.details));
                rules.replacements.push(Arc::new(Replacement::entering(itself, put, vec![condition], text)));
            }
            (Keyword::Bloodthirst, _) if k.details == "X" => {
                let damaged = Amount::Count(Box::new(Count::DamageTaken(Defined::Opponents)));
                let put = simple(Op::Act(crate::effects::enters_with(vec![CounterKind::P1P1], damaged)));
                let (itself, text) = (self.filter("Card.Self")?, "Bloodthirst X".to_owned());
                rules.replacements.push(Arc::new(Replacement::entering(itself, put, Vec::new(), text)));
            }
            (Keyword::Dredge, _) => {
                let n = Amount::Fixed(k.details.parse().map_err(|_| "keyword Dredge")?);
                let mill = self.scripted_effect(ApiType::Mill, &format!("Defined$ You | NumCards$ {}", k.details))?;
                let back = "Origin$ Graveyard | Destination$ Hand | Defined$ Self";
                let back = self.scripted_effect(ApiType::ChangeZone, back)?;
                let library = Count::Cards(Zone::Library, self.filter("Card.YouOwn")?);
                let on = Occasion::Draws {
                    player: Some(self.filter("You")?),
                    not_first: false,
                    first_extra: false,
                    cause: None,
                };
                rules.replacements.push(Arc::new(Replacement {
                    optional: Some(Defined::Players),
                    zones: Some(vec![Zone::Graveyard]),
                    conditions: vec![Condition { value: Amount::Count(Box::new(library)), cmp: Cmp::Ge, to: n }],
                    effect: Some(Arc::new(Effect { next: Some(back), ..Effect::clone(&mill) })),
                    ..Replacement::new(on, format!("CARDNAME - Dredge {}", k.details))
                }));
            }
            (Keyword::Splice, _) => {
                let (onto, cost) = k.details.split_once(':').ok_or("keyword Splice")?;
                let cost = self.cost(&ScriptCost::parse(cost).map_err(|_| "keyword Splice cost".to_owned())?)?;
                rules.splice = Some((self.filter(onto)?, cost));
            }
            (Keyword::Toxic, _) => {
                // how much it is worth is read from its name
                k.details.parse::<i32>().map_err(|_| "keyword Toxic".to_owned())?;
            }
            // the two halves are put together where the card is
            (Keyword::Fuse, KeywordArgs::None) => {}
            (Keyword::Aftermath, KeywordArgs::None) => rules.aftermath = true,
            (Keyword::Cascade, KeywordArgs::None) => rules.cascade += 1,
            (Keyword::Rebound, KeywordArgs::None) => rules.rebound = true,
            (Keyword::Daybound, KeywordArgs::None) => rules.daybound = true,
            (Keyword::Nightbound, KeywordArgs::None) => rules.nightbound = true,
            (Keyword::Prowess, KeywordArgs::None) => {
                let one = Amount::Fixed(1);
                let event = Event::SpellCast {
                    card: Some(self.filter("Card.nonCreature")?),
                    player: Some(self.filter("You")?),
                };
                let effect = simple(Op::Pump {
                    what: Defined::Source,
                    power: one.clone(),
                    toughness: one,
                    kws: KwSet::EMPTY,
                    duration: Duration::EndOfTurn,
                });
                rules.triggers.push(Arc::new(Trigger::new(event, effect, "Prowess")));
            }
            _ if self.mechanic(k, rules)? => {}
            (Keyword::Ward, KeywordArgs::Cost(KeywordCost::Paid(c))) => {
                crate::ward::add(self.cost(c)?, format!("Ward {}", k.details), rules);
            }
            (Keyword::Ward, _) if k.details.contains(':') => {
                let costs = k.details.split(':').map(|text| {
                    let cost = ScriptCost::parse(text).map_err(|_| format!("keyword {}", k.raw))?;
                    Ok((self.cost(&cost)?, text.to_owned()))
                });
                crate::ward::add_either(costs.collect::<Lowered<_>>()?, format!("Ward {}", k.details), rules);
            }
            // only matters when a deck is put together
            (Keyword::Partner | Keyword::ChooseABackground | Keyword::DoctorsCompanion, _) => {}
            (Keyword::StartingIntensity, _) => {
                rules.intensity += k.details.parse::<i32>().map_err(|_| format!("keyword line {}", k.raw))?;
            }
            (Keyword::Protection, _) => self.protection(&k.raw, rules)?,
            (Keyword::Hexproof, _) => self.hexproof_from(&k.details, rules)?,
            (Keyword::Bandswith, _) => {
                let filter = self.filter(k.details.split(':').next().unwrap_or_default())?;
                rules.statics.push(Arc::new(Static::BandsWith(filter)));
            }
            (Keyword::Landwalk, _) => self.landwalk(&k.details, rules)?,
            (Keyword::Changeling | Keyword::Devoid, KeywordArgs::None) => {
                let mut types = TypeChange::new(self.types);
                types.every_creature = true;
                let changeling = keyword == Keyword::Changeling;
                let modifiers = Modifiers {
                    chosen_type: None,
                    chosen_name: false,
                    imprinted_types: false,
                    types: changeling.then(|| Arc::new(types)),
                    colors: (!changeling).then_some(ColorChange { colors: Colors::NONE, add: false, chosen: false }),
                    ..Modifiers::default()
                };
                rules.statics.push(Arc::new(Static::Continuous {
                    affected: Affected::Source(None),
                    modifiers: Box::new(modifiers),
                    conditions: Vec::new(),
                    zones: vec![Zone::Battlefield],
                    affected_zones: vec![Zone::Battlefield],
                    cda: true,
                }));
            }
            _ if self.scripted_keyword(k, rules)? => {}
            _ => return Err(format!("keyword {keyword}")),
        }
        Ok(())
    }

    /// `K:` lines that are not keyword abilities.
    pub(crate) fn special_keyword(self, raw: &str, rules: &mut CardRules) -> Lowered<()> {
        let mut fields = raw.split(':');
        match fields.next().unwrap_or_default() {
            what @ ("Visit" | "Prize") => {
                let trigger = self.attraction_trigger(what, fields.next().unwrap_or_default())?;
                rules.triggers.push(Arc::new(trigger));
            }
            "StickerSheet" => {
                rules.stickers = self.sticker_sheet(fields.next().unwrap_or_default())?;
            }
            "Dungeon" => self.rooms(raw.split_once(':').map_or("", |(_, rest)| rest), rules)?,
            // only the effect that says so finds it
            text if text.starts_with("You can't enter this dungeon unless") => {}
            "etbCounter" => {
                let kinds = fields.next().unwrap_or_default();
                let kinds = match kinds.strip_prefix("EACH ") {
                    Some(list) => list.split(',').map(counter_kind).collect::<Lowered<Vec<_>>>()?,
                    None => vec![counter_kind(kinds)?],
                };
                let amount = self.amount(fields.next().unwrap_or_default())?;
                let conditions = match fields.next() {
                    None => Vec::new(),
                    // Java reads it as parameters without a value, which nothing looks for
                    Some(text) if !text.contains('$') => Vec::new(),
                    Some(text) => {
                        let (params, _) = Params::parse(text);
                        let r = Reader::new("etbCounter", &params);
                        let mut conditions = self.conditions(&r, "")?;
                        if let Some(color) = r.get("Adamant") {
                            conditions.push(self.adamant(color)?);
                        }
                        if let Some(valid) = r.get("ValidCard") {
                            let (yes, no) = (Amount::Fixed(1), Amount::Fixed(0));
                            let value = Amount::Count(Box::new(Count::SourceIs(self.filter(valid)?, yes, no)));
                            conditions.push(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) });
                        }
                        r.finish()?;
                        conditions
                    }
                };
                let put = simple(Op::Act(crate::effects::enters_with(kinds, amount)));
                let text = format!("{} enters with counters.", self.face.name);
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement::entering(itself, put, conditions, text)));
            }
            "Chapter" => {
                let names: Vec<_> = fields.nth(1).unwrap_or_default().split(',').collect();
                // abilities in the order their first chapter comes, as Java has them
                for (i, name) in names.iter().enumerate() {
                    if names[..i].contains(name) {
                        continue;
                    }
                    // Java: `CardFactoryUtil.addTriggerAbility`, for which it is this kind of trigger
                    let (effect, cost) = Self { trigger: Some(TriggerType::CounterAdded), ..self }.executed(name)?;
                    let of = |n: &usize| names[*n] == *name;
                    let chapters: Vec<_> = (0..names.len()).filter(of).map(|n| n as i32 + 1).collect();
                    let roman = chapters.iter().map(|n| ROMAN[*n as usize - 1]).collect::<Vec<_>>().join(", ");
                    let Some(SVar::Ability(a)) = self.face.svars.get(name) else { continue };
                    let what = a.params.get("SpellDescription").unwrap_or_default();
                    let text = format!("{roman} — {}", what.replace("CARDNAME", &self.face.name).trim());
                    for n in chapters {
                        let event = Event::Watched(TriggerType::CounterAdded);
                        let itself = Test::Any { key: Key::Card, filter: self.filter("Card.Self")?, inverted: false };
                        let trigger = Trigger {
                            tests: vec![itself, Test::Counter(CounterKind::Lore), Test::Amount(Cmp::Eq, n)],
                            chapter: Some(n),
                            // as for any trigger with a cost
                            optional: cost.as_ref().filter(|c| !c.mandatory).map(|_| Defined::You),
                            cost: cost.clone(),
                            ..Trigger::new(event, Arc::clone(&effect), &text)
                        };
                        rules.triggers.push(Arc::new(trigger));
                    }
                }
                rules.chapters = i32::try_from(names.len()).unwrap_or(0);
            }
            "ETBReplacement" => {
                let (layer, name) = (fields.next().unwrap_or_default(), fields.next().unwrap_or_default());
                let (how, zone, valid) = (fields.next(), fields.next(), fields.next());
                if let (Some(SVar::Ability(a)), "Other", None) = (self.face.svars.get(name), layer, how)
                    && crate::effects::attributes::is_enters_prepared(a)
                {
                    rules.enters.push(Enters::Prepared);
                    return Ok(());
                }
                rules.replacements.push(Arc::new(self.enters_as(layer, name, how, zone, valid)?));
            }
            "CARDNAME enters the battlefield tapped." | "CARDNAME enters tapped." => {
                let tap = simple(Op::Act(crate::effects::enters_tapped()));
                let itself = self.filter("Card.Self")?;
                rules.replacements.push(Arc::new(Replacement::entering(itself, tap, Vec::new(), raw.to_owned())));
            }
            "You may choose not to untap CARDNAME during your untap step." => {
                rules.kws = rules.kws.with(Kw::MayStayTapped);
            }
            "This spell can't be countered." | "CARDNAME can't be countered." => {
                let itself = Some(self.filter("Card.Self")?);
                let on = Occasion::Countered { card: itself, abilities: false, cause: None };
                rules.replacements.push(Arc::new(Replacement::never(on, raw.to_owned())));
            }
            // about building a deck, which is over when a game starts. Java: `DeckFormat`
            "A deck can have any number of cards named CARDNAME." | "DeckLimit" | "CARDNAME can be your commander." => {
            }
            "MustBeBlockedByAll" => {
                let rule = Rule::LuresAll(self.filter(fields.next().unwrap_or_default())?);
                rules.statics.push(Arc::new(Static::Law(Law {
                    rule,
                    conditions: Vec::new(),
                    zones: None,
                    ignore: None,
                })));
            }
            "AlternateAdditionalCost" => self.one_of_costs(raw.split_once(':').map_or("", |(_, c)| c), rules)?,
            "Class" => return self.class_level(raw.strip_prefix("Class:").unwrap_or_default(), rules),
            // Java: `Player.initVariantsZones`, as the game is set up
            "MayEffectFromOpeningDeck" => {
                let name = fields.next().unwrap_or_default();
                let Some(SVar::Ability(a)) = self.svar(name) else { return Err(format!("sub-ability {name}")) };
                // what comes after that is only for drafts. Nobody drafts here, so the card is revealed and that is all
                let draft = self
                    .face
                    .svars
                    .iter()
                    .any(|(_, s)| matches!(s, SVar::Ability(a) if a.params.contains("ConditionGameTypes")));
                if draft && a.api == ApiType::Reveal {
                    return Ok(());
                }
                rules.from_deck.push(self.nested(name)?);
            }
            "MayEffectFromOpeningHand" => {
                let effect = self.sub(fields.next().unwrap_or_default())?;
                if effect.chain().any(|e| e.target.is_some() || matches!(e.op, Op::Charm { .. })) {
                    return Err("keyword line MayEffectFromOpeningHand with targets".to_owned());
                }
                rules.opening.push((effect, fields.next().is_some_and(|f| f.eq_ignore_ascii_case("!PlayFirst"))));
            }
            "You assign combat damage of each creature attacking you." => {
                rules.kws = rules.kws.with(Kw::AssignsDamageOfAttackers);
            }
            "PayLifeInsteadOf" if fields.clone().eq(["B"]) => rules.kws = rules.kws.with(Kw::PaysLifeForBlack),
            // only there to be found by its name
            "At the beginning of your upkeep, destroy this creature unless you pay {1} for each music counter on it" => {
            }
            name if name.starts_with("MustBeBlockedBy ") => {
                let rule = Rule::LuresOne(self.filter(&name["MustBeBlockedBy ".len()..])?);
                let law = Law { rule, conditions: Vec::new(), zones: None, ignore: None };
                rules.statics.push(Arc::new(Static::Law(law)));
            }
            "You may assign CARDNAME's combat damage divided as you choose among defending player and/or any number of \
             creatures they control." => rules.divides_damage = true,
            "If CARDNAME is unblocked, you may have it assign its combat damage to a creature defending player \
             controls." => rules.hits_creatures = true,
            "Spend only colored mana on X. No more than one mana of each color may be spent this way." => {
                rules.colors_of_x = true;
            }
            "While you're searching your library, you may cast CARDNAME from your library." => {
                rules.cast_when_searching = true;
            }
            // Java: `RollDiceEffect.getRerollCards`
            "Once each turn, you may pay {1} to reroll one or more dice you rolled." => {
                rules.rolls_again = Some(self.extra("1")?);
            }
            // Java: `RollDiceEffect.getIncrementCards`
            "After you roll a die, you may pay 1 life. If you do, increase or decrease the result by 1. Do this only \
             once each turn." => rules.changes_rolls = Some((self.extra("PayLife<1>")?, true)),
            "After you roll a die, you may remove a +1/+1 counter from Xenosquirrels. If you do, increase or decrease \
             the result by 1." => rules.changes_rolls = Some((self.extra("SubCounter<1/P1P1>")?, false)),
            "The number of loyalty counters on CARDNAME is equal to the number of Beebles you control." => {
                rules.loyalty_is = Some(self.filter("Beeble.YouCtrl")?);
            }
            name if prevention(name).is_some() => {
                rules.statics.extend(prevention(name).map(|g| Arc::new(Static::Guard(g))));
            }
            name => match special_flags(name) {
                Some(flags) => rules.kws = rules.kws.union(flags),
                None => return Err(format!("keyword line {name}")),
            },
        }
        Ok(())
    }
}

impl CardRules {
    /// Also sets the spell, which for an Aura that enchants players targets one of them.
    pub(crate) fn set_enchant(&mut self, filter: Filter) {
        // some enchant a card in a graveyard
        let zone = |(_, p): &(bool, Prop)| if let Prop::InZone(z) = p { Some(*z) } else { None };
        let named: Vec<_> = filter.0.iter().flat_map(|a| a.props.iter().filter_map(zone)).collect();
        let target = TargetSpec {
            filter: filter.clone(),
            zones: if named.is_empty() { vec![Zone::Battlefield] } else { named },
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
        self.spell = Some(Arc::new(Effect { target: Some(target), ..Effect::new(Op::AttachSource) }));
        self.enchant = Some(filter);
    }
}

impl Effect {
    pub(crate) fn new(op: Op) -> Self {
        Self {
            op,
            target: None,
            conditions: Vec::new(),
            unless: None,
            remember_targets: false,
            remember_mana: None,
            forget_others: false,
            next: None,
        }
    }
}

/// What a card calls itself in its text: "Hylda of the Icy Crown" is "Hylda". Java: `Lang.getNickName`
pub(crate) fn nickname(name: &str) -> &str {
    if let Some((first, _)) = name.split_once(',').or_else(|| name.split_once(':')) {
        return first;
    }
    let mut words = name.split(' ');
    let first = words.next().unwrap_or(name);
    // "Dr. Beverly Crusher" is not "Dr."
    if first.ends_with('.') { words.next().unwrap_or(first) } else { first }
}

pub(crate) fn simple(op: Op) -> Arc<Effect> {
    Arc::new(Effect::new(op))
}

pub(crate) fn activated(cost: Cost, effect: Arc<Effect>, text: String) -> Activated {
    Activated {
        immediate: false,
        cost,
        giver: None,
        effect,
        zone: Zone::Battlefield,
        also: None,
        tag: Tag::Plain,
        is_mana: false,
        sorcery_speed: false,
        your_turn: false,
        opponents_turn: false,
        first_combat: false,
        per_turn: None,
        per_turn_counted: None,
        loyalty: false,
        power_up: false,
        exhaust: false,
        boast: false,
        per_game: None,
        activator: None,
        not_while_paying: false,
        with_creatures: false,
        chooses: None,
        conditions: Vec::new(),
        cost_text: String::new(),
        text,
    }
}

pub(crate) fn alternative(base: Base) -> Alternative {
    Alternative { negated: false, base, props: Vec::new() }
}

/// Whether this means something different for each effect of a spell or ability.
fn depends_on_step(d: &Defined) -> bool {
    match d {
        // only filters for targets refer to the part before, which is known when they are asked
        Defined::Targets => true,
        Defined::Now(d)
        | Defined::Spawned(d)
        | Defined::ControllerOf(d)
        | Defined::OwnerOf(d)
        | Defined::HostOf(d)
        | Defined::AttachmentsOf(d)
        | Defined::Where(d, _) => depends_on_step(d),
        Defined::All(list) => list.iter().any(depends_on_step),
        _ => false,
    }
}

/// `CardPower`, `GreatestCardManaCost`, ...: what is asked about several cards. `None` if unknown.
fn measure(text: &str) -> Option<Lowered<Measure>> {
    Some(Ok(match text {
        "Amount" => Measure::Cards,
        "Colors" => Measure::Colors,
        "DifferentCardNames" => Measure::Names,
        "CardTypes" => Measure::CardTypes { permanent: false },
        "CardTypesPermanent" => Measure::CardTypes { permanent: true },
        "CreatureType" => Measure::CreatureTypes,
        // the older names of the same things
        "GreatestPower" => Measure::Each(Fold::Greatest, Trait::Power),
        "GreatestToughness" => Measure::Each(Fold::Greatest, Trait::Toughness),
        _ => {
            let folds = [("Greatest", Fold::Greatest), ("Least", Fold::Least), ("Different", Fold::Different)];
            let found = folds.into_iter().find_map(|(name, fold)| Some((fold, text.strip_prefix(name)?)));
            let (fold, name) = found.unwrap_or((Fold::Sum, text));
            let what = match name {
                "CardPower" => Trait::Power,
                "CardToughness" => Trait::Toughness,
                "CardManaCost" => Trait::ManaValue,
                "CastTotalManaSpent" => Trait::ManaSpent,
                "CardNumColors" => Trait::Colors,
                "CardCounters.ALL" => Trait::AllCounters,
                "StickerPower" => Trait::StickerPower,
                "StickerToughness" => Trait::StickerToughness,
                "CommanderCastFromCommandZone" => Trait::CommanderCasts,
                _ => match counter_kind(name.strip_prefix("CardCounters.")?) {
                    Ok(kind) => Trait::Counters(kind),
                    Err(missing) => return Some(Err(missing)),
                },
            };
            Measure::Each(fold, what)
        }
    }))
}

/// Whether this depends on the power or toughness of cards outside the battlefield.
pub(crate) fn measures_size(amount: &Amount) -> bool {
    match amount {
        Amount::Fixed(_) => false,
        Amount::Math(value, _) => measures_size(value),
        Amount::Count(c) => match &**c {
            Count::Of(Group::Cards(zones, _), Measure::Each(_, Trait::Power | Trait::Toughness)) => {
                *zones != [Zone::Battlefield]
            }
            Count::ForAffected(a) => measures_size(a),
            _ => false,
        },
    }
}

pub(crate) fn reached(m: Milestone) -> Condition {
    Condition { value: Amount::Count(Box::new(Count::Reached(m))), cmp: Cmp::Ge, to: Amount::Fixed(1) }
}

/// One amount if this holds, and another if not.
fn choose(c: Condition, yes: Amount, no: Amount) -> Count {
    Count::Compare { a: c.value, cmp: c.cmp, b: c.to, yes, no }
}

pub(crate) fn milestone(name: &str) -> Option<Milestone> {
    Some(match name {
        "Threshold" => Milestone::Threshold,
        "Metalcraft" => Milestone::Metalcraft,
        "Delirium" => Milestone::Delirium,
        "Hellbent" => Milestone::Hellbent,
        "Monarch" => Milestone::Monarch,
        "Blessing" => Milestone::Blessing,
        "EnduringStory" => Milestone::EnduringStory,
        "MaxSpeed" => Milestone::MaxSpeed,
        "Night" => Milestone::Night,
        "Revolt" => Milestone::Revolt,
        "Landfall" => Milestone::Landfall,
        _ => return None,
    })
}

/// Java: `PhaseType.parseRange`, see [`phases`].
pub(crate) fn during(text: &str) -> Lowered<Condition> {
    let value = Amount::Count(Box::new(Count::During(phases(text)?)));
    Ok(Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(1) })
}

pub(crate) fn your_turn(yes: bool) -> Condition {
    let value = Amount::Count(Box::new(Count::YourTurn));
    Condition { value, cmp: Cmp::Eq, to: Amount::Fixed(i32::from(yes)) }
}

/// Costs separate alternatives with `;` because `,` would end the argument elsewhere.
pub(crate) fn list(text: &str) -> String {
    // a comma is part of a name there, and filters have those written the other way round
    let parts: Vec<_> = text.split(';').map(|part| part.replace(", ", "; ")).collect();
    parts.join(",")
}

/// Whether some parameter of the face begins like this.
fn mentions(f: &Face, text: &str) -> bool {
    let has = |p: &Params| p.iter().any(|(_, v)| v.starts_with(text));
    let in_svar = |v: &SVar| matches!(v, SVar::Ability(a) if has(&a.params));
    f.abilities.iter().any(|a| has(&a.params))
        || f.triggers.iter().any(|t| has(&t.params))
        || f.statics.iter().any(|s| has(&s.params))
        || f.replacements.iter().any(|r| has(&r.params))
        || f.svars.iter().any(|(_, v)| in_svar(v))
}

/// `PaidREPLICATE` and so on, which the keywords about costs use here.
fn paid_times(body: &str) -> Option<Extra> {
    use Extra as E;
    let name = body.strip_prefix("Paid")?;
    [E::Replicate, E::Squad, E::Offspring, E::Conspire, E::Casualty, E::CasualtyX]
        .into_iter()
        .find(|e| e.name() == name)
}

/// What Forge calls the cards a cost was paid with. With `Cards` at the end they are the cards as
/// they are afterwards, which only matters for what they become in another zone.
fn paid(name: &str) -> Option<Paid> {
    Some(match name {
        "Sacrificed" => Paid::Sacrificed,
        "Discarded" | "DiscardedCards" => Paid::Discarded,
        "Exiled" => Paid::Exiled,
        "Collected" => Paid::Collected,
        "Returned" => Paid::Returned,
        "Milled" | "MilledCards" => Paid::Milled,
        "Revealed" | "RevealedCards" => Paid::Revealed,
        "Tapped" | "TappedCards" => Paid::Tapped,
        "Untapped" | "UntappedCards" => Paid::Untapped,
        "CounterPutCards" => Paid::Countered,
        _ => return None,
    })
}

pub(crate) fn evergreen(name: &str) -> Option<Kw> {
    Kw::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(name))
}

/// `R` for `red`, as costs have it.
pub(crate) fn color_name(letter: &str) -> String {
    let name = match letter {
        "W" => "white",
        "U" => "blue",
        "B" => "black",
        "R" => "red",
        "G" => "green",
        other => other,
    };
    name.to_owned()
}

/// `R` for `Red`. Java: `MagicColor.toShortString`.
pub(crate) fn color_letter(name: &str) -> &str {
    match name {
        "White" => "W",
        "Blue" => "U",
        "Black" => "B",
        "Red" => "R",
        "Green" => "G",
        other => other,
    }
}

/// `NonTargeted` is everyone but some, and `OppNonRemembered` all opponents but some.
fn all_but(text: &str) -> Option<(Defined, &str)> {
    match text.strip_prefix("OppNon") {
        Some(some) => Some((Defined::Opponents, some)),
        None => text.strip_prefix("Non").map(|some| (Defined::Players, some)),
    }
}

/// Rules written as text that the engine keeps as flags.
pub(crate) fn special_flags(text: &str) -> Option<KwSet> {
    let flags: &[Kw] = match text {
        "Unblockable" | "CARDNAME can't be blocked." => &[Kw::Unblockable],
        "CARDNAME can't block." => &[Kw::CantBlock],
        "CARDNAME can't attack." => &[Kw::CantAttack],
        "CARDNAME can't attack or block." => &[Kw::CantAttack, Kw::CantBlock],
        "CARDNAME attacks each combat if able." | "CARDNAME attacks each turn if able." => &[Kw::MustAttack],
        "CARDNAME must be blocked if able." => &[Kw::MustBeBlocked],
        "CARDNAME must be blocked by exactly one creature if able." => &[Kw::MustBeBlockedByOne],
        "CARDNAME must be blocked by two or more creatures if able." => &[Kw::MustBeBlockedByTwo],
        "All creatures able to block CARDNAME do so." => &[Kw::Lure],
        "This card doesn't untap during your next untap step." => &[Kw::StaysTapped],
        "CARDNAME can only attack alone." => &[Kw::AttacksOnlyAlone],
        "CARDNAME can't attack alone." => &[Kw::NotAttackingAlone],
        "CARDNAME can't block alone." => &[Kw::NotBlockingAlone],
        "CARDNAME can't attack or block alone." => &[Kw::NotAttackingAlone, Kw::NotBlockingAlone],
        "CARDNAME can't attack unless at least two other creatures attack." => &[Kw::AttacksWithTwo],
        "CARDNAME can't block unless at least two other creatures block." => &[Kw::BlocksWithTwo],
        "CARDNAME can't be destroyed by lethal damage unless lethal damage dealt by a single source is marked on it." => {
            &[Kw::DiesToOneSource]
        }
        "CARDNAME can't attack unless a creature with greater power also attacks." => &[Kw::AttacksWithStronger],
        "CARDNAME can't block unless a creature with greater power also blocks." => &[Kw::BlocksWithStronger],
        "CARDNAME can't attack unless a black or green creature also attacks." => &[Kw::AttacksWithBlackOrGreen],
        "CARDNAME count as Flame Burst." => &[Kw::FlameBurst],
        "As an additional cost to cast creature spells, you may pay any amount of mana. If you do, that creature enters \
         with that many additional +1/+1 counters on it." => &[Kw::BuysCounters],
        "CARDNAME count as Muscle Burst." => &[Kw::MuscleBurst],
        "During your next untap step, as you untap your permanents, return CARDNAME to its owner's hand." => {
            &[Kw::ReturnsAsItUntaps]
        }
        "Damage that would be dealt to CARDNAME can't be redirected." => &[Kw::NotRedirected],
        "Piracy" => &[Kw::Piracy],
        "Shaman's Trance" => &[Kw::ShamansTrance],
        "\"Left\" pile" => &[Kw::LeftPile],
        "\"Right\" pile" => &[Kw::RightPile],
        _ => return None,
    };
    Some(flags.iter().fold(KwSet::EMPTY, |all, k| all.with(*k)))
}

/// The same where players can have them as well.
pub(crate) fn any_counter_kind(name: &str) -> Lowered<CounterKind> {
    match name {
        "POISON" | "ENERGY" | "RAD" | "TICKET" | "EXPERIENCE" => Ok(CounterKind::Named(name.into())),
        _ => counter_kind(name),
    }
}

pub(crate) fn counter_kind(name: &str) -> Lowered<CounterKind> {
    Ok(match name {
        "P1P1" => CounterKind::P1P1,
        "M1M1" => CounterKind::M1M1,
        "LOYALTY" => CounterKind::Loyalty,
        "LORE" => CounterKind::Lore,
        "DEFENSE" => CounterKind::Defense,
        "STUN" | "Stun" => CounterKind::Stun,
        "Shield" => CounterKind::Named("SHIELD".into()),
        // these change the rules for whatever has them, or go on players
        "Any" | "ALL" | "POISON" | "ENERGY" | "RAD" | "TICKET" | "EachFromSource" | "AllColors" => {
            return Err(format!("counter {name}"));
        }
        _ if name.contains(',') => return Err(format!("counter {name}")),
        // Java does not care how they are written
        "Verse" | "Quest" | "Time" | "Dread" | "Contract" => CounterKind::Named(name.to_uppercase().into()),
        "Decayed" => CounterKind::Named(name.into()),
        "Exalted" => CounterKind::Named(name.into()),
        _ if name.chars().any(|c| c.is_ascii_lowercase()) => {
            return evergreen(name).map(CounterKind::Keyword).ok_or_else(|| format!("counter {name}"));
        }
        _ => CounterKind::Named(name.into()),
    })
}

/// These zones without the others, where `None` is all of them.
fn but_not(zones: Option<Vec<Zone>>, without: Option<Vec<Zone>>) -> Option<Vec<Zone>> {
    use Zone as Z;
    const ALL: [Zone; 9] =
        [Z::Library, Z::Hand, Z::Battlefield, Z::Graveyard, Z::Exile, Z::Stack, Z::Command, Z::Junkyard, Z::Nowhere];
    let Some(without) = without else { return zones };
    let mut left = zones.unwrap_or_else(|| ALL.to_vec());
    left.retain(|z| !without.contains(z));
    Some(left)
}

pub(crate) fn zone(name: &str) -> Lowered<Zone> {
    Ok(match name {
        "Library" => Zone::Library,
        "Hand" => Zone::Hand,
        "Battlefield" => Zone::Battlefield,
        "Graveyard" => Zone::Graveyard,
        "Exile" => Zone::Exile,
        "Stack" => Zone::Stack,
        "AttractionDeck" => Zone::AttractionDeck,
        "ContraptionDeck" => Zone::ContraptionDeck,
        "PlanarDeck" => Zone::PlanarDeck,
        "Command" => Zone::Command,
        "Sideboard" => Zone::Sideboard,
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
            "Combat Damage" => P::CombatDamage,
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

fn needs_decks(f: &Face) -> Vec<Zone> {
    let effects = [
        (ApiType::OpenAttraction, Zone::AttractionDeck),
        (ApiType::AssembleContraption, Zone::ContraptionDeck),
        (ApiType::PutSticker, Zone::StickerSheets),
    ];
    let has = |api: ApiType| {
        f.abilities.iter().any(|a| a.api == api)
            || f.svars.iter().any(|(_, v)| matches!(v, SVar::Ability(a) if a.api == api))
    };
    let mut all: Vec<_> = effects.into_iter().filter(|(api, _)| has(*api)).map(|(_, deck)| deck).collect();
    // cards that are looked for, played or counted there
    let outside = |params: &Params| params.iter().any(|(_, v)| v.split(',').any(|z| z.trim() == "Sideboard"));
    let wishes = f.abilities.iter().any(|a| outside(&a.params))
        || f.statics.iter().any(|s| outside(&s.params))
        || f.svars.iter().any(|(_, v)| match v {
            SVar::Ability(a) => outside(&a.params),
            SVar::Static(s) => outside(&s.params),
            SVar::Expr(e) => format!("{e:?}").contains("ValidSideboard"),
            _ => false,
        });
    if wishes || has(ApiType::Learn) {
        all.push(Zone::Sideboard);
    }
    all
}

/// `Hand,Graveyard`, or `All` for every zone.
pub(crate) fn zones(text: &str) -> Lowered<Vec<Zone>> {
    if text == "All" {
        use Zone as Z;
        return Ok(vec![Z::Battlefield, Z::Hand, Z::Graveyard, Z::Exile, Z::Stack, Z::Library, Z::Command]);
    }
    text.split([',', ' ']).filter(|z| !z.is_empty()).map(zone).collect()
}

pub(crate) fn count_zone(body: &str) -> Option<(Zone, &str)> {
    [
        ("Valid ", Zone::Battlefield),
        ("ValidGraveyard ", Zone::Graveyard),
        ("ValidHand ", Zone::Hand),
        ("ValidLibrary ", Zone::Library),
        ("ValidExile ", Zone::Exile),
        ("ValidSideboard ", Zone::Sideboard),
    ]
    .into_iter()
    .find_map(|(prefix, zone)| Some((zone, body.strip_prefix(prefix)?)))
}
