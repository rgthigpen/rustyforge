//! Which building blocks of rules have done something.
//!
//! Something can be read from a script and then never be looked at where Forge does, such as a permission to
//! play a card that only counts on permanents. Such a card counts as playable and does nothing. While recorded
//! games are replayed this collects what had an effect, so that the rest can be gone through
//! (`forge proven`). It does nothing unless it is turned on.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Debug;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::rules::Trigger;

static ON: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Whole static abilities and replacement effects that did something, by what they are made of.
static WHOLE: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());
/// Triggers that did, by the card they were on, the kind of event and their text.
static FIRED: Mutex<BTreeSet<(String, &str, String)>> = Mutex::new(BTreeSet::new());
/// For how many turns a card was on the battlefield, in all games together.
static THERE: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// What this thread has written down already, by where it is.
    static KNOWN: RefCell<HashSet<usize>> = RefCell::default();
    static WRITTEN: RefCell<HashSet<String>> = RefCell::default();
    /// Cards that were counted in this turn.
    static COUNTED: RefCell<(u32, HashSet<String>)> = RefCell::default();
}

/// Collects from now on.
pub fn start() {
    ON.store(true, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The blocks that did something so far, as [`blocks`] names them.
pub fn all() -> BTreeSet<String> {
    SEEN.lock().map(|seen| seen.clone()).unwrap_or_default()
}

/// Another game starts, whose rules may lie where those of the last one were.
pub fn next_game() {
    KNOWN.with_borrow_mut(HashSet::clear);
    COUNTED.take();
}

/// This part of a card's rules has just had an effect. Filters and amounts inside say so themselves, because
/// one that never fits can be in an effect that does happen.
pub(crate) fn worked<T: Debug + ?Sized>(what: &T) {
    note(what, |out| {
        let mut all = BTreeSet::new();
        let text = format!("{what:?}");
        if let Ok(mut whole) = WHOLE.lock() {
            whole.insert(hash(&text));
        }
        blocks(&text, &mut all);
        out.extend(all.into_iter().filter(|b| !speaks_for_itself(b)));
    });
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Whether exactly this, on whatever card, was given to [`worked`].
pub fn has_worked<T: Debug + ?Sized>(what: &T) -> bool {
    WHOLE.lock().is_ok_and(|whole| whole.contains(&hash(&format!("{what:?}"))))
}

/// A trigger of a card with this name has triggered.
pub(crate) fn fired(card: &str, trigger: &Trigger) {
    if ON.load(Ordering::Relaxed)
        && let Ok(mut fired) = FIRED.lock()
    {
        fired.insert((card.to_owned(), trigger.event.mode(), trigger.text.clone()));
    }
}

pub fn has_fired(card: &str, trigger: &Trigger) -> bool {
    FIRED.lock().is_ok_and(|f| f.contains(&(card.to_owned(), trigger.event.mode(), trigger.text.clone())))
}

/// These cards are on the battlefield in this turn.
pub fn there<'a>(turn: u32, cards: impl Iterator<Item = &'a str>) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    COUNTED.with_borrow_mut(|(last, known)| {
        if std::mem::replace(last, turn) != turn {
            known.clear();
        }
        for card in cards {
            if known.insert(card.to_owned())
                && let Ok(mut all) = THERE.lock()
            {
                *all.entry(card.to_owned()).or_default() += 1;
            }
        }
    });
}

/// For how many turns each card was there.
pub fn turns_there() -> BTreeMap<String, u32> {
    THERE.lock().map(|all| all.clone()).unwrap_or_default()
}

/// Some card or player was like this.
pub(crate) fn held<T: Debug>(what: &T) {
    note(what, |out| out.extend([format!("{PROP}{}", name(what))]));
}

/// This came to more than nothing.
pub(crate) fn counted<T: Debug>(what: &T) {
    note(what, |out| out.extend([format!("{COUNT}{}", name(what))]));
}

const PROP: &str = "Alternative.props=";
const COUNT: &str = "Count=";

/// Whether something is written down when this does anything. What a card simply is has no such moment.
pub fn is_noted(block: &str) -> bool {
    const SILENT: [&str; 10] = [
        "Activated",
        "AltCast",
        "CardRules",
        "Casting",
        "Cost",
        "During",
        "MayPlay",
        "PaysWith",
        "Trigger",
        "TypeLine",
    ];
    !SILENT.iter().any(|s| block.strip_prefix(s).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '='])))
}

fn speaks_for_itself(block: &str) -> bool {
    block.starts_with(PROP) || block.starts_with(COUNT)
}

fn name<T: Debug>(what: &T) -> String {
    format!("{what:?}").chars().take_while(|c| c.is_alphanumeric()).collect()
}

