//! Everything the menus need, loaded once: the cards, Forge's formats, the decks of every source, and what the engine
//! can play. The window asks it for the decks to choose from, what is wrong with them, and the decks of a game.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use rf_cards::CoreType;
use rf_engine::Library;
use rf_engine::rng::JavaRandom;
use serde_json::{Map, Value, json};

use crate::cards::Cards;
use crate::deckgen::{self, Brackets, Leading, Matrix, Pool};
use crate::decks::{self, Deck, Folders, Source};
use crate::formats::{self, Format, Formats, Kind};
use crate::printings::Printings;
use crate::search::Index;
use crate::setup::{AIS, Seat, Setup};

/// A deck file that was read.
#[derive(Clone, Debug)]
pub struct Known {
    pub source: Source,
    pub path: String,
    pub deck: Deck,
    /// The format it is filed under (`builder::format_of`).
    pub format: String,
}

impl Known {
    pub fn id(&self) -> String {
        format!("{}:{}", self.source.key(), self.path)
    }
}

pub struct World {
    pub library: Library,
    pub cards: Cards,
    pub formats: Formats,
    pub folders: Folders,
    pub decks: RwLock<Vec<Known>>,
    pub brackets: Brackets,
    /// The names of the cards the engine can play, worked out once in the background.
    playable: OnceLock<HashSet<String>>,
    matrix: OnceLock<Matrix>,
    /// The puzzles that can be played, read the first time they are asked for.
    puzzles: OnceLock<Vec<crate::puzzles::Group>>,
    /// Every printing, by Forge's editions.
    pub printings: Arc<Printings>,
    /// The card search, built the first time it is needed.
    index: OnceLock<Index>,
    /// From the settings: Forge's own decks are listed, and decks that are not legal may be played.
    forge_decks: AtomicBool,
    illegal_play: AtomicBool,
    /// What is compared with the other side of an online game (`crate::stamp`).
    version: OnceLock<String>,
}

/// The formats that the setup table names; the others are under "more…".
pub const FORMATS: [&str; 7] = ["Standard", "Pioneer", "Modern", "Legacy", "Vintage", "Pauper", "Historic"];

impl World {
    pub fn load(res: &std::path::Path) -> Result<Self, String> {
        let library = Library::load(res).map_err(|e| format!("{}: {e}", res.display()))?;
        let cards = Cards::new(&library.cards, res);
        let world = Self {
            cards,
            formats: Formats::load(res),
            folders: Folders::new(res),
            decks: RwLock::new(Vec::new()),
            brackets: Brackets::load(res),
            library,
            playable: OnceLock::new(),
            matrix: OnceLock::new(),
            puzzles: OnceLock::new(),
            printings: Arc::new(Printings::load(res)),
            index: OnceLock::new(),
            forge_decks: AtomicBool::new(true),
            illegal_play: AtomicBool::new(false),
            version: OnceLock::new(),
        };
        world.read_decks();
        Ok(world)
    }

    /// The version, the build and the cards, as two programs compare them before they play each other. Slow the first
    /// time: it reads the card files.
    pub fn version(&self) -> String {
        self.version.get_or_init(|| crate::stamp::version(&self.folders.res)).clone()
    }

    /// Takes what the settings say about decks and printings.
    pub fn apply(&self, settings: &crate::setup::Settings) {
        self.forge_decks.store(settings.forge_decks, Ordering::SeqCst);
        self.illegal_play.store(settings.illegal_play, Ordering::SeqCst);
        self.printings.set_rule(settings.rule());
    }

    /// Whether Forge's own decks are listed.
    pub fn forge_listed(&self) -> bool {
        self.forge_decks.load(Ordering::SeqCst)
    }

    /// Reads every deck file again.
    pub fn read_decks(&self) {
        let mut all = Vec::new();
        for source in Source::ALL {
            for path in self.folders.files(source) {
                if let Ok(deck) = self.folders.read(source, &path) {
                    let id = format!("{}:{path}", source.key());
                    let format = crate::builder::format_of(&deck, &id, &self.cards, &self.formats);
                    all.push(Known { source, path, deck, format });
                }
            }
        }
        if let Ok(mut decks) = self.decks.write() {
            *decks = all;
        }
    }

    /// The names of what the engine can play. Slow the first time.
    pub fn playable(&self) -> &HashSet<String> {
        self.playable.get_or_init(|| {
            self.cards
                .all
                .iter()
                .filter(|c| self.library.find(&c.name).is_ok())
                .map(|c| c.name.to_lowercase())
                .collect()
        })
    }

    /// The name of a card that can be played, drawn at random: for the picture of a computer player.
    pub fn random_card(&self) -> String {
        let mut raw = [0u8; 8];
        let _ = getrandom::fill(&mut raw);
        let items: Vec<&str> =
            self.index().items.iter().filter(|i| i.playable && !i.basic).map(|i| i.name.as_str()).collect();
        if items.is_empty() { String::new() } else { items[u64::from_le_bytes(raw) as usize % items.len()].to_owned() }
    }

