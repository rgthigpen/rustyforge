//! The menus against Forge's own data: deck legality per format and per Commander variant as Forge's `GameFormat`
//! and `DeckFormat` decide it, decks from every source, random decks, and games of every kind with two and four
//! players. They need Forge's `res` folder (`FORGE_RES`, else the checkout next to this one); without it they pass
//! without checking anything.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rf_app::decks::{Deck, Line, Source};
use rf_app::formats::{self, Kind};
use rf_app::setup::{self, Seat, Setup};
use rf_app::world::World;
use rf_engine::agents::Simple;
use rf_engine::rng::JavaRandom;
use rf_engine::{Agent, Outcome};

fn world() -> Option<Arc<World>> {
    static WORLD: OnceLock<Option<Arc<World>>> = OnceLock::new();
    WORLD
        .get_or_init(|| {
            let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
                let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
                above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
            });
            if !res.join("cardsfolder").is_dir() {
                eprintln!("no Forge res at {}: nothing checked", res.display());
                return None;
            }
            Some(Arc::new(World::load(&res).expect("Forge's cards")))
        })
        .clone()
}

fn line(count: usize, name: &str) -> Line {
    Line::new(count, name)
}

fn deck(main: &[(usize, &str)], commander: &[&str]) -> Deck {
    Deck {
        name: "test".into(),
        main: main.iter().map(|(n, c)| line(*n, c)).collect(),
        commander: commander.iter().map(|c| line(1, c)).collect(),
        ..Deck::default()
    }
}

/// The short words the table shows for a deck in a game, if any.
fn verdict(w: &World, kind: Kind, format: &str, d: &Deck) -> Option<String> {
    formats::check(kind, w.format(format), d, &w.cards, &w.formats).map(|(short, _)| short)
}

