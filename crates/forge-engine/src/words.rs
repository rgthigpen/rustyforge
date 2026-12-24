//! Words in the text of a card that were replaced by others, such as "Forest" by "Island".
//!
//! Java does that with the parameters of scripts during the game (`AbilityUtils.applyTextChangeEffects`). Here
//! the script is changed in the same way and translated again, see [`crate::library::Shelf::reworded`].

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::script::{FaceSlot, Line, RawCard, RawFace};
use forge_cards::types::TypeLine;

use crate::layers::What;
use crate::log::Kind;
use crate::rules::{CardRules, Effect, Op, Zone};
use crate::state::{CardId, Game, StackItem};

/// Keys whose values Java leaves alone. Java: `CardTraitBase.noChangeKeys`.
const UNCHANGED: [&str; 5] = ["TokenScript", "NewName", "DefinedName", "ChooseFromList", "AddAbility"];

/// What kind of ability it is. Java has read these before any word changes, and "Red" is in `ReduceCost`.
const KINDS: [&str; 6] = ["DB", "AB", "SP", "ST", "Mode", "Event"];

/// Every color word. Java: `AbilityUtils.applyTextChangeEffects`.
pub(crate) const ANY: &str = "Any";
const COLORS: [&str; 5] = ["White", "Blue", "Black", "Red", "Green"];

/// The word for the first of these colors.
pub(crate) fn color_word(colors: Colors) -> Option<&'static str> {
    COLORS.get(colors.0.trailing_zeros() as usize).copied()
}

/// The words that one stands for, without the one that they become.
fn all_of<'a>(old: &'a str, new: &str) -> Vec<&'a str> {
    if old == ANY { COLORS.into_iter().filter(|c| *c != new).collect() } else { vec![old] }
}

/// Which words became which others. Java: `CardChangedWords`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    colors: Vec<(String, String)>,
    types: Vec<(String, String)>,
    /// The changes of types as they came. What a card is goes through each of them, and is not changed by a word
    /// that it no longer has. Java: `Card.changedCardTypesByText`.
    in_turn: Vec<(String, String)>,
}

/// One such change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reworded {
    pub color: bool,
    pub old: String,
    pub new: String,
}

