//! Taking an answer back: the game is played again up to it, and the same question comes back on the same board.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_app::formats::Kind;
use forge_app::online::runner::{Entry, Person, Plan, Who, play};
use forge_app::seat::{Answer, Ctl, Line, Over, Reply};
use forge_app::setup::{self, Settings};
use forge_app::stops::GameStops;
use forge_engine::rng::JavaRandom;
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
        let plan =
            Plan { kind: Kind::Duel, entries, seed, online: false, planning: false, live, stop, spy: None, key: None };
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
        let (reports, _server) = play_room(&world, allows);
        let (ann, bo) = (&reports[0], &reports[1]);
        eprintln!("allows {allows}: Ann took back {}, Bo was asked {}", ann.undos, bo.undo_asked);
        assert!(reports.iter().all(|r| r.ended == "the match is over"), "{reports:?}");
        assert!(ann.undos > 3, "{ann:?}");
        assert!(bo.undo_asked > 0, "{bo:?}");
    }
}

fn play_room(
    world: &Arc<forge_app::world::World>,
    allows: bool,
) -> (Vec<forge_app::online::bot::Report>, forge_app::online::room::Server) {
    support::play(
        world,
        config(Kind::Duel, 2, &[], 1, None),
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
