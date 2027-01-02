//! A game as the setup table describes it: what kind, in which format, who sits where with which deck; the
//! settings; and making the game itself from them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rf_engine::commander::Variant;
use rf_engine::rng::JavaRandom;
use rf_engine::rules::CardRules;
use rf_engine::{Game, Library};
use serde::{Deserialize, Serialize};

use crate::cards::Cards;
use crate::decks::{Deck, Line};
use crate::formats::Kind;

/// The computer players there are: the AI of `rf-ai`, and the engine's simple player (which does little).
pub const AIS: [&str; 2] = ["Default", "Simple"];

/// The decks that are made when the game starts: `random:colors`, `random:commander` and `random:cardbased`.
pub const RANDOM: [&str; 3] = ["random:colors", "random:commander", "random:cardbased"];

/// How a game of Planechase is played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Planechase {
    /// An ordinary game: nothing planeswalks (CR 701.31a).
    #[default]
    Off,
    /// Everybody has a planar deck of their own (CR 901.3).
    Own,
    /// One planar deck for the table (CR 901.15).
    Communal,
}

impl From<bool> for Planechase {
    fn from(on: bool) -> Self {
        if on { Self::Own } else { Self::Off }
    }
}

impl Planechase {
    pub fn new(on: bool, communal: bool) -> Self {
        match (on, communal) {
            (false, _) => Self::Off,
            (true, false) => Self::Own,
            (true, true) => Self::Communal,
        }
    }

    pub fn on(self) -> bool {
        self != Self::Off
    }
}

/// Which planes a seat plays Planechase with.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Planes {
    /// `random` (or nothing), `deck` (what its file has under `[Planes]`) or `picked` (the names in `picked`).
    pub from: String,
    pub picked: Vec<String>,
}

impl Planes {
    /// Puts the planar deck this seat chose into the deck, where the game takes it from: nothing there means one made at
    /// random. A deck that has planes in its file keeps them only if the seat says so.
    pub fn apply(&self, deck: &mut Deck) {
        match self.from.as_str() {
            "deck" => {}
            "picked" if !self.picked.is_empty() => deck.planes = self.picked.iter().map(|n| Line::new(1, n)).collect(),
            _ => deck.planes.clear(),
        }
    }
}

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
    /// The card whose art is a computer's picture; chosen when it first sits down.
    pub avatar: String,
    /// The planes of its planar deck, in a game of Planechase.
    pub planes: Planes,
}

