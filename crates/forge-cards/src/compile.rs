//! Turns raw script lines into typed card data.

use crate::ability::{Ability, AbilityKind, Link, Replacement, SVar, SVars, StaticAbility, Trigger};
use crate::cost::Cost;
use crate::expr::Expr;
use crate::filter::Filter;
use crate::keyword::KeywordLine;
use crate::mana::{Colors, ManaCost};
use crate::params::Params;
use crate::script::{Code, DeckAi, Diagnostic, FaceSlot, Layout, Line, RawCard, RawFace};
use crate::types::{TypeLine, TypeLists};
use crate::{ApiType, ReplacementType, StaticMode, TriggerType};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub layout: Layout,
    /// Present faces with their slot; see [`crate::script::FACES`].
    pub faces: Vec<(usize, Face)>,
    pub meld_with: Option<String>,
    pub color_identity_override: Option<i32>,
    pub hand_life: Option<String>,
    pub deck_ai: DeckAi,
}

impl Card {
    pub fn face(&self, slot: usize) -> Option<&Face> {
        self.faces.iter().find(|(i, _)| *i == slot).map(|(_, f)| f)
    }

    /// The name players use. Only split cards are named after both halves.
    pub fn name(&self) -> String {
        match (self.face(0), self.face(1)) {
            (Some(a), Some(b)) if self.layout == Layout::Split => format!("{} // {}", a.name, b.name),
            (Some(a), _) => a.name.clone(),
            _ => String::new(),
        }
    }
}

/// Printed power or toughness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    /// The number to start from; `*` counts as 0.
    pub base: i32,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub name: String,
    pub flavor_name: Option<String>,
    /// `None` when the card cannot be cast for mana at all.
    pub mana_cost: Option<ManaCost>,
    pub colors: Colors,
    pub types: TypeLine,
    pub power: Option<Stat>,
    pub toughness: Option<Stat>,
    pub loyalty: Option<String>,
    pub defense: Option<String>,
    pub attraction_lights: Vec<u8>,
    pub text: String,
    pub oracle: String,
    pub keywords: Vec<KeywordLine>,
    pub abilities: Vec<Ability>,
    pub triggers: Vec<Trigger>,
    pub statics: Vec<StaticAbility>,
    pub replacements: Vec<Replacement>,
    pub deck_rules: Vec<String>,
    pub draft_actions: Vec<String>,
    pub svars: SVars,
    /// Complete faces, one per functional variant.
    pub variants: Vec<(String, Face)>,
}

/// Compiles a card. `copy_face` finds the front face of another card by name.
pub fn compile(
    raw: &RawCard,
    types: &TypeLists,
    copy_face: impl Fn(&str) -> Option<RawFace>,
) -> (Card, Vec<Diagnostic>) {
    let mut out = Vec::new();
    let mut faces = Vec::new();
    for (slot, face) in raw.faces.iter().enumerate() {
        match face {
            Some(FaceSlot::Face(f)) => faces.push((slot, compile_face(f, types, &mut out))),
            // problems in a copied face belong to the card it comes from
            Some(FaceSlot::CopyOf(name)) => match copy_face(name) {
                Some(f) => faces.push((slot, compile_face(&f, types, &mut Vec::new()))),
                None => out.push(problem(0, Code::MissingFace, name)),
            },
            None => {}
        }
    }
    if faces.first().is_none_or(|(slot, _)| *slot != 0) {
        out.push(problem(0, Code::MissingFace, "no front face"));
    }
    let card = Card {
        layout: raw.layout,
        faces,
        meld_with: raw.meld_with.clone(),
        color_identity_override: raw.color_identity_override,
        hand_life: raw.hand_life.clone(),
        deck_ai: raw.deck_ai.clone(),
    };
    (card, out)
}

fn problem(line: usize, code: Code, detail: impl Into<String>) -> Diagnostic {
    Diagnostic { line, code, detail: detail.into() }
}

fn compile_face(raw: &RawFace, types: &TypeLists, out: &mut Vec<Diagnostic>) -> Face {
    let mut face = compile_one(raw, types, out);
    for (name, variant) in &raw.variants {
        let first_new = out.len();
        let compiled = compile_one(&raw.complete_variant(variant), types, out);
        // inherited lines were already checked with the base face
        let mut i = first_new;
        while i < out.len() {
            if out[..first_new].contains(&out[i]) {
                out.remove(i);
            } else {
                i += 1;
            }
        }
        face.variants.push((name.clone(), compiled));
    }
    face
}

