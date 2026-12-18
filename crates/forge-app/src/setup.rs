//! A game as the setup table describes it: what kind, in which format, who sits where with which deck; the
//! settings; and making the game itself from them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_engine::commander::Variant;
use forge_engine::rules::CardRules;
use forge_engine::{Game, Library};
use serde::{Deserialize, Serialize};

use crate::cards::Cards;
use crate::decks::{Deck, Line};
use crate::formats::Kind;

/// The computer players there are. Only the engine's simple player for now; the setting is kept so that the real
/// AI and its profiles can be chosen here later.
pub const AIS: [&str; 1] = ["Simple"];

/// The decks that are made when the game starts: `random:colors`, `random:commander` and `random:cardbased`.
pub const RANDOM: [&str; 3] = ["random:colors", "random:commander", "random:cardbased"];

/// One seat at the table.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Seat {
    pub name: String,
    /// Empty seats are left out of the game.
    pub seated: bool,
    pub ai: String,
    /// `source:path` of a deck file, or one of [`RANDOM`].
    pub deck: String,
    /// The highest Commander bracket of a random commander deck.
    pub bracket: u8,
}

impl Default for Seat {
    fn default() -> Self {
        Self { name: String::new(), seated: true, ai: AIS[0].to_owned(), deck: String::new(), bracket: 5 }
    }
}

/// The whole setup.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Setup {
    pub kind: String,
    /// `Any`, or the name of one of Forge's formats; only for constructed games.
    pub format: String,
    /// One, three or five games.
    pub games: u8,
    pub you: Seat,
    /// The opponents' seats, across the table: one, or three for the games with more players.
    pub seats: Vec<Seat>,
}

pub const NAMES: [&str; 3] = ["Ada", "Ben", "Cleo"];

impl Default for Setup {
    fn default() -> Self {
        let seat = |name: &str, deck: &str| Seat { name: name.into(), deck: deck.into(), ..Seat::default() };
        Self {
            kind: Kind::Duel.key().into(),
            format: "Any".into(),
            games: 1,
            you: seat("", "random:colors"),
            seats: NAMES.iter().map(|n| seat(n, "random:colors")).collect(),
        }
    }
}

impl Setup {
    pub fn kind(&self) -> Kind {
        Kind::from_key(&self.kind).unwrap_or(Kind::Duel)
    }

    /// The opponents who play: the first seat only for games of two, else every seated one.
    pub fn opponents(&self) -> Vec<&Seat> {
        let (_, most) = self.kind().opponents();
        self.seats.iter().take(most).filter(|s| s.seated).collect()
    }
}

/// What the player can set.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    /// Card pictures are downloaded from Scryfall when they are first shown.
    pub pictures: bool,
    /// The folder the save and open windows were last used in.
    pub folder: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { name: "You".into(), pictures: true, folder: String::new() }
    }
}

/// Reads one of RustyForge's own files, or the default if there is none or it can't be read.
pub fn load<T: for<'a> Deserialize<'a> + Default>(file: &Path) -> T {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save<T: Serialize>(file: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    let part = file.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, file))
        .map_err(|e| format!("{}: {e}", file.display()))
}

pub fn settings_file() -> PathBuf {
    crate::decks::app_dir().join("settings.json")
}

pub fn setup_file() -> PathBuf {
    crate::decks::app_dir().join("last-setup.json")
}

/// The engine's variant for a kind of game, `None` without commanders.
pub fn variant(kind: Kind) -> Option<Variant> {
    Some(match kind {
        Kind::Duel | Kind::FreeForAll => return None,
        Kind::Commander => Variant::Commander,
        Kind::Brawl => Variant::Brawl,
        Kind::Oathbreaker => Variant::Oathbreaker,
        Kind::TinyLeaders => Variant::TinyLeaders,
        Kind::DuelCommander => Variant::DuelCommander,
    })
}

type Rules = Vec<Arc<CardRules>>;

fn rules_of(library: &Library, lines: &[Line]) -> Result<Rules, String> {
    let mut out = Vec::new();
    for l in lines {
        let rules = library.find(&l.name).map_err(|e| e.to_string())?;
        out.extend(std::iter::repeat_n(rules, l.count));
    }
    Ok(out)
}

/// A deck's cards for the engine: the main deck (with attractions and the like), those outside the game, and the
/// commanders, the oathbreaker before its signature spell.
pub fn engine_cards(library: &Library, deck: &Deck, cards: &Cards) -> Result<(Rules, Rules, Rules), String> {
    let main: Vec<Line> = deck.main.iter().chain(&deck.extra).cloned().collect();
    let mut leaders = deck.commander.clone();
    leaders.sort_by_key(|l| cards.get(&l.name).is_some_and(|c| c.can_be_signature_spell()));
    Ok((rules_of(library, &main)?, rules_of(library, &deck.sideboard)?, rules_of(library, &leaders)?))
}

/// Makes a game of these players and decks, the window's player first.
pub fn game(
    library: &Library,
    kind: Kind,
    players: Vec<(String, Deck)>,
    cards: &Cards,
    seed: i64,
    log: bool,
) -> Result<Game, String> {
    let mut built = Vec::new();
    for (name, deck) in &players {
        let (main, side, leaders) = engine_cards(library, deck, cards).map_err(|e| format!("{}: {e}", deck.name))?;
        if main.is_empty() {
            return Err(format!("{} has no cards", deck.name));
        }
        built.push((name.clone(), main, side, leaders));
    }
    let decks = built.iter().map(|(n, m, _, _)| (n.clone(), m.clone())).collect();
    let mut game = Game::new(library.clone(), decks, seed, log);
    if let Some(v) = variant(kind) {
        game.variant = v;
    }
    let ids: Vec<_> = game.player_ids().collect();
    for (p, (_, _, side, leaders)) in ids.into_iter().zip(built) {
        game.add_sideboard(p, side);
        if kind.commander() {
            game.add_commanders(p, leaders);
        }
    }
    Ok(game)
}
