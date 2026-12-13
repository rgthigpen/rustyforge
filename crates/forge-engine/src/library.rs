//! Finds cards by name and translates them for the engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::Arc;

use forge_cards::db::{CardDb, Entry};

use crate::lower::{CARD, Missing, lower};
use crate::rules::CardRules;

/// Forge's cards and tokens.
pub struct Library {
    pub cards: CardDb,
    tokens: HashMap<String, Entry>,
    types: forge_cards::types::TypeLists,
    lowered_tokens: RefCell<HashMap<String, Result<Arc<CardRules>, Missing>>>,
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
        Ok(Self { tokens: tokens.collect(), types, cards, lowered_tokens: RefCell::default() })
    }

    /// The rules of a card, or everything that is missing to play it.
    pub fn rules(&self, entry: &Entry) -> Result<CardRules, Vec<Missing>> {
        lower(&entry.card, &self.types, &|name| self.token(name))
    }

    pub fn find(&self, name: &str) -> Result<Arc<CardRules>, DeckError> {
        let entry = self.cards.get(name).ok_or_else(|| DeckError::UnknownCard(name.to_owned()))?;
        self.rules(entry).map(Arc::new).map_err(|m| DeckError::Unsupported(name.to_owned(), m))
    }

    fn token(&self, name: &str) -> Result<Arc<CardRules>, Missing> {
        if let Some(known) = self.lowered_tokens.borrow().get(name) {
            return known.clone();
        }
        // a token that makes copies of itself must not recurse forever
        self.lowered_tokens.borrow_mut().insert(name.to_owned(), Err(format!("token {name} refers to itself")));
        let entry = match name.strip_prefix(CARD) {
            Some(card) => self.cards.get(card),
            None => self.tokens.get(name),
        };
        let result = match entry {
            None => Err(format!("token {name}")),
            Some(entry) => {
                let rules = lower(&entry.card, &self.types, &|name| self.token(name));
                let kind = if name.starts_with(CARD) { "made card" } else { "token" };
                rules.map(Arc::new).map_err(|m| format!("{kind} with {}", m.join(", ")))
            }
        };
        self.lowered_tokens.borrow_mut().insert(name.to_owned(), result.clone());
        result
    }

    /// Reads a deck in Forge's `.dck` format: `4 Lightning Bolt|M10` lines under `[Main]`, and
    /// under `[Attractions]` and `[Contraptions]` for those.
    pub fn deck(&self, text: &str) -> Result<Vec<Arc<CardRules>>, Vec<DeckError>> {
        let (mut deck, mut errors, mut section) = (Vec::new(), Vec::new(), "main".to_owned());
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_lowercase();
                continue;
            }
            if !matches!(section.as_str(), "main" | "attractions" | "contraptions" | "stickers") {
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
        if deck.is_empty() && errors.is_empty() {
            errors.push(DeckError::Empty);
        }
        if errors.is_empty() { Ok(deck) } else { Err(errors) }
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