fn compile_one(raw: &RawFace, types: &TypeLists, out: &mut Vec<Diagnostic>) -> Face {
    let mana_cost = raw
        .mana_cost
        .as_ref()
        .filter(|l| l.text != "no cost")
        .and_then(|l| ManaCost::parse(&l.text).map_err(|e| out.push(problem(l.number, Code::BadMana, e))).ok());
    let colors = match &raw.colors {
        Some(l) => l.text.split(',').fold(Colors::NONE, |all, name| {
            all.union(Colors::from_name(name).unwrap_or_else(|| {
                out.push(problem(l.number, Code::BadColor, name));
                Colors::NONE
            }))
        }),
        None => mana_cost.as_ref().map_or(Colors::NONE, ManaCost::colors),
    };
    let (power, toughness) = match &raw.pt {
        Some(l) => match l.text.split_once('/').and_then(|(p, t)| Some((stat(p)?, stat(t)?))) {
            Some((p, t)) => (Some(p), Some(t)),
            None => {
                out.push(problem(l.number, Code::BadPowerToughness, &l.text));
                (None, None)
            }
        },
        None => (None, None),
    };
    let lights = raw.attraction_lights.as_ref().map_or_else(Vec::new, |l| {
        l.text
            .split(' ')
            .filter_map(|n| n.parse().map_err(|_| out.push(problem(l.number, Code::BadNumber, n))).ok())
            .collect()
    });

    let mut cx = Lines { out };
    let abilities = raw.abilities.iter().filter_map(|l| cx.ability(l)).collect();
    let triggers = raw.triggers.iter().filter_map(|l| cx.trigger(l)).collect();
    let statics = raw.statics.iter().filter_map(|l| cx.static_ability(l)).collect();
    let replacements = raw.replacements.iter().filter_map(|l| cx.replacement(l)).collect();
    let keywords = raw.keywords.iter().filter_map(|l| cx.keyword(l)).collect();
    let mut svars = SVars::default();
    for (name, line) in raw.svars.values() {
        let value = cx.svar(line);
        svars.insert(name, value);
    }

    let mut face = Face {
        name: raw.name.clone(),
        flavor_name: raw.flavor_name.clone(),
        mana_cost,
        colors,
        types: raw.types.as_ref().map_or_else(TypeLine::default, |l| TypeLine::parse(&l.text, types)),
        power,
        toughness,
        loyalty: raw.loyalty.clone(),
        defense: raw.defense.clone(),
        attraction_lights: lights,
        text: raw.text.clone().unwrap_or_default(),
        oracle: raw.oracle.clone().unwrap_or_default(),
        keywords,
        abilities,
        triggers,
        statics,
        replacements,
        deck_rules: raw.deck_rules.iter().map(|l| l.text.clone()).collect(),
        draft_actions: raw.draft_actions.iter().map(|l| l.text.clone()).collect(),
        svars,
        variants: Vec::new(),
    };
    check_links(raw, &mut face, out);
    face
}

/// `*` is worked out by a static ability, so only the fixed part counts: `1+*` is 1.
fn stat(text: &str) -> Option<Stat> {
    let fixed = text.replace("+*", "").replace("-*", "").replace("*+", "").replace('*', "0");
    Some(Stat { base: fixed.parse().ok()?, text: text.to_owned() })
}

/// What kind of SVar a parameter has to name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Ability,
    Trigger,
    Static,
    Replacement,
    Any,
}

impl Target {
    fn accepts(self, svar: &SVar) -> bool {
        match self {
            Self::Ability => matches!(svar, SVar::Ability(_)),
            Self::Trigger => matches!(svar, SVar::Trigger(_)),
            Self::Static => matches!(svar, SVar::Static(_)),
            Self::Replacement => matches!(svar, SVar::Replacement(_)),
            Self::Any => true,
        }
    }
}

#[derive(Clone, Copy)]
enum Separator {
    None,
    Comma,
    Ampersand,
}

