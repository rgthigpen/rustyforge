//! Taking an answer back: the game is played again up to it, and the same question comes back on the same board.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_app::formats::Kind;
use rf_app::online::runner::{Entry, Person, Plan, Who, play};
use rf_app::seat::{Answer, Ctl, Line, Over, Reply};
use rf_app::setup::{self, Settings};
use rf_app::stops::GameStops;
use rf_engine::rng::JavaRandom;
use serde_json::Value;
use support::*;

/// Plays every land and spell it can, attacks with all, never blocks: something happens in each turn.
fn policy(ask: &Value) -> Reply {
    let cs = ask["choices"].as_array().cloned().unwrap_or_default();
    let (min, max) = (ask["min"].as_u64().unwrap_or(0) as usize, ask["max"].as_u64().unwrap_or(0) as usize);
    if ask["priority"] == true {
        for k in ["play", "cast"] {
            if let Some(i) = cs.iter().position(|c| c["kind"] == k) {
                return Reply::Pick(vec![i]);
            }
        }
        return Reply::Pick(vec![cs.iter().position(|c| c["kind"] == "pass").unwrap_or(0)]);
    }
    if ask["asks"] == "Attack" {
        let mut seen = Vec::new();
        let picked = (0..cs.len()).filter(|i| {
            let new = !seen.contains(&cs[*i]["card"]);
            seen.push(cs[*i]["card"].clone());
            new
        });
        return Reply::Pick(picked.collect());
    }
    if ask["asks"] == "Mulligan" {
        return Reply::Pick(vec![cs.iter().position(|c| c["text"] == "No").unwrap_or(0)]);
    }
    if ask["asks"] == "Block" {
        return Reply::Blocks(vec![]);
    }
    Reply::Pick((0..min.min(max).min(cs.len())).collect())
}

/// What a question is, apart from its number and what goes with it: the same question on the same board.
fn bare(ask: &Value) -> Value {
    let mut ask = ask.clone();
    for k in ["q", "undo", "stops", "refusal"] {
        ask.as_object_mut().map(|a| a.remove(k));
    }
    ask["board"].as_object_mut().map(|b| b.remove("log_len"));
    ask
}

#[derive(Default)]
struct Seen {
    /// The questions as they came.
    asks: Vec<Value>,
    /// The question answered before each one, by hand.
    answered: Option<Value>,
    /// The question that an answer was taken back to, until the next one comes.
    expect: Option<Value>,
    undone: u32,
    same: u32,
    differ: Vec<String>,
}

struct Taker {
    tx: Mutex<mpsc::Sender<Answer>>,
    seen: Mutex<Seen>,
    stop: Arc<AtomicBool>,
}