impl Words {
    pub(crate) fn of<'a>(changes: impl Iterator<Item = &'a Reworded>) -> Self {
        let mut words = Self::default();
        for c in changes {
            let list = if c.color { &mut words.colors } else { &mut words.types };
            // what became this word before becomes the new one as well
            list.iter_mut().filter(|(_, to)| *to == c.old).for_each(|(_, to)| to.clone_from(&c.new));
            list.retain(|(from, _)| *from != c.old);
            list.push((c.old.clone(), c.new.clone()));
            if !c.color {
                words.in_turn.push((c.old.clone(), c.new.clone()));
            }
        }
        // one after the other in the order of a hash map, where a later one can find what an earlier one wrote
        for list in [&mut words.colors, &mut words.types] {
            let mut keys: Vec<_> = list.iter().map(|(from, _)| from.clone()).collect();
            crate::rng::hash_set_order(&mut keys);
            list.sort_by_key(|(from, _)| keys.iter().position(|k| k == from));
        }
        words
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.colors.is_empty() && self.types.is_empty()
    }

    /// Java: `AbilityUtils.applyTextChangeEffects`.
    fn text(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (old, new) in &self.colors {
            for old in all_of(old, new) {
                text = replace(&text, &old.to_lowercase(), &new.to_lowercase());
                text = replace(&text, old, new);
            }
        }
        for (old, new) in &self.types {
            text = replace(&text, old, new);
        }
        text
    }

    /// A value, which can be the names of other parts of the script.
    fn value(&self, value: &str, face: &RawFace) -> String {
        let is_name = |text: &str| face.svars.contains_key(&text.trim().to_lowercase());
        if is_name(value) {
            return value.to_owned();
        }
        for separator in [" & ", ","] {
            if value.split(separator).any(is_name) {
                let parts = value.split(separator).map(|p| if is_name(p) { p.to_owned() } else { self.text(p) });
                return parts.collect::<Vec<_>>().join(separator);
            }
        }
        self.text(value)
    }

    /// The parameters of an ability, as in `DB$ Pump | ValidTgts$ Creature.Red`.
    fn parameters(&self, text: &str, face: &RawFace) -> String {
        let one = |part: &str| match part.split_once('$') {
            Some((key, value)) if !UNCHANGED.contains(&key.trim()) && !KINDS.contains(&key.trim()) => {
                let lead = value.len() - value.trim_start().len();
                format!("{key}${}{}", &value[..lead], self.value(&value[lead..], face))
            }
            _ => part.to_owned(),
        };
        if text.split('|').any(|p| p.trim_start().starts_with("LockInText$")) {
            return text.to_owned();
        }
        text.split('|').map(one).collect::<Vec<_>>().join("|")
    }

    fn face(&self, old: &RawFace) -> RawFace {
        let mut face = old.clone();
        let change = |line: &mut Line| line.text = self.parameters(&line.text, old);
        for lines in [&mut face.abilities, &mut face.triggers, &mut face.statics, &mut face.replacements] {
            lines.iter_mut().for_each(change);
        }
        for line in &mut face.keywords {
            line.text = line.text.split(':').map(|p| self.value(p, old)).collect::<Vec<_>>().join(":");
        }
        for (_, line) in face.svars.values_mut() {
            // an ability, or an amount such as `Count$Valid Forest.YouCtrl`
            let start = line.text.split_once('$').map_or("", |(key, _)| key.trim());
            let ability = KINDS.contains(&start);
            line.text = if ability { self.parameters(&line.text, old) } else { self.text(&line.text) };
        }
        if let Some(line) = &mut face.types {
            let mut types: Vec<_> = line.text.split_whitespace().map(str::to_owned).collect();
            change_types(&self.in_turn, &mut types);
            line.text = types.join(" ");
        }
        face
    }

    /// What Java's pattern would make of the script, for finding out whether that differs from [`Words::script`].
    pub(crate) fn script_as_java(&self, raw: &RawCard) -> RawCard {
        AS_JAVA.set(true);
        let script = self.script(raw);
        AS_JAVA.set(false);
        script
    }

    pub(crate) fn script(&self, raw: &RawCard) -> RawCard {
        let mut raw = raw.clone();
        for slot in raw.faces.iter_mut().flatten() {
            if let FaceSlot::Face(face) = slot {
                **face = self.face(face);
            }
        }
        raw
    }

    /// The token that an ability with these words makes. Java: `TokenInfo.protoTypeApplyTextChange`, which changes
    /// more than the text.
    pub(crate) fn token(&self, token: &mut CardRules) {
        let letter = |name: &str| Colors::from_name(&name.to_lowercase()).unwrap_or(Colors::NONE);
        for (old, new) in &self.colors {
            for old in all_of(old, new) {
                let (old, new) = (letter(old), letter(new));
                if token.colors.0 & old.0 != 0 {
                    token.colors = Colors(token.colors.0 & !old.0 | new.0);
                }
            }
        }
        let mut subtypes = token.types.subtypes.clone();
        if change_types(&self.types, &mut subtypes) {
            if token.name.ends_with(" Token") {
                token.name = format!("{} Token", subtypes.join(" "));
            }
            Arc::make_mut(&mut token.types).subtypes = subtypes;
        }
    }

    fn types_of(&self, types: &mut TypeLine) {
        change_types(&self.in_turn, &mut types.subtypes);
    }
}

/// Java: `WordChangedType`, where the new one comes last.
fn change_types(words: &[(String, String)], types: &mut Vec<String>) -> bool {
    let mut changed = false;
    for (old, new) in words {
        if types.contains(old) {
            types.retain(|t| t != old && t != new);
            types.push(new.clone());
            changed = true;
        }
    }
    changed
}

