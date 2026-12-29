//! Finds cards by name and translates them for the engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, RwLock};

use rf_cards::compile::{Face, compile};
use rf_cards::db::{CardDb, Entry};
use rf_cards::script::Code;

use crate::lower::{CARD, Missing, lower};
use crate::rules::CardRules;
use crate::words::{Words, carry_over};

/// What is known about names that were looked for, shared by all threads.
type Known<T> = RwLock<HashMap<String, T>>;

thread_local! {
    /// The tokens that this thread is translating, each needed for the one before.
    static TRANSLATING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Forge's cards and tokens. Clones share everything.
#[derive(Clone)]
pub struct Library(Arc<Shelf>);

pub struct Shelf {
    pub cards: CardDb,
    pub tokens: HashMap<String, Entry>,
    types: rf_cards::types::TypeLists,
    lowered: Known<Result<Arc<CardRules>, DeckError>>,
    lowered_tokens: Known<Result<Arc<CardRules>, Missing>>,
    /// What cards and tokens say with some words replaced.
    reworded: Known<Result<Arc<CardRules>, Missing>>,
    creatures: std::sync::OnceLock<Arc<std::collections::BTreeSet<String>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeckError {
    UnknownCard(String),
    /// The engine cannot play this card yet, and why.
    Unsupported(String, Vec<Missing>),
    BadLine(String),
    Empty,
}

impl std::ops::Deref for Library {
    type Target = Shelf;

    fn deref(&self) -> &Shelf {
        &self.0
    }
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Library of {} cards", self.cards.entries.len())
    }
}

impl Library {
    /// Loads everything from Forge's `res` folder.
    pub fn load(res: &Path) -> io::Result<Self> {
        Self::read(res, CardDb::load)
    }

    /// The same with the mistakes that Forge's scripts have: to compare with Forge.
    pub fn load_as_written(res: &Path) -> io::Result<Self> {
        Self::read(res, CardDb::load_as_written)
    }

    fn read(res: &Path, load: fn(&Path, &str) -> io::Result<CardDb>) -> io::Result<Self> {
        let cards = load(res, "cardsfolder")?;
        let tokens = load(res, "tokenscripts")?.entries.into_iter().filter_map(|e| {
            let name = e.path.file_stem()?.to_str()?.to_owned();
            Some((name, e))
        });
        let tokens = tokens.collect();
        Ok(Self::of(cards, tokens))
    }

    pub fn of(cards: CardDb, mut tokens: HashMap<String, Entry>) -> Self {
        let types = cards.types.clone();
        // what every player of Planechase has, which no script of Forge's has
        let (raw, problems) = rf_cards::script::RawCard::parse(crate::planechase::PLANAR_DICE);
        let (card, more) = rf_cards::compile::compile(&raw, &types, |_| None);
        let path = std::path::PathBuf::from("planar_dice.txt");
        let entry = Entry { path, raw, card, problems: [problems, more].concat(), printed: Default::default() };
        tokens.insert("planar_dice".to_owned(), entry);
        Self(Arc::new(Shelf {
            tokens,
            types,
            cards,
            lowered: Known::default(),
            lowered_tokens: Known::default(),
            reworded: Known::default(),
            creatures: std::sync::OnceLock::new(),
        }))
    }
}

impl Shelf {
    /// The names of all faces that fit, whether the engine can play their cards or not. Java:
    /// `CardDb.streamAllFaces`, where the back of a card is as good as its front.
    pub fn names(&self, fits: impl Fn(&Face) -> bool) -> Vec<&str> {
        let faces = self.cards.entries.iter().flat_map(|e| &e.card.faces);
        faces.filter(|(_, f)| fits(f)).map(|(_, f)| f.name.as_str()).collect()
    }

    /// Java: `CardDb.isNonLegendaryCreatureName`.
    pub(crate) fn creature_names(&self) -> Arc<std::collections::BTreeSet<String>> {
        let all = || {
            let legend = |f: &Face| f.types.supertypes.contains(&rf_cards::Supertype::Legendary);
            let names = self.names(|f| f.types.core.contains(&rf_cards::CoreType::Creature) && !legend(f));
            Arc::new(names.into_iter().map(str::to_owned).collect())
        };
        Arc::clone(self.creatures.get_or_init(all))
    }

    /// The names of all cards whose front fits.
    pub fn fronts(&self, fits: impl Fn(&Face) -> bool) -> Vec<&str> {
        let faces = self.cards.entries.iter().filter_map(|e| e.card.face(0));
        faces.filter(|f| fits(f)).map(|f| f.name.as_str()).collect()
    }

    /// The rules of a card, or everything that is missing to play it.
    pub fn rules(&self, entry: &Entry) -> Result<CardRules, Vec<Missing>> {
        // a line that could not be read is not there, so the card would be played without it. Java passes over
        // repeated parameters and lines of a kind it does not know as well
        let lost = entry.problems.iter().filter(|p| !matches!(p.code, Code::DuplicateParam | Code::UnknownLine));
        let lost: Vec<_> = lost.map(|p| format!("script {:?} {}", p.code, p.detail)).collect();
        let lowered = lower(&entry.card, &self.types, &|name| self.token(name));
        if !lost.is_empty() {
            return Err(lost.into_iter().chain(lowered.err().into_iter().flatten()).collect());
        }
        let mut rules = lowered?;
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

    pub(crate) fn types(&self) -> &rf_cards::types::TypeLists {
        &self.types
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

    /// The rules of a token by the name of its script, or of a card that effects make.
    pub fn token(&self, name: &str) -> Result<Arc<CardRules>, Missing> {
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
                let script = if name.starts_with(CARD) { None } else { Some(Arc::from(name)) };
                rules
                    .map(|rules| Arc::new(CardRules { script, ..rules }))
                    .map_err(|m| format!("{kind} with {}", m.join(", ")))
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

    /// Whether changing these words in the script of this card is not what Java makes of it ([`Words::script_as_java`]).
    pub(crate) fn rewording_differs(&self, now: &Arc<CardRules>, words: &Words) -> bool {
        let entry = match &now.script {
            Some(script) => self.tokens.get(&**script),
            None => self.cards.get(&now.name),
        };
        entry.is_some_and(|entry| words.script(&entry.raw) != words.script_as_java(&entry.raw))
    }

    /// What this says once some of its words are others: its script is changed and translated again.
    pub(crate) fn reworded(&self, now: &Arc<CardRules>, words: &Words) -> Result<Arc<CardRules>, Missing> {
        let (entry, plain) = match &now.script {
            Some(script) => (self.tokens.get(&**script), self.token(script)),
            None => (self.cards.get(&now.name), self.find(&now.name).map_err(|e| e.to_string())),
        };
        let (Some(entry), Ok(plain)) = (entry, plain) else { return Err(format!("no script for {}", now.name)) };
        let key = format!("{:?} {words:?}", now.script.as_deref().unwrap_or(&now.name));
        let known = self.reworded.read().ok().and_then(|l| l.get(&key).cloned());
        let new = known.unwrap_or_else(|| {
            let front = |name: &str| self.cards.get(name).and_then(|e| e.raw.raw_face(0)).cloned();
            let (card, _) = compile(&words.script(&entry.raw), &self.types, front);
            let new = lower(&card, &self.types, &|name| self.token(name)).map_err(|m| m.join(", "));
            let new = new.map(|rules| Arc::new(CardRules { script: now.script.clone(), ..rules }));
            if let Ok(mut all) = self.reworded.write() {
                all.insert(key, new.clone());
            }
            new
        })?;
        Ok(Arc::new(carry_over(now, &plain, CardRules::clone(&new), words)))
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