    /// The card search. Slow the first time: it needs what the engine can play.
    pub fn index(&self) -> &Index {
        self.index.get_or_init(|| {
            let playable = |name: &str| self.can_play(name);
            let gamechanger = |name: &str| self.brackets.gamechanger(&name.to_lowercase());
            Index::build(
                &self.library.cards,
                &self.cards,
                Arc::clone(&self.printings),
                &self.formats,
                &playable,
                &gamechanger,
            )
        })
    }

    pub fn can_play(&self, name: &str) -> bool {
        self.playable().contains(&name.to_lowercase())
    }

    /// Forge's puzzles that can be played, in their groups. Slow the first time.
    pub fn puzzles(&self) -> &[crate::puzzles::Group] {
        self.puzzles.get_or_init(|| crate::puzzles::read(self))
    }

    /// Card relations for the card-based commander decks, counted from the Commander decks there are.
    pub fn matrix(&self) -> &Matrix {
        self.matrix.get_or_init(|| {
            let decks = self.decks.read().map(|d| d.clone()).unwrap_or_default();
            let commander = decks.iter().filter(|k| !k.deck.commander.is_empty()).map(|k| &k.deck);
            deckgen::matrix(commander, &self.cards, &self.formats, Kind::Commander)
        })
    }

    pub fn format(&self, name: &str) -> Option<&Format> {
        (name != "Any").then(|| self.formats.get(name)).flatten()
    }

    /// What the setup table offers: the kinds of game, the formats, the computer players and every deck.
    pub fn catalog(&self) -> Value {
        let kinds: Vec<Value> = Kind::ALL
            .iter()
            .map(|k| json!({ "key": k.key(), "name": k.name(), "commander": k.commander(), "opponents": k.opponents().1 }))
            .collect();
        let constructed = self.formats.constructed();
        let main: Vec<&str> = FORMATS.iter().copied().filter(|n| constructed.iter().any(|f| f.name == *n)).collect();
        let more: Vec<&str> = constructed.iter().map(|f| f.name.as_str()).filter(|n| !FORMATS.contains(n)).collect();
        let decks = self.decks.read().map(|d| d.clone()).unwrap_or_default();
        let list: Vec<Value> = decks
            .iter()
            .filter(|k| self.forge_listed() || k.source != Source::ForgeUser)
            .map(|k| {
                let mut v = decks::summary(k.source, &k.path, &k.deck, &self.cards);
                v["format"] = json!(k.format);
                v
            })
            .collect();
        json!({ "kinds": kinds, "formats": { "main": main, "more": more }, "ais": AIS, "decks": list, "planes": self.planes() })
    }

    /// Every plane and phenomenon the engine can play, by name, for the picker of a planar deck.
    pub fn planes(&self) -> Vec<Value> {
        let mut all: Vec<(&str, bool)> = self
            .cards
            .all
            .iter()
            .filter(|c| c.is(CoreType::Plane) || c.is(CoreType::Phenomenon))
            .filter(|c| self.library.find(&c.name).is_ok())
            .map(|c| (c.name.as_str(), c.is(CoreType::Phenomenon)))
            .collect();
        all.sort_unstable();
        all.into_iter()
            .map(|(name, phenomenon)| {
                json!({ "name": name, "kind": if phenomenon { "phenomenon" } else { "plane" }, "img": format!("c|{name}|") })
            })
            .collect()
    }

    /// What is wrong with each deck for this game, by id: a few words, and Forge's whole reason. Decks with cards the
    /// engine cannot play yet are named too.
    pub fn problems(&self, kind: Kind, format: &str) -> Value {
        let format = self.format(format);
        let decks = self.decks.read().map(|d| d.clone()).unwrap_or_default();
        let mut out = Map::new();
        for k in &decks {
            // a deck for the other sort of game is not listed at all
            if k.deck.commander.is_empty() == kind.commander() {
                continue;
            }
            if let Some((short, long)) = self.problem(kind, format, &k.deck) {
                out.insert(k.id(), json!([short, long]));
            }
        }
        Value::Object(out)
    }

    /// What is wrong with one deck for this game. With "may play" for decks that are not legal, only what the engine
    /// cannot play is wrong.
    pub fn problem(&self, kind: Kind, format: Option<&Format>, deck: &Deck) -> Option<(String, String)> {
        if !self.illegal_play.load(Ordering::SeqCst)
            && let Some(p) = formats::check(kind, format, deck, &self.cards, &self.formats)
        {
            return Some(p);
        }
        let missing: Vec<&str> =
            deck.all().chain(&deck.extra).filter(|l| !self.can_play(&l.name)).map(|l| l.name.as_str()).collect();
        (!missing.is_empty())
            .then(|| ("Can't be played yet".to_owned(), format!("the engine can't play {}", missing.join(", "))))
    }

