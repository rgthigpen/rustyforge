//! Finds cards by name and translates them for the engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, RwLock};

use forge_cards::db::{CardDb, Entry};

use crate::lower::{CARD, Missing, lower};
use crate::rules::CardRules;

/// What is known about names that were looked for, shared by all threads.
type Known<T> = RwLock<HashMap<String, T>>;

thread_local! {
    /// The tokens that this thread is translating, each needed for the one before.
    static TRANSLATING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Forge's cards and tokens.
pub struct Library {
    pub cards: CardDb,
    tokens: HashMap<String, Entry>,
    types: forge_cards::types::TypeLists,
    lowered: Known<Result<Arc<CardRules>, DeckError>>,
    lowered_tokens: Known<Result<Arc<CardRules>, Missing>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeckError {
    UnknownCard(String),
    /// The engine cannot play this card yet, and why.
    Unsupported(String, Vec<Missing>),
    BadLine(String),
    Empty,
}

impl Library {
    /// Loads everything from Forge's `res` folder.
    pub fn load(res: &Path) -> io::Result<Self> {
        let cards = CardDb::load(res, "cardsfolder")?;
        let tokens = CardDb::load(res, "tokenscripts")?.entries.into_iter().filter_map(|e| {
            let name = e.path.file_stem()?.to_str()?.to_owned();
            Some((name, e))
        });
        let types = cards.types.clone();
        Ok(Self { tokens: tokens.collect(), types, cards, lowered: Known::default(), lowered_tokens: Known::default() })
    }

    /// The rules of a card, or everything that is missing to play it.
    pub fn rules(&self, entry: &Entry) -> Result<CardRules, Vec<Missing>> {
        let mut rules = lower(&entry.card, &self.types, &|name| self.token(name))?;
        for face in &mut rules.faces {
            Arc::make_mut(face).printed = entry.printed.clone();
        }
        rules.printed = entry.printed.clone();
        // `setARN` and the like only look at common cards, which these are not. Java: `CardRules.isVariant`
        if rules.own_deck().is_some() {
            rules.printed.first = None;
        }
        Ok(rules)
    }

    pub fn find(&self, name: &str) -> Result<Arc<CardRules>, DeckError> {
        if let Some(known) = self.lowered.read().ok().and_then(|l| l.get(name).cloned()) {
            return known;
        }
        let entry = self.cards.get(name).ok_or_else(|| DeckError::UnknownCard(name.to_owned()))?;
        let rules = self.rules(entry).map(Arc::new).map_err(|m| DeckError::Unsupported(name.to_owned(), m));
        if let Ok(mut lowered) = self.lowered.write() {
            lowered.insert(name.to_owned(), rules.clone());
        }
        rules
    }

    fn token(&self, name: &str) -> Result<Arc<CardRules>, Missing> {
        if let Some(known) = self.lowered_tokens.read().ok().and_then(|l| l.get(name).cloned()) {
            return known;
        }
        // a token that makes copies of itself must not recurse forever
        if TRANSLATING.with_borrow(|t| t.iter().any(|t| t == name)) {
            return Err(format!("token {name} refers to itself"));
        }
        TRANSLATING.with_borrow_mut(|t| t.push(name.to_owned()));
        let entry = match name.strip_prefix(CARD) {
            Some(card) => self.cards.get(card),
            None => self.tokens.get(name),
        };
        let result = match entry {
            None => Err(format!("token {name}")),
            Some(entry) => {
                let rules = self.rules(entry);
                let kind = if name.starts_with(CARD) { "made card" } else { "token" };
                rules.map(Arc::new).map_err(|m| format!("{kind} with {}", m.join(", ")))
            }
        };
        // what was translated for another token can have been refused because of that one
        let outermost = TRANSLATING.with_borrow_mut(|t| {
            t.pop();
            t.is_empty()
        });
        if outermost && let Ok(mut lowered) = self.lowered_tokens.write() {
            lowered.insert(name.to_owned(), result.clone());
        }
        result
    }

    /// Reads a deck in Forge's `.dck` format: `4 Lightning Bolt|M10` lines under `[Main]`, and
    /// under `[Attractions]` and `[Contraptions]` for those.
    pub fn deck(&self, text: &str) -> Result<Vec<Arc<CardRules>>, Vec<DeckError>> {
        let (deck, mut errors) = self.sections(text, &["main", "attractions", "contraptions", "stickers"]);
        if deck.is_empty() && errors.is_empty() {
            errors.push(DeckError::Empty);
        }
        if errors.is_empty() { Ok(deck) } else { Err(errors) }
    }

    /// The cards of a deck outside the game, and what is wrong with the others there.
    pub fn sideboard(&self, text: &str) -> (Vec<Arc<CardRules>>, Vec<DeckError>) {
        self.sections(text, &["sideboard"])
    }

    fn sections(&self, text: &str, sections: &[&str]) -> (Vec<Arc<CardRules>>, Vec<DeckError>) {
        let (mut deck, mut errors, mut section) = (Vec::new(), Vec::new(), "main".to_owned());
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_lowercase();
                continue;
            }
            if !sections.contains(&section.as_str()) {
                continue;
            }
            let Some((count, name)) = line.split_once(' ').and_then(|(n, name)| Some((n.parse::<usize>().ok()?, name)))
            else {
                errors.push(DeckError::BadLine(line.to_owned()));
                continue;
            };
            let name = name.split('|').next().unwrap_or(name).trim().trim_end_matches('+');
            match self.find(name) {
                Ok(rules) => deck.extend(std::iter::repeat_n(rules, count)),
                Err(e) => errors.push(e),
            }
        }
        (deck, errors)
    }
}

impl std::fmt::Display for DeckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownCard(name) => write!(f, "no card named {name}"),
            Self::Unsupported(name, missing) => write!(f, "{name} cannot be played yet: {}", missing.join("; ")),
            Self::BadLine(line) => write!(f, "cannot read deck line: {line}"),
            Self::Empty => f.write_str("the deck has no cards under [Main]"),
        }
    }
}