#[test]
fn constructed_decks_by_format() {
    let Some(w) = world() else { return };
    let bolts = deck(&[(4, "Lightning Bolt"), (56, "Mountain")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Any", &bolts), None);
    assert_eq!(verdict(&w, Kind::Duel, "Modern", &bolts), None);
    assert_eq!(verdict(&w, Kind::Duel, "Pauper", &bolts), None, "Lightning Bolt was printed as a common");
    // Forge's Standard.txt names no edition with Lightning Bolt; Shock is in MKM
    assert_eq!(verdict(&w, Kind::Duel, "Standard", &bolts).as_deref(), Some("Not legal in Standard"));
    let shocks = deck(&[(4, "Shock"), (56, "Mountain")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Standard", &shocks), None);
    // the deck rules of Constructed come before the format's
    let five = deck(&[(5, "Lightning Bolt"), (55, "Mountain")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Any", &five).as_deref(), Some("Not a constructed deck"));
    let short = deck(&[(4, "Lightning Bolt"), (50, "Mountain")], &[]);
    assert_eq!(verdict(&w, Kind::FreeForAll, "Any", &short).as_deref(), Some("Not a constructed deck"));
    // banned in Modern
    let oko = deck(&[(4, "Oko, Thief of Crowns"), (56, "Forest")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Modern", &oko).as_deref(), Some("Not legal in Modern"));
    assert_eq!(verdict(&w, Kind::Duel, "Pauper", &oko).as_deref(), Some("Not legal in Pauper"), "a mythic");
    // restricted in Vintage: one is fine, two are not
    let one = deck(&[(1, "Sol Ring"), (59, "Island")], &[]);
    let two = deck(&[(2, "Sol Ring"), (58, "Island")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Vintage", &one), None);
    assert_eq!(verdict(&w, Kind::Duel, "Vintage", &two).as_deref(), Some("Not legal in Vintage"));
    // Canadian Highlander takes Vintage's cards, is singleton with 100 cards and counts points
    let highlander = deck(&[(1, "Sol Ring"), (99, "Island")], &[]);
    assert_eq!(verdict(&w, Kind::Duel, "Canadian Highlander", &highlander), None);
    let doubled = deck(&[(1, "Sol Ring"), (2, "Lightning Bolt"), (97, "Island")], &[]);
    assert_eq!(
        verdict(&w, Kind::Duel, "Canadian Highlander", &doubled).as_deref(),
        Some("Not legal in Canadian Highlander")
    );
}

#[test]
fn commander_decks_by_variant() {
    let Some(w) = world() else { return };
    let edgar = deck(&[(1, "Sol Ring"), (98, "Plains")], &["Edgar Markov"]);
    assert_eq!(verdict(&w, Kind::Commander, "Any", &edgar), None);
    // Edgar Markov is banned as a commander in Duel Commander
    let why = formats::check(Kind::DuelCommander, None, &edgar, &w.cards, &w.formats).map(|(_, why)| why);
    assert_eq!(why.as_deref(), Some("has an illegal commander"));
    // Sol Ring is banned there too, which leaves the deck out of Forge's Duel Commander list
    let ring = deck(&[(1, "Sol Ring"), (98, "Plains")], &["Kenrith, the Returned King"]);
    assert_eq!(verdict(&w, Kind::Commander, "Any", &ring), None);
    assert_eq!(verdict(&w, Kind::DuelCommander, "Any", &ring).as_deref(), Some("Not a Duel Commander deck"));
    let plain = deck(&[(99, "Plains")], &["Kenrith, the Returned King"]);
    assert_eq!(verdict(&w, Kind::DuelCommander, "Any", &plain), None);
    // Tiny Leaders: 49 cards, mana values up to 3
    let tiny = deck(&[(49, "Plains")], &["Kenrith, the Returned King"]);
    let why = formats::check(Kind::TinyLeaders, None, &tiny, &w.cards, &w.formats).map(|(_, why)| why);
    assert_eq!(why.as_deref(), Some("has an illegal commander"), "Kenrith costs five");
    let small = deck(&[(49, "Plains")], &["Thalia, Guardian of Thraben"]);
    assert_eq!(verdict(&w, Kind::TinyLeaders, "Any", &small), None);
    assert_eq!(verdict(&w, Kind::Commander, "Any", &small).as_deref(), Some("Not a Commander deck"), "49 cards");
    // singleton and colour identity
    let two = deck(&[(2, "Swords to Plowshares"), (97, "Plains")], &["Thalia, Guardian of Thraben"]);
    let why = formats::check(Kind::Commander, None, &two, &w.cards, &w.formats).map(|(_, why)| why);
    assert_eq!(why.as_deref(), Some("must not contain more than 1 copies of the card Swords to Plowshares"));
    let blue = deck(&[(1, "Counterspell"), (98, "Plains")], &["Thalia, Guardian of Thraben"]);
    let why = formats::check(Kind::Commander, None, &blue, &w.cards, &w.formats).map(|(_, why)| why);
    assert!(why.is_some_and(|w| w.contains("color identity") && w.contains("Counterspell")));
    // partners: two commanders, 98 cards
    let partners = deck(&[(98, "Plains")], &["Thrasios, Triton Hero", "Tymna the Weaver"]);
    assert_eq!(verdict(&w, Kind::Commander, "Any", &partners), None);
    let not = deck(&[(98, "Plains")], &["Thalia, Guardian of Thraben", "Kenrith, the Returned King"]);
    let why = formats::check(Kind::Commander, None, &not, &w.cards, &w.formats).map(|(_, why)| why);
    assert_eq!(why.as_deref(), Some("has an illegal commander partnership"));
    // Oathbreaker: a planeswalker and a signature spell, 58 cards
    let oath = deck(&[(58, "Plains")], &["Gideon Jura", "Swords to Plowshares"]);
    assert_eq!(verdict(&w, Kind::Oathbreaker, "Any", &oath), None);
    let no_spell = deck(&[(58, "Plains")], &["Gideon Jura"]);
    let why = formats::check(Kind::Oathbreaker, None, &no_spell, &w.cards, &w.formats).map(|(_, why)| why);
    assert_eq!(why.as_deref(), Some("is missing a signature spell"));
    // Brawl allows only cards of its sets
    let brawl = deck(&[(99, "Plains")], &["Edgar Markov"]);
    assert_eq!(verdict(&w, Kind::Brawl, "Any", &brawl).as_deref(), Some("Not a Brawl deck"));
}

#[test]
fn decks_from_every_source() {
    let Some(w) = world() else { return };
    let decks = w.decks.read().expect("decks").clone();
    for source in [Source::Precon, Source::CommanderPrecon, Source::Genetic] {
        let n = decks.iter().filter(|k| k.source == source).count();
        assert!(n > 100, "{source:?}: {n} decks");
    }
    // Forge's Commander precons have their commander
    assert!(decks.iter().filter(|k| k.source == Source::CommanderPrecon).all(|k| !k.deck.commander.is_empty()));
    // RustyForge's own folder is made, and a deck put there is read
    let own = w.folders.own();
    assert!(own.is_dir());
    let file = own.join("zz-menus-test.dck");
    std::fs::write(&file, deck(&[(4, "Lightning Bolt"), (56, "Mountain")], &[]).text()).expect("a deck");
    let read = w.folders.read(Source::Own, "zz-menus-test.dck");
    std::fs::remove_file(&file).expect("the test deck");
    assert_eq!(read.expect("read").main_count(), 60);
    // the catalog names each deck once, with its top card
    let catalog = w.catalog();
    let listed = catalog["decks"].as_array().expect("decks");
    assert_eq!(listed.len(), decks.len());
    assert!(
        listed
            .iter()
            .filter(|d| d["id"].as_str().is_some_and(|i| i.starts_with("commander-precon:")))
            .all(|d| !d["top"].is_null())
    );
}

/// Plays a few turns of a game of this kind with every player automatic, and checks the starting life.
fn play(w: &World, kind: Kind, players: usize, life: i32) {
    let mut s = Setup { kind: kind.key().into(), ..Setup::default() };
    let random = if kind.commander() { "random:commander" } else { "random:colors" };
    s.you = Seat { deck: random.into(), ..Seat::default() };
    s.seats = (0..3)
        .map(|i| Seat { name: setup::NAMES[i].into(), seated: i + 1 < players, deck: random.into(), ..Seat::default() })
        .collect();
    let rng = JavaRandom::new(7);
    let mut decks = vec![("You".to_owned(), w.deck(&s, &s.you, false, &rng).expect("a deck"))];
    for seat in s.opponents() {
        decks.push((seat.name.clone(), w.deck(&s, seat, true, &rng).expect("a deck")));
    }
    assert_eq!(decks.len(), players, "{kind:?}");
    for (_, d) in &decks {
        // a random deck is made to fit the game
        assert_eq!(w.problem(kind, None, d), None, "{kind:?}: {}", d.name);
    }
    let mut game = setup::game(&w.library, kind, decks, &w.cards, 11, false, false).expect("a game");
    for p in game.player_ids().collect::<Vec<_>>() {
        assert_eq!(game.player(p).life, life, "{kind:?} with {players}");
    }
    game.guarded = true;
    let mut agents: Vec<Box<dyn Agent>> = (0..players).map(|_| Box::new(Simple::default()) as Box<dyn Agent>).collect();
    let played = game.play(&mut agents, 3).expect("the game goes on");
    assert!(matches!(played, Outcome::TurnLimit | Outcome::Finished(_)), "{kind:?}: {played:?}");
}

#[test]
fn games_of_every_kind() {
    let Some(w) = world() else { return };
    play(&w, Kind::Duel, 2, 20);
    play(&w, Kind::FreeForAll, 4, 20);
    play(&w, Kind::Commander, 2, 40);
    play(&w, Kind::Commander, 4, 40);
    play(&w, Kind::Brawl, 2, 25);
    play(&w, Kind::Brawl, 4, 30);
    play(&w, Kind::Oathbreaker, 2, 20);
    play(&w, Kind::Oathbreaker, 4, 20);
    play(&w, Kind::TinyLeaders, 2, 25);
    play(&w, Kind::TinyLeaders, 4, 25);
    play(&w, Kind::DuelCommander, 2, 20);
}

#[test]
fn random_decks_in_a_format_and_a_bracket() {
    let Some(w) = world() else { return };
    let rng = JavaRandom::new(3);
    let s = Setup { format: "Modern".into(), ..Setup::default() };
    for _ in 0..3 {
        let d = w.deck(&s, &s.you, false, &rng).expect("a deck");
        assert_eq!(d.main_count(), 60);
        assert_eq!(w.problem(Kind::Duel, w.format("Modern"), &d), None, "{}", d.name);
    }
    let s = Setup { kind: "commander".into(), ..Setup::default() };
    for how in ["random:commander", "random:cardbased"] {
        let seat = Seat { deck: how.into(), bracket: 2, ..Seat::default() };
        let d = w.deck(&s, &seat, true, &rng).expect("a deck");
        assert_eq!(d.main_count() + d.commander.len(), 100, "{how}");
        let names = d.all().flat_map(|l| [l.name.to_lowercase()]).collect();
        assert!(w.brackets.bracket(&names) <= 2, "{how}: {}", d.name);
    }
}

#[test]
fn random_decks_are_legal() {
    let Some(w) = world() else { return };
    // joke cards, playtest cards and cards made for Arena
    let allows = |format: &str, name: &str| w.format(format).is_some_and(|f| f.allows(&w.cards, name));
    for format in ["Commander", "Oathbreaker", "Duel Commander", "Pauper", "Legacy", "Vintage"] {
        for name in ["Mine, Mine, Mine!", "Chicken Egg", "Yawgmoth's Testament", "Geist of Regret"] {
            assert!(!allows(format, name), "{name} in {format}");
        }
    }
    // cards of Unfinity that are legal, a card first printed online, and Arena's cards where they belong
    assert!(allows("Commander", "Comet, Stellar Pup") && allows("Commander", "Saw in Half"));
    assert!(allows("Commander", "Sol Ring") && allows("Commander", "Steamflogger Boss"));
    assert!(allows("Historic", "Geist of Regret") && !allows("Historic", "Mine, Mine, Mine!"));
    assert!(!Kind::TinyLeaders.rules().legal_card(w.cards.get("Chicken Egg").expect("it"), &w.cards, &w.formats));

    let rng = JavaRandom::new(12);
    let kinds = Kind::ALL.into_iter().filter(|k| k.commander());
    let mut setups: Vec<(Kind, &str, &str)> =
        kinds.flat_map(|k| [(k, "Any", "random:commander"), (k, "Any", "random:cardbased")]).collect();
    for f in ["Any", "Standard", "Modern", "Legacy", "Vintage", "Pauper", "Historic", "Canadian Highlander"] {
        setups.push((Kind::Duel, f, "random:colors"));
    }
    for (kind, format, how) in setups {
        let s = Setup { kind: kind.key().into(), format: format.into(), ..Setup::default() };
        let seat = Seat { deck: how.into(), ..Seat::default() };
        for i in 0..25 {
            let d = w.deck(&s, &seat, i % 2 == 0, &rng).unwrap_or_else(|e| panic!("{kind:?} {format} {how}: {e}"));
            // said again here, not with `World::legal`, which made the deck pass
            for l in d.all() {
                let c = w.cards.get(&l.name).expect("a card");
                assert!(w.cards.real(&c.name), "{kind:?} {format} {how}: {}", l.name);
                let arena = kind == Kind::Brawl || format == "Historic";
                assert!(arena || w.cards.on_paper(&c.name), "{kind:?} {format} {how}: {}", l.name);
                let rules = kind.rules().format.or(Some(format)).and_then(|f| w.format(f));
                assert!(rules.is_none_or(|f| !f.banned.contains(&c.name)), "{kind:?} {format}: {} is banned", l.name);
                assert!(rules.is_none_or(|f| l.count == 1 || !f.restricted.contains(&c.name)), "{}", l.name);
            }
            assert_eq!(verdict(&w, kind, format, &d), None, "{}", d.name);
        }
    }
}
