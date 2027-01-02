//! A puzzle as the app plays it: taking an answer back begins it anew, and comes to the same position. And the list
//! of Forge's puzzles.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::online::runner::{Entry, Person, Plan, Who, play};
use rf_app::seat::{Answer, Ctl, Line, Over, Reply};
use rf_app::setup::Settings;
use rf_app::stops::GameStops;
use rf_engine::position::Puzzle;
use rf_engine::rules::Phase;
use serde_json::Value;

/// Made up for this test.
const PUZZLE: &str = "[metadata]\nName:Test - Back again\nGoal:Win\nTurns:1\n[state]\nturn=1\nactiveplayer=human\n\
    activephase=MAIN1\nhumanhand=Mountain\nhumanlibrary=Forest;Island;Swamp\nhumanbattlefield=Grizzly Bears\n\
    ailife=20\nailibrary=Forest;Forest\naibattlefield=Plains|Tapped\n";

/// Plays the land, takes that back, and then does nothing but pass.
struct Player {
    tx: Mutex<mpsc::Sender<Answer>>,
    /// The first board, the board that came after taking back, and how many questions there were.
    seen: Mutex<(Option<Value>, Option<Value>, u32)>,
}

fn board(ask: &Value) -> Value {
    let mut board = ask["board"].clone();
    board.as_object_mut().map(|b| b.remove("log_len"));
    board
}

impl Line for Player {
    fn ask(&self, ask: Value) {
        let mut seen = self.seen.lock().unwrap();
        seen.2 += 1;
        let choices = ask["choices"].as_array().cloned().unwrap_or_default();
        let at = |kind: &str| choices.iter().position(|c| c["kind"] == kind);
        let reply = match seen.2 {
            1 => {
                seen.0 = Some(board(&ask));
                Reply::Pick(vec![at("play").expect("the land can be played")])
            }
            2 => {
                assert!(!ask["undo"].is_null(), "the land can be taken back");
                Reply::Undo
            }
            n => {
                if n == 3 {
                    seen.1 = Some(board(&ask));
                }
                Reply::Pick(vec![at("pass").unwrap_or(0)])
            }
        };
        let _ = self.tx.lock().unwrap().send(Answer { q: ask["q"].as_u64().unwrap_or(0), reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

#[test]
fn taking_back_begins_the_same_puzzle() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let puzzle = Arc::new(Puzzle::parse(PUZZLE).expect("read"));
    let settings = Settings { try_first: false, pace: "at once".into(), ..Settings::default() };
    let (tx, rx) = mpsc::channel();
    let line = Arc::new(Player { tx: Mutex::new(tx), seen: Mutex::default() });
    let you = Person {
        line: line.clone(),
        answers: rx,
        stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
        settings: Arc::new(Mutex::new(settings.clone())),
        ctl: Arc::new(Ctl::default()),
        book: Arc::default(),
    };
    let plan = Plan {
        kind: Kind::Duel,
        entries: vec![
            Entry { name: "You".into(), deck: Deck::default(), who: Who::Person(you) },
            Entry { name: "Computer".into(), deck: Deck::default(), who: Who::Computer("Simple".into()) },
        ],
        seed: 5,
        online: false,
        planning: false,
        planechase: false.into(),
        live: Arc::new(Mutex::new(settings)),
        stop: Arc::new(AtomicBool::new(false)),
        spy: None,
        key: None,
        mulligan: None,
        puzzle: Some(puzzle),
        claude: None,
        open_lists: false,
    };
    let big = std::thread::Builder::new().stack_size(64 << 20);
    let playing = big.spawn(move || play(&world, plan).map(|f| f.map(|f| f.winner))).unwrap();
    // nobody wins by passing: the turn ends and the goal is missed
    assert_eq!(playing.join().unwrap(), Ok(Some(Some(1))));
    let seen = line.seen.lock().unwrap();
    assert!(seen.0.is_some());
    assert_eq!(seen.0, seen.1);
}

#[test]
fn the_puzzles_are_listed_in_their_groups() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let list = rf_app::puzzles::list(&world);
    let groups = list.as_array().expect("groups");
    if groups.is_empty() {
        return eprintln!("no puzzles here");
    }
    let all: usize = groups.iter().map(|g| g["puzzles"].as_array().map_or(0, Vec::len)).sum();
    let files = std::fs::read_dir(world.folders.res.join("puzzle")).expect("the puzzles");
    let files = files.filter(|f| f.as_ref().is_ok_and(|f| f.path().extension().is_some_and(|e| e == "pzl"))).count();
    assert_eq!(all, files, "every puzzle is in the list");
    // the sets come first
    let tabs: Vec<_> = groups.iter().map(|g| g["tab"].as_str()).collect();
    let others = tabs.iter().position(|t| *t == Some("others")).expect("others");
    assert!(tabs[..others].iter().all(|t| *t == Some("sets")) && tabs[others..].iter().all(|t| *t == Some("others")));
    for g in groups {
        for p in g["puzzles"].as_array().expect("puzzles") {
            let numbered = g["tab"] == "sets";
            assert_eq!(p["title"] == "", numbered, "{p}");
            assert!(p["goal"].as_str().is_some_and(|goal| !goal.is_empty()), "{p}");
            let (listed, _) = rf_app::puzzles::open(&world, p["id"].as_str().expect("an id")).expect("opens");
            assert!(listed.json()["name"].as_str().is_some_and(|n| !n.is_empty()));
        }
    }
}

#[test]
fn a_puzzle_asks_first_in_the_step_it_is_about() {
    let first = |state: &str| {
        let text = format!("[metadata]\nName:Test\nGoal:Win\nTurns:1\nDifficulty:Easy\n[state]\nturn=1\n{state}");
        rf_app::puzzles::first_stops(&Puzzle::parse(&text).expect("read"))
    };
    assert_eq!(first("activeplayer=p0\nactivephase=UPKEEP"), [(0, Phase::Upkeep)]);
    let both = [(0, Phase::Draw), (0, Phase::Main1)];
    assert_eq!(first("activeplayer=p0\nactivephase=DRAW\nactivephaseadvance=MAIN1"), both);
    // the cleanup step of the opponent only leads up to the player's own turn
    let own = [(0, Phase::Upkeep)];
    assert_eq!(first("activeplayer=p1\nactivephase=CLEANUP\nactivephaseadvance=UPKEEP"), own);
    let end = [(1, Phase::End), (0, Phase::Upkeep)];
    assert_eq!(first("activeplayer=p1\nactivephase=END_OF_TURN"), end);
}