thread_local! {
    /// Whether words are found as Java finds them, also in front of more letters ([`Words::script_as_java`]).
    static AS_JAVA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Java: `getReplacedText`, with `(?<!named.{0,100})\b(non)?` before the word. The word has to end there as well, which
/// Java's own comment says ("use word boundaries") and its pattern does not ask: replacing the creature type Bat makes
/// "Battlefield" in a script "Elftlefield". A plural stands for the word.
fn replace(text: &str, old: &str, new: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // it is the start of a keyword as well: Forestwalk, Plainscycling (CR 702.14, 702.29)
    let ends = |i: usize| {
        let rest = &text[i..];
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        let keyword = ["walk", "cycling"].iter().any(|k| rest.starts_with(k));
        AS_JAVA.get() || keyword || !rest.chars().next().is_some_and(word)
    };
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    while let Some(found) = text[at..].find(old).map(|i| i + at) {
        let start = if text[at..found].ends_with("non") { found - 3 } else { found };
        let begins = |i: usize| !text[..i].chars().next_back().is_some_and(word);
        let start = if begins(start) { start } else { found };
        // a name is none of the words
        let before = text[..start].rfind("named").map(|i| start - (i + "named".len()));
        out.push_str(&text[at..found]);
        let fits = begins(start) && before.is_none_or(|n| n > 100) && ends(found + old.len());
        out.push_str(if fits { new } else { old });
        at = found + old.len();
    }
    out.push_str(&text[at..]);
    out
}

/// The rules with new words for what `now` says, if `plain` is what the script alone would give.
pub(crate) fn carry_over(now: &CardRules, plain: &CardRules, mut new: CardRules, words: &Words) -> CardRules {
    new.name.clone_from(&now.name);
    if now.types != plain.types {
        let mut types = TypeLine::clone(&now.types);
        words.types_of(&mut types);
        new.types = Arc::new(types);
    }
    if now.colors != plain.colors {
        new.colors = now.colors;
    }
    if (now.power, now.toughness) != (plain.power, plain.toughness) {
        (new.power, new.toughness) = (now.power, now.toughness);
    }
    // what it was given when it was made comes after its own
    new.triggers.extend(now.triggers.iter().skip(plain.triggers.len()).cloned());
    new.activated.extend(now.activated.iter().skip(plain.activated.len()).cloned());
    new.statics.extend(now.statics.iter().skip(plain.statics.len()).cloned());
    new
}

/// What each part of an effect became.
fn pairs(old: &Arc<Effect>, new: &Arc<Effect>, out: &mut Vec<(Arc<Effect>, Arc<Effect>)>) {
    out.push((Arc::clone(old), Arc::clone(new)));
    if let (Op::Charm { modes: a, .. }, Op::Charm { modes: b, .. }) = (&old.op, &new.op) {
        a.iter().zip(b).for_each(|((a, _), (b, _))| pairs(a, b, out));
    }
    if let (Some(a), Some(b)) = (&old.next, &new.next) {
        pairs(a, b, out);
    }
}

impl Game {
    /// What a card says with its words changed. `None` if nothing is, or if that cannot be translated.
    pub(crate) fn reword(&mut self, id: CardId) {
        let card = self.card(id);
        let changes = card.changes.iter().filter_map(|a| if let What::Words(w) = &a.what { Some(&**w) } else { None });
        let words = Words::of(changes);
        if words.is_empty() {
            if self.card(id).reworded.is_some() {
                self.card_mut(id).reworded = None;
            }
            return;
        }
        let now = Arc::clone(self.card(id).original());
        let known = self.card(id).reworded.as_ref().is_some_and(|(from, w, _)| Arc::ptr_eq(from, &now) && *w == words);
        if known {
            return;
        }
        if self.library.rewording_differs(&now, &words) {
            self.java_mistake("replacing a word also changes what it is only the start of, as Battlefield for Bat");
        }
        let new = match self.library.reworded(&now, &words) {
            Ok(new) => new,
            Err(why) => {
                self.note(Kind::Other, |s| s.t("The text of ").card(id).text(format!(" stays as it is: {why}")));
                Arc::clone(&now)
            }
        };
        self.card_mut(id).reworded = Some((now, words, new));
    }

    /// The words that were changed on a card, for what it makes.
    pub(crate) fn words_of(&self, id: CardId) -> Option<&Words> {
        self.card(id).reworded.as_ref().map(|(_, words, _)| words)
    }

    /// What the cards say that something on the stack comes from, if any words are changed at all.
    pub(crate) fn sayings(&self) -> Vec<(CardId, Arc<CardRules>)> {
        let changes = |c: &crate::state::Card| {
            let chosen = |s: &Arc<crate::rules::Static>| matches!(&**s, crate::rules::Static::Continuous { modifiers, .. } if modifiers.chosen_words);
            c.reworded.is_some() || c.rules.statics.iter().any(chosen)
        };
        if self.stack.is_empty() || !self.cards.iter().any(changes) {
            return Vec::new();
        }
        self.stack.iter().map(|i| i.ctx.source.obj.id).map(|id| (id, Arc::clone(&self.card(id).rules))).collect()
    }

    /// What a card has on the stack goes by what it says now. Java asks for the words of the card every time that it
    /// looks up what a parameter means.
    pub(crate) fn reword_stack(&mut self, id: CardId, before: &Arc<CardRules>) {
        let after = Arc::clone(&self.card(id).rules);
        let mut all = Vec::new();
        if let (Some(a), Some(b)) = (&before.spell, &after.spell) {
            pairs(a, b, &mut all);
        }
        before.activated.iter().zip(&after.activated).for_each(|(a, b)| pairs(&a.effect, &b.effect, &mut all));
        before.triggers.iter().zip(&after.triggers).for_each(|(a, b)| pairs(&a.effect, &b.effect, &mut all));
        let about = |i: &StackItem| i.ctx.source.obj.id == id;
        let there = self.card(id).zone == Zone::Stack;
        let snap = there.then(|| self.snap(id));
        for item in self.stack.iter_mut().filter(|i| about(i)) {
            for step in &mut item.steps {
                if let Some((_, new)) = all.iter().find(|(old, _)| Arc::ptr_eq(old, &step.effect)) {
                    step.effect = Arc::clone(new);
                }
            }
            if let Some(snap) = &snap {
                item.ctx.source = Arc::clone(snap);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[(bool, &str, &str)]) -> Words {
        let list: Vec<_> = list
            .iter()
            .map(|(color, old, new)| Reworded { color: *color, old: (*old).to_owned(), new: (*new).to_owned() })
            .collect();
        Words::of(list.iter())
    }

    #[test]
    fn words_begin_where_java_says_so() {
        let w = words(&[(true, "Red", "Blue"), (false, "Forest", "Island")]);
        for (old, new) in [
            ("Creature.nonRed,Creature.Red+YouCtrl", "Creature.nonBlue,Creature.Blue+YouCtrl"),
            ("destroy target red creature", "destroy target blue creature"),
            ("Forests, Forestwalk, Snow-Forest", "Islands, Islandwalk, Snow-Island"),
            ("SacredRed, sacred", "SacredRed, sacred"),
            ("Creature.namedRed Dragon", "Creature.namedRed Dragon"),
            ("nonForest", "nonIsland"),
        ] {
            assert_eq!(w.text(old), new);
        }
    }

    #[test]
    fn a_word_can_change_twice() {
        let w = words(&[(false, "Forest", "Island"), (false, "Island", "Swamp")]);
        assert_eq!(w.text("Forest and Island"), "Swamp and Swamp");
    }

    /// Seed 6106300, game 346.
    #[test]
    fn a_card_is_not_changed_by_a_word_that_it_lost() {
        let w = words(&[(false, "Plains", "Island"), (false, "Plains", "Swamp")]);
        let mut types = vec!["Plains".to_owned()];
        change_types(&w.in_turn, &mut types);
        assert_eq!((w.text("Plains").as_str(), types), ("Swamp", vec!["Island".to_owned()]));
    }
}