impl Default for Seat {
    fn default() -> Self {
        Self {
            name: String::new(),
            seated: true,
            ai: AIS[0].to_owned(),
            deck: String::new(),
            bracket: 5,
            avatar: String::new(),
            planes: Planes::default(),
        }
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
    /// A game of Planechase: everybody has a planar deck.
    pub planechase: bool,
    /// With Planechase: one planar deck for the whole table.
    pub communal: bool,
    /// Everybody may look up every deck. It counts only while Claude sits at the table (`claude::NAME`).
    pub open_lists: bool,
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
            planechase: false,
            communal: false,
            open_lists: false,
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

/// The twelve steps of a turn that a stop can be set at, in turn order. Forge's `PhaseType` has them all
/// (`ForgePreferences` `PHASE_HUMAN_*` and `PHASE_AI_*`).
pub const STEPS: usize = 12;

/// One set of stops: for each of the twelve steps, whether priority is asked for there.
pub type StopSet = [bool; STEPS];

/// Forge's defaults for the player's own turns: Main 1, Declare blockers, Main 2.
pub const YOURS: StopSet = [false, false, true, false, false, true, false, false, false, true, false, false];
/// Forge's defaults for the turns of the opponents: Beginning of combat, Declare attackers, Declare blockers, End step.
pub const THEIRS: StopSet = [false, false, false, true, true, true, false, false, false, false, true, false];

/// What the player can set. Every choice applies as soon as it is made, and is stored here; an old file that lacks
/// some of them is read with the defaults for those.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    /// Card pictures are downloaded from Scryfall when they are first shown.
    pub pictures: bool,
    /// A newer version of RustyForge is looked for at the start and downloaded in the background.
    pub auto_update: bool,
    /// The folder the save and open windows were last used in.
    pub folder: String,
    /// The skin, by its name.
    pub skin: String,
    /// The delay between what the computer players do: `at once`, `quick` or `slow`.
    pub pace: String,
    /// The AI plans its next turn while the others play (and never makes anybody wait for it).
    pub planning: bool,
    /// Where the player's own decks are kept; empty for RustyForge's own folder.
    pub decks_folder: String,
    /// Forge's own decks are listed (they are only read).
    pub forge_decks: bool,
    /// A deck that is not legal for the game may be played.
    pub illegal_play: bool,
    /// The printing a card is given when none was chosen: `newest` or `original`.
    pub printing: String,
    /// `main` for sets sold in boxes, `any` for any set.
    pub from: String,
    pub language: String,
    /// The name of the card whose art is the player's picture; empty for none.
    pub avatar: String,
    /// The stops for the player's own turns and for the turns of the opponents, at the start of every game.
    pub stops_yours: StopSet,
    pub stops_theirs: StopSet,
    /// Priority is asked for even when the only thing to do is to tap lands for mana.
    pub mana_stop: bool,
    /// How long to wait before priority is passed without asking, in milliseconds.
    pub wait_ms: u32,
    /// Passing with a spell that could still be cast asks first.
    pub ask_pass: bool,
    /// What an opponent puts on the stack is shown, and waits for a click, even when nothing can be done about it.
    pub stack_stop: bool,
    /// Mana is paid by tapping what to pay with, one after the other, or `Auto`; otherwise always as the engine finds.
    pub pay_by_hand: bool,
    /// What is chosen is tried on a copy of the game, and shown before it is done.
    pub try_first: bool,
    pub mulligan: String,
    /// Keyboard shortcuts by what they do; what is not here has its usual key.
    pub keys: BTreeMap<String, String>,
    /// The speed of what moves on the table: `at once`, `quick` or `slow`.
    pub moves: String,
    /// How a creature that is summoning sick looks: `faded`, `grey` or `marked`.
    pub sick: String,
    /// `keep` the shape of the table, or `fill` the window.
    pub shape: String,
    /// `small`, `usual` or `large`.
    pub card_size: String,
    /// Many attackers of one player or planeswalker get one arrow `together`, or one arrow `each`.
    pub attacks: String,
    /// The log is `hidden` until asked for, or lies `beside` the table.
    pub log: String,
    /// The deck builder's search results are pulled down over the deck.
    pub browse: bool,
    /// The deck builder shows every card of the deck by itself, not in piles.
    pub apart: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let text = |s: &str| s.to_owned();
        Self {
            name: text("You"),
            pictures: true,
            auto_update: true,
            folder: String::new(),
            skin: text("anvil"),
            pace: text("quick"),
            planning: false,
            decks_folder: String::new(),
            forge_decks: true,
            illegal_play: false,
            printing: text("newest"),
            from: text("main"),
            language: text("en-US"),
            avatar: String::new(),
            stops_yours: YOURS,
            stops_theirs: THEIRS,
            mana_stop: true,
            wait_ms: 0,
            ask_pass: true,
            stack_stop: true,
            pay_by_hand: true,
            try_first: true,
            mulligan: text("london"),
            keys: BTreeMap::new(),
            moves: text("quick"),
            sick: text("marked"),
            shape: text("keep"),
            card_size: text("usual"),
            attacks: text("together"),
            log: text("hidden"),
            browse: false,
            apart: false,
        }
    }
}

impl Settings {
    /// The delay between what the computer players do, in milliseconds.
    pub fn pace_ms(&self) -> u64 {
        match self.pace.as_str() {
            "at once" => 0,
            "slow" => 900,
            _ => 250,
        }
    }