/// Parameters that name SVars wherever they appear.
const LINKS: &[(&str, Target, Separator)] = {
    use Separator::{Ampersand, Comma, None};
    use Target::{Ability, Any, Replacement, Static, Trigger};
    &[
        ("SubAbility", Ability, None),
        ("Execute", Ability, None),
        ("PreventionSubAbility", Ability, None),
        ("WinSubAbility", Ability, None),
        ("OtherwiseSubAbility", Ability, None),
        ("BidSubAbility", Ability, None),
        ("ChooseNumberSubAbility", Ability, None),
        ("Lowest", Ability, None),
        ("Highest", Ability, None),
        ("NotLowest", Ability, None),
        ("GuessCorrect", Ability, None),
        ("GuessWrong", Ability, None),
        ("MatchedAbility", Ability, None),
        ("UnmatchedAbility", Ability, None),
        ("HeadsSubAbility", Ability, None),
        ("TailsSubAbility", Ability, None),
        ("LoseSubAbility", Ability, None),
        ("TrueSubAbility", Ability, None),
        ("FalseSubAbility", Ability, None),
        ("ChosenPile", Ability, None),
        ("UnchosenPile", Ability, None),
        ("RepeatSubAbility", Ability, None),
        ("FallbackAbility", Ability, None),
        ("ChooseSubAbility", Ability, None),
        ("CantChooseSubAbility", Ability, None),
        ("RegenerationAbility", Ability, None),
        ("ReturnAbility", Ability, None),
        ("GiftAbility", Ability, None),
        ("VoteSubAbility", Ability, None),
        ("VoteTiedAbility", Ability, None),
        ("Abilities", Ability, Comma),
        ("Triggers", Trigger, Comma),
        ("AddTriggers", Trigger, Comma),
        ("StaticAbilities", Static, Comma),
        ("AddStaticAbilities", Static, Comma),
        ("ReplacementEffects", Replacement, Comma),
        ("Replacements", Replacement, Comma),
        ("AddAbility", Ability, Ampersand),
        ("AddTrigger", Trigger, Ampersand),
        ("AddStaticAbility", Static, Ampersand),
        ("AddReplacementEffect", Replacement, Ampersand),
        ("AddSVars", Any, Comma),
        ("sVars", Any, Comma),
        ("TriggersWhenSpent", Any, None),
        ("ExtraTurnDelayedTrigger", Any, None),
        ("ExtraTurnDelayedTriggerExecute", Any, None),
        ("ExtraPhaseDelayedTrigger", Any, None),
        ("ExtraPhaseDelayedTriggerExecute", Any, None),
    ]
};

/// Effects whose `Choices$` lists sub-abilities.
const CHOICE_APIS: &[ApiType] =
    &[ApiType::Charm, ApiType::GenericChoice, ApiType::AssignGroup, ApiType::VillainousChoice, ApiType::Vote];

fn links(params: &Params, api: Option<ApiType>, replacement: bool) -> Vec<Link> {
    let mut out = Vec::new();
    let mut add = |param: &str, svar: &str| {
        let svar = crate::text::trim(svar);
        if !svar.is_empty() && svar.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push(Link { param: param.to_owned(), svar: svar.to_owned() });
        }
    };
    for (param, value) in params.iter() {
        if let Some((_, _, separator)) = LINKS.iter().find(|(n, ..)| n.eq_ignore_ascii_case(param)) {
            match separator {
                Separator::None => add(param, value),
                Separator::Comma => value.split(',').for_each(|v| add(param, v)),
                Separator::Ampersand => value.split(" & ").for_each(|v| add(param, v)),
            }
        } else if param.eq_ignore_ascii_case("Choices") && api.is_some_and(|a| CHOICE_APIS.contains(&a)) {
            value.split(',').for_each(|v| add(param, v));
        } else if param.eq_ignore_ascii_case("ResultSubAbilities") && api == Some(ApiType::RollDice) {
            value.split(',').filter_map(|v| v.split_once(':')).for_each(|(_, v)| add(param, v));
        } else if param.eq_ignore_ascii_case("ReplaceWith") && replacement {
            add(param, value);
        }
    }
    out
}

/// Reads one line that Forge makes up for a keyword, in the form it would have in an SVar.
pub fn line(text: &str) -> SVar {
    let mut problems = Vec::new();
    Lines { out: &mut problems }.svar(&Line { number: 0, text: text.to_owned() })
}

struct Lines<'a> {
    out: &'a mut Vec<Diagnostic>,
}