impl Line for Taker {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let mut s = self.seen.lock().unwrap();
        if let Some(want) = s.expect.take() {
            if bare(&want) == bare(&ask) {
                s.same += 1;
            } else {
                let at = s.asks.len();
                s.differ.push(format!("question {at}: wanted {}\ngot {}", bare(&want), bare(&ask)));
            }
        }
        s.asks.push(ask.clone());
        if s.asks.len() > 1500 {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        // every fifth question that allows it: the last answer is taken back, and that question has to come again
        let reply = if ask["undo"] == "free" && s.asks.len().is_multiple_of(5) && s.undone < 40 {
            s.undone += 1;
            s.expect = s.answered.take();
            Reply::Undo
        } else {
            s.answered = Some(ask.clone());
            policy(&ask)
        };
        drop(s);
        let _ = self.tx.lock().unwrap().send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

#[test]
fn an_answer_taken_back_comes_back_as_it_was() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    for seed in [4242i64, 77, 1234] {
        let rng = JavaRandom::new(seed);
        let setup = setup::Setup::default();
        let seat = setup::Seat { deck: "random:colors".into(), ..setup::Seat::default() };
        let d1 = world.deck(&setup, &seat, false, &rng).unwrap();
        let d2 = world.deck(&setup, &seat, true, &rng).unwrap();
        let settings = Settings { try_first: false, pace: "at once".into(), ..Settings::default() };
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let line = Arc::new(Taker { tx: Mutex::new(tx), seen: Mutex::default(), stop: Arc::clone(&stop) });
        let person = Person {
            line: line.clone(),
            answers: rx,
            stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
            settings: Arc::new(Mutex::new(settings.clone())),
            ctl: Arc::new(Ctl::default()),
            book: Arc::default(),
        };
        let entries = vec![
            Entry { name: "You".into(), deck: d1, who: Who::Person(person) },
            Entry { name: "Ada".into(), deck: d2, who: Who::Computer("Simple".into()) },
        ];
        let live = Arc::new(Mutex::new(settings));
        let plan = Plan {
            kind: Kind::Duel,
            entries,
            seed,
            online: false,
            planning: false,
            planechase: false.into(),
            live,
            stop,
            spy: None,
            key: None,
            mulligan: None,
            puzzle: None,
            claude: None,
            open_lists: false,
        };
        let w = Arc::clone(&world);
        let big = std::thread::Builder::new().stack_size(64 << 20).spawn(move || play(&w, plan).map(|f| f.is_some()));
        let finished = big.unwrap().join().unwrap();
        let s = line.seen.lock().unwrap();
        eprintln!("seed {seed}: {} questions, {} taken back, {} came back the same", s.asks.len(), s.undone, s.same);
        assert!(s.differ.is_empty(), "{}", s.differ.join("\n\n"));
        assert!(s.undone > 3, "too few answers could be taken back: {}", s.undone);
        assert_eq!(s.same, s.undone);
        assert_eq!(finished, Ok(true));
    }
}

#[test]
fn in_a_room_the_others_are_asked_and_the_game_goes_on() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    for allows in [true, false] {
        let key = room_key();
        eprintln!("allows {allows}: key {}", key.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let (reports, _server) = play_room(&world, allows, key);
        let (ann, bo) = (&reports[0], &reports[1]);
        eprintln!("allows {allows}: Ann took back {}, Bo was asked {}", ann.undos, bo.undo_asked);
        assert!(reports.iter().all(|r| r.ended == "the match is over"), "{reports:?}");
        assert!(ann.undos > 3, "{ann:?}");
        assert!(bo.undo_asked > 0, "{bo:?}");
    }
}

/// The chance of the room's game: `UNDO_KEY` (64 hex digits) if set, to play a game again, otherwise a fresh one.
fn room_key() -> [u8; 32] {
    let Ok(hex) = std::env::var("UNDO_KEY") else { return rf_app::online::chance::key() };
    std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
}

fn play_room(
    world: &Arc<rf_app::world::World>,
    allows: bool,
    key: [u8; 32],
) -> (Vec<rf_app::online::bot::Report>, rf_app::online::room::Server) {
    support::play(
        world,
        rf_app::online::room::Config { key: Some(key), ..config(Kind::Duel, 2, &[], 1, None) },
        &["Ann", "Bo"],
        31,
        |i, o| {
            o.patience = Duration::from_secs(20);
            if i == 0 {
                o.undo_every = Some(3);
            } else {
                o.allows_undo = allows;
            }
        },
        |_, _| {},
    )
}

/// A duel against the computer with this person at the window, played to its end: whether it ended.
fn play_local(
    seed: i64,
    settings: Settings,
    line: Arc<dyn Line>,
    rx: mpsc::Receiver<Answer>,
    stop: Arc<AtomicBool>,
) -> bool {
    let world = support::world().expect("cards");
    let rng = JavaRandom::new(seed);
    let setup = setup::Setup::default();
    let seat = setup::Seat { deck: "random:colors".into(), ..setup::Seat::default() };
    let d1 = world.deck(&setup, &seat, false, &rng).unwrap();
    let d2 = world.deck(&setup, &seat, true, &rng).unwrap();
    let person = Person {
        line,
        answers: rx,
        stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
        settings: Arc::new(Mutex::new(settings.clone())),
        ctl: Arc::new(Ctl::default()),
        book: Arc::default(),
    };
    let entries = vec![
        Entry { name: "You".into(), deck: d1, who: Who::Person(person) },
        Entry { name: "Ada".into(), deck: d2, who: Who::Computer("Simple".into()) },
    ];
    let live = Arc::new(Mutex::new(settings));
    let plan = Plan {
        kind: Kind::Duel,
        entries,
        seed,
        online: false,
        planning: false,
        planechase: false.into(),
        live,
        stop,
        spy: None,
        key: None,
        mulligan: None,
        puzzle: None,
        claude: None,
        open_lists: false,
    };
    let big = std::thread::Builder::new().stack_size(64 << 20).spawn(move || play(&world, plan).map(|f| f.is_some()));
    big.unwrap().join().unwrap() == Ok(true)
}

/// The board of a question, as it is apart from how long the log is.
fn board_of(ask: &Value) -> Value {
    let mut b = ask["board"].clone();
    b.as_object_mut().map(|b| b.remove("log_len"));
    b
}

/// Takes back what it tries, or gives up paying for it, now and then; afterwards the table has to be as it was.
#[derive(Default)]
struct Canceller {
    asks: usize,
    /// The last question about priority that was answered by trying or casting something.
    before: Option<Value>,
    expect: Option<Value>,
    /// In the middle of paying by hand: something was tapped already.
    paying: bool,
    cancels: u32,
    same: u32,
    differ: Vec<String>,
}

struct CancelLine {
    tx: Mutex<mpsc::Sender<Answer>>,
    seen: Mutex<Canceller>,
    stop: Arc<AtomicBool>,
}

impl Line for CancelLine {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let mut s = self.seen.lock().unwrap();
        s.asks += 1;
        if let Some(want) = s.expect.take() {
            if want == board_of(&ask) {
                s.same += 1;
            } else {
                let at = s.asks;
                s.differ.push(format!("question {at}: the table was\n{want}\nand is\n{}", board_of(&ask)));
            }
        }
        if s.asks > 3000 {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        let cs = ask["choices"].as_array().cloned().unwrap_or_default();
        let at =
            |t: &str| cs.iter().position(|c| c["text"] == t).map(|i| cs[i]["i"].as_u64().unwrap_or(i as u64) as usize);
        let now = s.asks.is_multiple_of(2) && s.cancels < 25;
        let reply = if ask["trying"]["confirm"] == true {
            if now {
                s.cancels += 1;
                s.expect = s.before.as_ref().map(board_of);
                Reply::Cancel
            } else {
                Reply::Confirm
            }
        } else if ask["asks"] == "PayMana" {
            let source = cs.iter().find(|c| c["kind"] == "mana").and_then(|c| c["i"].as_u64()).map(|i| i as usize);
            match source {
                Some(i) if !s.paying => {
                    s.paying = true;
                    Reply::Pick(vec![i])
                }
                _ if now => {
                    s.paying = false;
                    s.cancels += 1;
                    s.expect = s.before.as_ref().map(board_of);
                    Reply::Pick(vec![at("Cancel").expect("Cancel")])
                }
                _ => {
                    s.paying = false;
                    Reply::Pick(vec![at("Auto").expect("Auto")])
                }
            }
        } else {
            let reply = policy(&ask);
            if ask["priority"] == true
                && !matches!(&reply, Reply::Pick(v) if v.iter().all(|i| cs.get(*i).is_some_and(|c| c["kind"] == "pass")))
            {
                s.before = Some(ask.clone());
            }
            reply
        };
        drop(s);
        let _ = self.tx.lock().unwrap().send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

fn cancelling(settings: Settings) {
    if support::world().is_none() {
        return eprintln!("no cards here");
    }
    let mut taken_back = 0;
    for seed in [4242i64, 77, 1234] {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let line = Arc::new(CancelLine { tx: Mutex::new(tx), seen: Mutex::default(), stop: Arc::clone(&stop) });
        let ended = play_local(seed, settings.clone(), line.clone(), rx, stop);
        let s = line.seen.lock().unwrap();
        eprintln!("seed {seed}: {} questions, {} taken back, {} left the table as it was", s.asks, s.cancels, s.same);
        assert!(s.differ.is_empty(), "{}", s.differ.join("\n\n"));
        assert!(ended, "the game did not end");
        taken_back += s.cancels;
    }
    // a short game has little to take back: what counts is all of them
    assert!(taken_back > 5, "too few were taken back: {taken_back}");
}

#[test]
fn what_is_tried_and_taken_back_leaves_the_table_as_it_was() {
    cancelling(Settings { try_first: true, pay_by_hand: false, pace: "at once".into(), ..Settings::default() });
}

#[test]
fn giving_up_paying_leaves_the_table_as_it_was() {
    cancelling(Settings { try_first: false, pay_by_hand: true, pace: "at once".into(), ..Settings::default() });
}

/// Passes whatever it is asked, and counts the questions with a spell or ability of the computer on top of the stack.
struct Watcher {
    tx: Mutex<mpsc::Sender<Answer>>,
    theirs: Mutex<(usize, usize)>,
    stop: Arc<AtomicBool>,
}

impl Line for Watcher {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let mut n = self.theirs.lock().unwrap();
        n.0 += 1;
        let top = ask["board"]["stack"].as_array().and_then(|s| s.last().cloned());
        if top.is_some_and(|t| t["who"] != ask["board"]["me"]) {
            n.1 += 1;
        }
        if n.0 > 3000 {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        drop(n);
        let cs = ask["choices"].as_array().cloned().unwrap_or_default();
        let min = ask["min"].as_u64().unwrap_or(0) as usize;
        let reply = if ask["priority"] == true {
            Reply::Pick(vec![cs.iter().position(|c| c["kind"] == "pass").unwrap_or(0)])
        } else if ask["asks"] == "Mulligan" {
            Reply::Pick(vec![cs.iter().position(|c| c["text"] == "No").unwrap_or(0)])
        } else if ask["asks"] == "Block" {
            Reply::Blocks(vec![])
        } else {
            Reply::Pick((0..min.min(cs.len())).collect())
        };
        let _ = self.tx.lock().unwrap().send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

/// Somebody who plays nothing, and so can only ever pass, is still shown what the computer casts before it resolves.
#[test]
fn what_they_cast_is_shown_with_nothing_to_do() {
    if support::world().is_none() {
        return eprintln!("no cards here");
    }
    let settings = Settings { try_first: false, stack_stop: true, pace: "at once".into(), ..Settings::default() };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let line = Arc::new(Watcher { tx: Mutex::new(tx), theirs: Mutex::default(), stop: Arc::clone(&stop) });
    let ended = play_local(4242, settings, line.clone(), rx, stop);
    let (asks, theirs) = *line.theirs.lock().unwrap();
    eprintln!("{asks} questions, {theirs} with the computer's spell or ability on top of the stack");
    assert!(theirs > 3, "{theirs}");
    assert!(ended);
}