    /// Whether the settings let decks be played that are not legal.
    pub fn illegal_play(&self) -> bool {
        self.illegal_play.load(Ordering::SeqCst)
    }

    /// Whether a deck keeps to every rule of this kind of game: its size, its copies and colours, and that each of its
    /// cards is allowed and can be played. Stricter than `problem`, which like Forge does not look for the banned cards
    /// of a chosen Commander deck.
    pub fn legal(&self, kind: Kind, format: Option<&Format>, deck: &Deck) -> bool {
        let rules = kind.rules();
        formats::check(kind, format, deck, &self.cards, &self.formats).is_none()
            && deck.all().all(|l| {
                self.can_play(&l.name)
                    && self.cards.get(&l.name).is_some_and(|c| match format.filter(|_| !kind.commander()) {
                        Some(f) => f.allows(&self.cards, &c.name),
                        None => rules.legal_card(c, &self.cards, &self.formats),
                    })
            })
    }

    /// A deck by its id, or a new random one, which is always legal.
    pub fn deck(&self, setup: &Setup, seat: &Seat, for_ai: bool, rng: &JavaRandom) -> Result<Deck, String> {
        let kind = setup.kind();
        if let Some(how) = seat.deck.strip_prefix("random:") {
            let format = self.format(&setup.format);
            // what the generators make is legal but for rare cases (points, a colour rule of a commander): try again
            return (0..20)
                .filter_map(|_| self.random_deck(kind, format, how, seat.bracket, for_ai, rng))
                .find(|d| self.legal(kind, format, d))
                .ok_or_else(|| "No legal random deck could be made".to_owned());
        }
        let (source, path) = seat.deck.split_once(':').ok_or("Choose a deck first.")?;
        let source = Source::from_key(source).ok_or("Choose a deck first.")?;
        self.folders.read(source, path)
    }

    fn random_deck(
        &self,
        kind: Kind,
        format: Option<&Format>,
        how: &str,
        bracket: u8,
        for_ai: bool,
        rng: &JavaRandom,
    ) -> Option<Deck> {
        let playable = |name: &str| self.can_play(name);
        let pool = Pool { cards: &self.cards, formats: &self.formats, playable: &playable, for_ai };
        if !kind.commander() {
            return Some(deckgen::color_deck(&pool, format, rng));
        }
        let empty = Matrix::new();
        let (how, matrix) =
            if how == "cardbased" { (Leading::CardBased, self.matrix()) } else { (Leading::Random, &empty) };
        deckgen::commander_deck(&pool, kind, how, matrix, &self.brackets, bracket, rng)
    }
}

/// Loaded once, by whoever asks first; the others wait for it.
pub fn shared(cell: &OnceLock<Result<Arc<World>, String>>, res: &std::path::Path) -> Result<Arc<World>, String> {
    cell.get_or_init(|| World::load(res).map(Arc::new)).clone()
}

/// The folder with the cards and what goes with them: the one `FORGE_RES` names, else the one that ships with the app
/// (`bundled`), if it holds the packed cards, else the Forge checkout next to this one. `None` if there is none.
pub fn find_res(
    from_env: Option<PathBuf>,
    bundled: Option<PathBuf>,
    checkout: PathBuf,
    has: impl Fn(&std::path::Path) -> bool,
) -> Option<PathBuf> {
    from_env
        .or_else(|| bundled.filter(|b| has(&b.join("cardsfolder.pack"))))
        .or_else(|| Some(checkout).filter(|c| has(&c.join("cardsfolder"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_are_found_where_they_should_be() {
        let there =
            |p: &std::path::Path| p.ends_with("bundle/res/cardsfolder.pack") || p.ends_with("forge/cardsfolder");
        let (env, bundle, forge) = (PathBuf::from("/env"), PathBuf::from("/bundle/res"), PathBuf::from("/forge"));
        let find = |e: Option<&PathBuf>, b: Option<&PathBuf>| find_res(e.cloned(), b.cloned(), forge.clone(), there);
        // what the player says goes first, even if nothing is there
        assert_eq!(find(Some(&env), Some(&bundle)), Some(env.clone()));
        // the packed cards of the app, but only if they are there
        let bundle = PathBuf::from("/x/bundle/res");
        assert_eq!(find(None, Some(&bundle)), Some(bundle.clone()));
        // otherwise the checkout
        assert_eq!(find(None, Some(&PathBuf::from("/x/other/res"))), Some(forge.clone()));
        assert_eq!(find(None, None), Some(forge.clone()));
        assert_eq!(find_res(None, None, PathBuf::from("/nowhere"), there), None);
    }
}