impl Lines<'_> {
    fn params(&mut self, line: &Line) -> Params {
        let (params, duplicates) = Params::parse(&line.text);
        self.out.extend(duplicates.into_iter().map(|d| problem(line.number, Code::DuplicateParam, d)));
        params
    }

    fn ability(&mut self, line: &Line) -> Option<Ability> {
        let params = self.params(line);
        match AbilityKind::ALL.into_iter().find(|k| params.contains(k.prefix())) {
            Some(kind) => self.ability_from(kind, params, line.number),
            None => {
                self.out.push(problem(line.number, Code::UnknownEffect, &line.text));
                None
            }
        }
    }

    fn ability_from(&mut self, kind: AbilityKind, params: Params, number: usize) -> Option<Ability> {
        let name = params.get(kind.prefix()).unwrap_or_default();
        let Some(api) = ApiType::from_script(name) else {
            self.out.push(problem(number, Code::UnknownEffect, name));
            return None;
        };
        let cost = match params.get("Cost") {
            // the cost of a sub-ability is read by its effect, if at all
            _ if kind == AbilityKind::Sub => None,
            Some(text) => Some(self.cost(text, number)?),
            None if kind == AbilityKind::Spell => None,
            None => {
                self.out.push(problem(number, Code::MissingCost, name));
                return None;
            }
        };
        let targets = params.get("ValidTgts").map(Filter::parse);
        let links = links(&params, Some(api), false);
        Some(Ability { kind, api, cost, targets, params, links })
    }

    fn cost(&mut self, text: &str, number: usize) -> Option<Cost> {
        Cost::parse(text).map_err(|e| self.out.push(problem(number, Code::BadCost, e))).ok()
    }

    fn trigger(&mut self, line: &Line) -> Option<Trigger> {
        let params = self.params(line);
        self.trigger_from(params, line.number)
    }

    fn trigger_from(&mut self, params: Params, number: usize) -> Option<Trigger> {
        let mode = params.get("Mode").unwrap_or_default();
        let Some(mode) = TriggerType::from_script(mode) else {
            let code = if mode.is_empty() { Code::MissingMode } else { Code::UnknownTrigger };
            self.out.push(problem(number, code, mode));
            return None;
        };
        let links = links(&params, None, false);
        Some(Trigger { mode, params, links })
    }

    fn static_ability(&mut self, line: &Line) -> Option<StaticAbility> {
        let params = self.params(line);
        match static_modes(params.get("Mode").unwrap_or_default()) {
            Ok(modes) => Some(static_from(modes, params)),
            Err(mode) => {
                let code = if mode.is_empty() { Code::MissingMode } else { Code::UnknownStatic };
                self.out.push(problem(line.number, code, mode));
                None
            }
        }
    }

    fn replacement(&mut self, line: &Line) -> Option<Replacement> {
        let params = self.params(line);
        self.replacement_from(params, line.number)
    }

    fn replacement_from(&mut self, params: Params, number: usize) -> Option<Replacement> {
        let event = params.get("Event").unwrap_or_default();
        let Some(event) = ReplacementType::from_script(event) else {
            self.out.push(problem(number, Code::UnknownReplacement, event));
            return None;
        };
        let links = links(&params, None, true);
        Some(Replacement { event, params, links })
    }

    fn keyword(&mut self, line: &Line) -> Option<KeywordLine> {
        KeywordLine::parse(&line.text)
            .map_err(|e| self.out.push(problem(line.number, Code::BadKeyword, format!("{} ({e})", line.text))))
            .ok()
    }

    /// Works out what an SVar holds from its text. Trigger and static modes never share a
    /// name, so `Mode$` is enough to tell those two apart.
    fn svar(&mut self, line: &Line) -> SVar {
        let text = || SVar::Text(line.text.clone());
        if let Ok(n) = line.text.parse() {
            return SVar::Number(n);
        }
        if !line.text.contains('$') {
            return text();
        }
        let (params, _) = Params::parse(&line.text);
        if let Some(kind) = AbilityKind::ALL.into_iter().find(|k| params.contains(k.prefix())) {
            let params = self.params(line);
            return self.ability_from(kind, params, line.number).map_or_else(text, SVar::Ability);
        }
        if params.contains("Event") {
            let params = self.params(line);
            return self.replacement_from(params, line.number).map_or_else(text, SVar::Replacement);
        }
        if let Some(mode) = params.get("Mode") {
            if let Ok(modes) = static_modes(mode) {
                let params = self.params(line);
                return SVar::Static(static_from(modes, params));
            }
            // without Execute and a known mode, it is data some effect reads by name
            if TriggerType::from_script(mode).is_some() || params.contains("Execute") {
                let params = self.params(line);
                return self.trigger_from(params, line.number).map_or_else(text, SVar::Trigger);
            }
            return text();
        }
        // a sticker
        if params.contains("Kind") {
            return text();
        }
        Expr::parse(&line.text).map_or_else(text, SVar::Expr)
    }
}