fn note<T: ?Sized>(what: &T, add: impl FnOnce(&mut BTreeSet<String>)) {
    if ON.load(Ordering::Relaxed) {
        let at = std::ptr::from_ref(what).cast::<()>() as usize;
        if KNOWN.with_borrow_mut(|known| known.insert(at)) {
            // other threads only wait for what is new
            let mut new = BTreeSet::new();
            add(&mut new);
            WRITTEN.with_borrow_mut(|written| new.retain(|b| written.insert(b.clone())));
            if !new.is_empty()
                && let Ok(mut seen) = SEEN.lock()
            {
                seen.extend(new);
            }
        }
    }
}

/// Splits the debug text of rules into the names of what they are made of: `Pump.duration=Permanent` for a
/// choice without more to it, and `Pump.power` for any other field that is not empty.
pub fn blocks(text: &str, out: &mut BTreeSet<String>) {
    Parser { text, at: 0, out }.value("", "");
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    out: &'a mut BTreeSet<String>,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn eat(&mut self, what: char) -> bool {
        self.at += self.rest().len() - self.rest().trim_start().len();
        let there = self.rest().starts_with(what);
        self.at += if there { what.len_utf8() } else { 0 };
        there
    }

    fn word(&mut self) -> &'a str {
        self.eat(' ');
        let rest = self.rest();
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        self.at += end;
        &rest[..end]
    }

    fn string(&mut self) {
        let mut escaped = false;
        for (i, c) in self.rest().char_indices().skip(1) {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => {
                    self.at += i + 1;
                    return;
                }
                _ => {}
            }
        }
        self.at = self.text.len();
    }

    /// Reads one value, which is in this field of that. True if there was anything to it.
    fn value(&mut self, of: &str, field: &str) -> bool {
        self.eat(' ');
        let place = |out: &mut BTreeSet<String>, choice: &str| {
            if !of.is_empty() {
                let dot = if field.is_empty() { "" } else { "." };
                let is = if choice.is_empty() { "" } else { "=" };
                out.insert(format!("{of}{dot}{field}{is}{choice}"));
            }
        };
        let Some(next) = self.rest().chars().next() else { return false };
        match next {
            '"' => {
                self.string();
                false
            }
            '[' | '{' | '(' => {
                self.at += 1;
                let mut any = false;
                while !self.rest().is_empty() && !self.eat(']') && !self.eat('}') && !self.eat(')') {
                    let before = self.at;
                    any |= self.value(of, field);
                    self.eat(',');
                    self.eat(':');
                    if self.at == before {
                        self.at += self.rest().chars().next().map_or(0, char::len_utf8);
                    }
                }
                any
            }
            c if c.is_alphabetic() => {
                let name = self.word().to_owned();
                if self.rest().starts_with(" { ") || self.rest().starts_with(" {") {
                    self.eat('{');
                    while !self.rest().is_empty() && !self.eat('}') {
                        let before = self.at;
                        let inner = self.word().to_owned();
                        self.eat(':');
                        if self.value(&name, &inner) {
                            self.out.insert(format!("{name}.{inner}"));
                        }
                        self.eat(',');
                        if self.at == before {
                            self.at += self.rest().chars().next().map_or(0, char::len_utf8);
                        }
                    }
                    self.out.insert(name);
                    return true;
                }
                if self.rest().starts_with('(') {
                    // wrappers say nothing themselves
                    let (inner, part) =
                        if name == "Some" { (of.to_owned(), field.to_owned()) } else { (name.clone(), String::new()) };
                    self.at += 1;
                    while !self.rest().is_empty() && !self.eat(')') {
                        let before = self.at;
                        self.value(&inner, &part);
                        self.eat(',');
                        if self.at == before {
                            self.at += self.rest().chars().next().map_or(0, char::len_utf8);
                        }
                    }
                    if name != "Some" {
                        place(self.out, &name);
                    }
                    return true;
                }
                if matches!(name.as_str(), "None" | "false") {
                    return false;
                }
                if name != "true" {
                    place(self.out, &name);
                }
                true
            }
            '-' | '0'..='9' => {
                let rest = self.rest();
                let end =
                    rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.')).unwrap_or(rest.len());
                self.at += end.max(1);
                rest[..end] != *"0"
            }
            c => {
                self.at += c.len_utf8();
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_split_into_blocks() {
        let mut out = BTreeSet::new();
        blocks(
            "Pump { what: Source, power: Fixed(2), toughness: Fixed(0), text: \"a { b\", until: Some(EndOfTurn), zones: [Command, Hand], ask: false }",
            &mut out,
        );
        let wanted = [
            "Fixed",
            "Pump",
            "Pump.power",
            "Pump.power=Fixed",
            "Pump.toughness",
            "Pump.toughness=Fixed",
            "Pump.until",
            "Pump.until=EndOfTurn",
            "Pump.what",
            "Pump.what=Source",
            "Pump.zones",
            "Pump.zones=Command",
            "Pump.zones=Hand",
        ];
        let wanted: BTreeSet<_> = wanted.into_iter().filter(|w| *w != "Fixed").map(str::to_owned).collect();
        assert_eq!(out, wanted);
    }
}