    /// The default printing rule for cards and pictures.
    pub fn rule(&self) -> crate::printings::Rule {
        crate::printings::Rule { original: self.printing == "original", any_set: self.from == "any" }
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

/// The table that was joined and can be gone back to, while its game lasts (`online::rejoin`).
pub fn online_file() -> PathBuf {
    crate::decks::app_dir().join("online.json")
}

/// The servers that were added (`online::servers`).
pub fn servers_file() -> PathBuf {
    crate::decks::app_dir().join("servers.json")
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

/// Refuses a planar deck that CR 901.3 (or, for the table's one, 901.15a) does not allow, in a few words. What a deck
/// has for `planes` is looked at; a deck with none gets one made at random, which is always fit.
pub fn check_planes(library: &Library, players: &[(String, Deck)], planechase: Planechase) -> Result<(), String> {
    use rf_engine::planechase::check_planar_deck;
    let names = |d: &Deck| d.planes.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    if planechase == Planechase::Communal {
        let mut all: Vec<String> = players.iter().flat_map(|(_, d)| names(d)).collect();
        let mut seen = std::collections::HashSet::new();
        all.retain(|n| seen.insert(n.to_lowercase()));
        return if all.is_empty() { Ok(()) } else { check_planar_deck(library, &all, players.len(), true).map(|_| ()) };
    }
    for (name, deck) in players.iter().filter(|(_, d)| !d.planes.is_empty()) {
        check_planar_deck(library, &names(deck), players.len(), false).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// Makes a game of these players and decks, the window's player first.
pub fn game(
    library: &Library,
    kind: Kind,
    players: Vec<(String, Deck)>,
    cards: &Cards,
    seed: i64,
    log: bool,
    planechase: impl Into<Planechase>,
) -> Result<Game, String> {
    make(library, kind, players, cards, seed, log, planechase.into(), None)
}

/// The same for a game over the internet: the chance of the whole game is secure and new, and the cards of each deck
/// are given to the engine in an order that nobody knows, so that a card's number says nothing about where it was in
/// the deck list.
pub fn secure_game(
    library: &Library,
    kind: Kind,
    players: Vec<(String, Deck)>,
    cards: &Cards,
    log: bool,
    planechase: impl Into<Planechase>,
) -> Result<Game, String> {
    make(
        library,
        kind,
        players,
        cards,
        crate::online::chance::seed(),
        log,
        planechase.into(),
        Some(crate::online::chance::key()),
    )
}

/// The same game again: all of its chance comes from `key`. For tests, which play a game twice.
pub fn keyed_game(
    library: &Library,
    kind: Kind,
    players: Vec<(String, Deck)>,
    cards: &Cards,
    log: bool,
    planechase: impl Into<Planechase>,
    key: [u8; 32],
) -> Result<Game, String> {
    make(library, kind, players, cards, 0, log, planechase.into(), Some(key))
}

#[allow(clippy::too_many_arguments)]
fn make(
    library: &Library,
    kind: Kind,
    players: Vec<(String, Deck)>,
    cards: &Cards,
    seed: i64,
    log: bool,
    planechase: Planechase,
    key: Option<[u8; 32]>,
) -> Result<Game, String> {
    let secure = key.is_some();
    let mut built = Vec::new();
    for (name, deck) in &players {
        let (main, side, leaders) = engine_cards(library, deck, cards).map_err(|e| format!("{}: {e}", deck.name))?;
        if main.is_empty() {
            return Err(format!("{} has no cards", deck.name));
        }
        let mut main = main;
        if let Some(key) = key {
            // the order of the cards given to the engine: with the key, a fixed order of a fixed key's own
            let mut ordering = key;
            ordering[0] ^= 0x5a;
            ordering[1] ^= built.len() as u8;
            JavaRandom::secure(ordering).shuffle(&mut main);
        }
        built.push((name.clone(), main, side, leaders));
    }
    let decks = built.iter().map(|(n, m, _, _)| (n.clone(), m.clone())).collect();
    let mut game = Game::new(library.clone(), decks, seed, log);
    if secure {
        // nothing before this point used chance that matters: `Game::new` only shuffles the attraction and
        // contraption decks, which are shuffled again here
        game.rng = JavaRandom::secure(key.unwrap_or_default());
        for p in game.player_ids().collect::<Vec<_>>() {
            let (mut a, mut c) = (std::mem::take(&mut game.player_mut(p).attraction_deck), Vec::new());
            std::mem::swap(&mut c, &mut game.player_mut(p).contraption_deck);
            game.rng.shuffle(&mut a);
            game.rng.shuffle(&mut c);
            game.player_mut(p).attraction_deck = a;
            game.player_mut(p).contraption_deck = c;
        }
    }
    if let Some(v) = variant(kind) {
        game.variant = v;
    }
    if planechase.on() {
        // what each deck has for its planar deck: nothing means one made at random
        let picks: Vec<Option<Vec<String>>> = players
            .iter()
            .map(|(_, d)| (!d.planes.is_empty()).then(|| d.planes.iter().map(|l| l.name.clone()).collect()))
            .collect();
        game.add_planar_decks(&picks, planechase == Planechase::Communal)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustyforge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("folder");
        dir
    }

    #[test]
    fn the_planes_of_a_seat_go_into_its_deck() {
        let file = Line::new(1, "Akoum");
        let deck = || Deck { planes: vec![file.clone()], ..Deck::default() };
        let (mut a, mut b, mut c) = (deck(), deck(), deck());
        Planes::default().apply(&mut a);
        assert!(a.planes.is_empty(), "random ignores what the file has");
        Planes { from: "deck".into(), picked: Vec::new() }.apply(&mut b);
        assert_eq!(b.planes, [file]);
        Planes { from: "picked".into(), picked: vec!["Jund".into(), "Otaria".into()] }.apply(&mut c);
        assert_eq!(c.planes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Jund", "Otaria"]);
        assert_eq!(Planechase::new(true, true), Planechase::Communal);
        assert_eq!(Planechase::new(false, true), Planechase::Off);
    }

    #[test]
    fn an_old_settings_file_is_still_read() {
        let dir = scratch("old-settings");
        let file = dir.join("settings.json");
        // what the first versions wrote
        std::fs::write(&file, r#"{ "name": "Ada", "pictures": false, "folder": "/home/ada/decks" }"#).expect("file");
        let s: Settings = load(&file);
        assert_eq!((s.name.as_str(), s.pictures, s.folder.as_str()), ("Ada", false, "/home/ada/decks"));
        // what it lacks has the defaults
        assert_eq!(s.stops_yours, YOURS);
        assert_eq!(s.stops_theirs, THEIRS);
        assert!(s.mana_stop && s.try_first && s.ask_pass && s.forge_decks && !s.illegal_play);
        assert_eq!((s.pace.as_str(), s.printing.as_str(), s.from.as_str()), ("quick", "newest", "main"));
        assert_eq!(
            (s.sick.as_str(), s.shape.as_str(), s.card_size.as_str(), s.log.as_str()),
            ("marked", "keep", "usual", "hidden")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_are_written_and_read_back() {
        let dir = scratch("new-settings");
        let file = dir.join("deeper").join("settings.json");
        let mut s =
            Settings { name: "Bo".into(), pace: "slow".into(), wait_ms: 1000, mana_stop: false, ..Settings::default() };
        s.stops_theirs[0] = true;
        s.keys.insert("log".into(), "K".into());
        save(&file, &s).expect("saved");
        assert_eq!(load::<Settings>(&file), s);
        // a file that is not settings is the defaults, not an error
        std::fs::write(&file, "not json").expect("file");
        assert_eq!(load::<Settings>(&file), Settings::default());
        assert_eq!(s.pace_ms(), 900);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_default_printing_rule_comes_from_the_settings() {
        let s = Settings { printing: "original".into(), from: "any".into(), ..Settings::default() };
        let r = s.rule();
        assert!(r.original && r.any_set);
        assert!(!Settings::default().rule().original && !Settings::default().rule().any_set);
    }

    #[test]
    fn decks_are_moved_to_a_new_folder() {
        let dir = scratch("move-decks");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(from.join("sub")).expect("folders");
        std::fs::create_dir_all(&to).expect("folder");
        std::fs::write(from.join("a.dck"), "a").expect("file");
        std::fs::write(from.join("sub/b.dck"), "b").expect("file");
        std::fs::write(from.join("notes.txt"), "not a deck").expect("file");
        std::fs::write(to.join("a.dck"), "already there").expect("file");
        assert_eq!(crate::decks::move_decks(&from, &to), Ok(1));
        assert_eq!(std::fs::read_to_string(to.join("a.dck")).expect("kept"), "already there");
        assert!(to.join("sub/b.dck").exists() && !from.join("sub/b.dck").exists());
        assert!(from.join("notes.txt").exists() && !to.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
