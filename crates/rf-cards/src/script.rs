//! Splits a card script into faces and raw lines.

use std::collections::BTreeMap;

use crate::text::trim;

/// How the faces of a card relate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    #[default]
    Single,
    Transform,
    Meld,
    Split,
    Flip,
    Adventure,
    Omen,
    Vengeance,
    Modal,
    Prepare,
    Specialize,
}

impl Layout {
    pub fn from_script(text: &str) -> Option<Self> {
        Some(match text {
            "None" => Self::Single,
            "Transform" | "DoubleFaced" => Self::Transform,
            "Meld" => Self::Meld,
            "Split" => Self::Split,
            "Flip" => Self::Flip,
            "Adventure" => Self::Adventure,
            "Omen" => Self::Omen,
            "Vengeance" => Self::Vengeance,
            "Modal" => Self::Modal,
            "Prepare" => Self::Prepare,
            "Specialize" => Self::Specialize,
            _ => return None,
        })
    }
}

/// A raw line value and where it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub number: usize,
    pub text: String,
}

/// Face 0 is the front, 1 the other half, 2..=6 the specialized versions in WUBRG order.
pub const FACES: usize = 7;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawFace {
    pub name: String,
    pub flavor_name: Option<String>,
    pub mana_cost: Option<Line>,
    pub colors: Option<Line>,
    pub types: Option<Line>,
    pub pt: Option<Line>,
    pub loyalty: Option<String>,
    pub defense: Option<String>,
    pub attraction_lights: Option<Line>,
    pub text: Option<String>,
    pub oracle: Option<String>,
    pub keywords: Vec<Line>,
    pub abilities: Vec<Line>,
    pub triggers: Vec<Line>,
    pub statics: Vec<Line>,
    pub replacements: Vec<Line>,
    pub deck_rules: Vec<Line>,
    pub draft_actions: Vec<Line>,
    /// By lower-case name; the line keeps the spelling used in the script as `(name, value)`.
    pub svars: BTreeMap<String, (String, Line)>,
    /// Same card name, different rules (attractions and some Un-cards).
    pub variants: Vec<(String, RawFace)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FaceSlot {
    Face(Box<RawFace>),
    /// `CopyFaceFrom:`: the front face of another card.
    CopyOf(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeckAi {
    pub no_ai_decks: bool,
    pub no_random_decks: bool,
    pub no_non_commander_decks: bool,
    pub hints: Option<String>,
    pub needs: Option<String>,
    pub has: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawCard {
    pub layout: Layout,
    pub faces: [Option<FaceSlot>; FACES],
    pub meld_with: Option<String>,
    pub color_identity_override: Option<i32>,
    /// Vanguard hand and life modifiers.
    pub hand_life: Option<String>,
    pub deck_ai: DeckAi,
}

/// A problem in a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub code: Code,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Code {
    /// The line starts with a word the format does not define.
    UnknownLine,
    /// A line that only makes sense after `Name:`.
    OutsideFace,
    BadLayout,
    BadMana,
    BadColor,
    BadPowerToughness,
    BadNumber,
    MissingMode,
    UnknownEffect,
    UnknownTrigger,
    UnknownStatic,
    UnknownReplacement,
    BadCost,
    MissingCost,
    BadKeyword,
    DuplicateParam,
    MissingSVar,
    WrongSVarKind,
    MissingFace,
}

impl RawCard {
    pub fn parse(script: &str) -> (Self, Vec<Diagnostic>) {
        let mut reader = Reader { card: Self::default(), face: 0, diagnostics: Vec::new() };
        for (i, line) in script.lines().map(trim).enumerate() {
            if !line.is_empty() && !line.starts_with('#') {
                reader.line(i + 1, line);
            }
        }
        (reader.card, reader.diagnostics)
    }

    pub fn raw_face(&self, i: usize) -> Option<&RawFace> {
        match self.faces.get(i)? {
            Some(FaceSlot::Face(f)) => Some(f),
            _ => None,
        }
    }
}

struct Reader {
    card: RawCard,
    face: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Reader {
    fn report(&mut self, line: usize, code: Code, detail: impl Into<String>) {
        self.diagnostics.push(Diagnostic { line, code, detail: detail.into() });
    }

    fn line(&mut self, number: usize, line: &str) {
        let (key, value) = match line.split_once(':') {
            Some((key, value)) if !key.is_empty() => (key, trim(value)),
            _ => (trim(line), ""),
        };
        match key {
            "ALTERNATE" => self.face = 1,
            "SPECIALIZE" => match ["WHITE", "BLUE", "BLACK", "RED", "GREEN"].iter().position(|c| *c == value) {
                Some(i) => self.face = 2 + i,
                None => self.report(number, Code::BadColor, value),
            },
            "AlternateMode" => match Layout::from_script(value) {
                Some(layout) => self.card.layout = layout,
                None => self.report(number, Code::BadLayout, value),
            },
            "Name" => {
                let face = RawFace { name: value.to_owned(), ..RawFace::default() };
                self.card.faces[self.face] = Some(FaceSlot::Face(Box::new(face)));
            }
            "CopyFaceFrom" => self.card.faces[self.face] = Some(FaceSlot::CopyOf(value.to_owned())),
            "MeldPair" => self.card.meld_with = Some(value.to_owned()),
            "HandLifeModifier" => self.card.hand_life = Some(value.to_owned()),
            "SETCOLORID" => match value.parse() {
                Ok(n) => self.card.color_identity_override = Some(n),
                Err(_) => self.report(number, Code::BadNumber, value),
            },
            "DeckHints" => self.card.deck_ai.hints = Some(value.to_owned()),
            "DeckNeeds" => self.card.deck_ai.needs = Some(value.to_owned()),
            "DeckHas" => self.card.deck_ai.has = Some(value.to_owned()),
            "AI" => match value.split_once(':') {
                Some(("RemoveDeck", "All")) => self.card.deck_ai.no_ai_decks = true,
                Some(("RemoveDeck", "Random")) => self.card.deck_ai.no_random_decks = true,
                Some(("RemoveDeck", "NonCommander")) => self.card.deck_ai.no_non_commander_decks = true,
                _ => self.report(number, Code::UnknownLine, line),
            },
            _ => {
                let Some(FaceSlot::Face(face)) = &mut self.card.faces[self.face] else {
                    self.report(number, Code::OutsideFace, line);
                    return;
                };
                if !face.line(number, key, value) {
                    self.report(number, Code::UnknownLine, line);
                }
            }
        }
    }
}

impl RawFace {
    /// Adds a line that belongs to a face. False if the key is unknown.
    fn line(&mut self, number: usize, key: &str, value: &str) -> bool {
        let line = || Line { number, text: value.to_owned() };
        match key {
            "ManaCost" => self.mana_cost = Some(line()),
            "Types" => self.types = Some(line()),
            "PT" => self.pt = Some(line()),
            "Colors" => self.colors = Some(line()),
            "Loyalty" => self.loyalty = Some(value.to_owned()),
            "Defense" => self.defense = Some(value.to_owned()),
            "Lights" => self.attraction_lights = Some(line()),
            "FlavorName" => self.flavor_name = Some(value.to_owned()),
            "Text" if value.is_empty() => {}
            "Text" => self.text = Some(value.to_owned()),
            "Oracle" => self.oracle = Some(value.to_owned()),
            "K" => self.keywords.push(line()),
            "A" => self.abilities.push(line()),
            "T" => self.triggers.push(line()),
            "S" => self.statics.push(line()),
            "R" => self.replacements.push(line()),
            "DeckRule" => self.deck_rules.push(line()),
            "Draft" => self.draft_actions.push(line()),
            "SVar" => {
                let (name, value) = value.split_once(':').unwrap_or((value, ""));
                let line = Line { number, text: value.to_owned() };
                self.svars.insert(name.to_ascii_lowercase(), (name.to_owned(), line));
            }
            "Variant" => {
                let Some((variant, rest)) = value.split_once(':') else { return false };
                let (key, value) = rest.split_once(':').unwrap_or((rest, ""));
                let i = self.variants.iter().position(|(n, _)| n == variant).unwrap_or_else(|| {
                    let face = Self { name: self.name.clone(), ..Self::default() };
                    self.variants.push((variant.to_owned(), face));
                    self.variants.len() - 1
                });
                return self.variants[i].1.line(number, key, trim(value));
            }
            _ => return false,
        }
        true
    }

    /// Fills in everything a variant leaves out from the face it belongs to.
    pub fn complete_variant(&self, variant: &Self) -> Self {
        fn or<T: Clone>(a: &Option<T>, b: &Option<T>) -> Option<T> {
            a.as_ref().or(b.as_ref()).cloned()
        }
        fn join(base: &[Line], extra: &[Line]) -> Vec<Line> {
            base.iter().chain(extra).cloned().collect()
        }
        let mut svars = self.svars.clone();
        svars.extend(variant.svars.clone());
        Self {
            name: variant.name.clone(),
            flavor_name: variant.flavor_name.clone(),
            mana_cost: or(&variant.mana_cost, &self.mana_cost),
            colors: or(&variant.colors, &self.colors),
            types: or(&variant.types, &self.types),
            pt: or(&variant.pt, &self.pt),
            loyalty: or(&variant.loyalty, &self.loyalty),
            defense: or(&variant.defense, &self.defense),
            attraction_lights: or(&variant.attraction_lights, &self.attraction_lights),
            text: or(&variant.text, &self.text),
            oracle: or(&variant.oracle, &self.oracle),
            keywords: join(&self.keywords, &variant.keywords),
            abilities: join(&self.abilities, &variant.abilities),
            triggers: join(&self.triggers, &variant.triggers),
            statics: join(&self.statics, &variant.statics),
            replacements: join(&self.replacements, &variant.replacements),
            deck_rules: join(&self.deck_rules, &variant.deck_rules),
            draft_actions: if variant.draft_actions.is_empty() {
                self.draft_actions.clone()
            } else {
                variant.draft_actions.clone()
            },
            svars,
            variants: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adventure_card_has_two_faces() {
        let script =
            "Name:Giant\nManaCost:2 R\nAlternateMode:Adventure\nOracle:\n\nALTERNATE\n\nName:Stomp\nManaCost:1 R\n";
        let (card, problems) = RawCard::parse(script);
        assert!(problems.is_empty());
        assert_eq!(card.layout, Layout::Adventure);
        assert_eq!(card.raw_face(0).unwrap().name, "Giant");
        assert_eq!(card.raw_face(1).unwrap().name, "Stomp");
    }

    #[test]
    fn variants_extend_the_base_face() {
        let (card, _) = RawCard::parse("Name:X\nPT:1/1\nK:Flying\nVariant:A:K:Haste\nVariant:B:PT:2/2\n");
        let face = card.raw_face(0).unwrap();
        let a = face.complete_variant(&face.variants[0].1);
        assert_eq!(a.keywords.iter().map(|k| k.text.as_str()).collect::<Vec<_>>(), ["Flying", "Haste"]);
        assert_eq!(a.pt.unwrap().text, "1/1");
    }
}