fn static_modes(text: &str) -> Result<Vec<StaticMode>, String> {
    let names = text.split([',', ' ']).filter(|n| !n.is_empty());
    let modes = names.map(|n| StaticMode::from_script(n).ok_or_else(|| n.to_owned())).collect::<Result<Vec<_>, _>>()?;
    if modes.is_empty() { Err(String::new()) } else { Ok(modes) }
}

fn static_from(modes: Vec<StaticMode>, params: Params) -> StaticAbility {
    let links = links(&params, None, false);
    StaticAbility { modes, params, links }
}

/// Reports parameters that name an SVar the face does not have, or one of the wrong kind.
fn check_links(raw: &RawFace, face: &mut Face, out: &mut Vec<Diagnostic>) {
    let mut check = |links: &[Link], number: usize| {
        for link in links {
            let target = LINKS
                .iter()
                .find(|(n, ..)| n.eq_ignore_ascii_case(&link.param))
                .map_or(Target::Ability, |(_, target, _)| *target);
            let detail = || format!("{}$ {}", link.param, link.svar);
            match face.svars.get(&link.svar) {
                None => out.push(problem(number, Code::MissingSVar, detail())),
                Some(svar) if !target.accepts(svar) => out.push(problem(number, Code::WrongSVarKind, detail())),
                Some(_) => {}
            }
        }
    };
    let line = |lines: &[Line], params: &Params| {
        lines.iter().find(|l| Params::parse(&l.text).0 == *params).map_or(0, |l| l.number)
    };
    for a in &face.abilities {
        check(&a.links, line(&raw.abilities, &a.params));
    }
    for t in &face.triggers {
        check(&t.links, line(&raw.triggers, &t.params));
    }
    for s in &face.statics {
        check(&s.links, line(&raw.statics, &s.params));
    }
    for r in &face.replacements {
        check(&r.links, line(&raw.replacements, &r.params));
    }
    for (name, svar) in face.svars.iter() {
        let links = match svar {
            SVar::Ability(a) => &a.links,
            SVar::Trigger(t) => &t.links,
            SVar::Static(s) => &s.links,
            SVar::Replacement(r) => &r.links,
            _ => continue,
        };
        check(links, raw.svars.get(name).map_or(0, |(_, l)| l.number));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(script: &str) -> (Card, Vec<Code>) {
        let (raw, _) = RawCard::parse(script);
        let (card, problems) = compile(&raw, &TypeLists::default(), |_| None);
        (card, problems.into_iter().map(|p| p.code).collect())
    }

    #[test]
    fn links_resolve_through_svars() {
        let (card, problems) = card(
            "Name:Elvish Visionary\nManaCost:1 G\nTypes:Creature Elf Shaman\nPT:1/1\n\
             T:Mode$ ChangesZone | Destination$ Battlefield | ValidCard$ Card.Self | Execute$ TrigDraw\n\
             SVar:TrigDraw:DB$ Draw | NumCards$ 1\nOracle:x\n",
        );
        assert_eq!(problems, []);
        let face = card.face(0).unwrap();
        let link = &face.triggers[0].links[0];
        assert!(matches!(face.svars.get(&link.svar), Some(SVar::Ability(a)) if a.api == ApiType::Draw));
    }

    #[test]
    fn script_mistakes_are_reported() {
        let broken = |line: &str| card(&format!("Name:X\nManaCost:1\nTypes:Instant\n{line}\nSVar:N:3\n")).1;
        assert_eq!(broken("A:SP$ Explode"), [Code::UnknownEffect]);
        assert_eq!(broken("A:AB$ Draw | NumCards$ 1"), [Code::MissingCost]);
        assert_eq!(broken("A:SP$ Draw | SubAbility$ DBGone"), [Code::MissingSVar]);
        assert_eq!(broken("A:SP$ Draw | SubAbility$ N"), [Code::WrongSVarKind]);
        assert_eq!(broken("T:Mode$ Sneezes"), [Code::UnknownTrigger]);
        assert_eq!(broken("S:Mode$ Continous"), [Code::UnknownStatic]);
    }

    #[test]
    fn star_power_counts_as_zero() {
        assert_eq!(stat("*").unwrap().base, 0);
        assert_eq!(stat("1+*").unwrap().base, 1);
    }
}
