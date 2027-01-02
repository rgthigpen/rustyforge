//! Everybody decides about their opening hand at the same time, and nobody is told what somebody else decided before
//! all have kept one.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_app::formats::Kind;
use rf_app::online::runner::{Entry, Person, Plan, Who, play};
use rf_app::seat::{Answer, Ctl, Line, Over, Reply};
use rf_app::setup::Settings;
use rf_app::stops::GameStops;
use rf_app::view::Book;
use serde_json::Value;
use support::*;

#[derive(Debug)]
enum Told {
    Ask(Value),
    Watch(Value),
    Undo(bool),
}

struct Wire(Mutex<Sender<Told>>);

impl Wire {
    fn say(&self, told: Told) {
        let _ = self.0.lock().unwrap().send(told);
    }
}

impl Line for Wire {
    fn ask(&self, ask: Value) {
        self.say(Told::Ask(ask));
    }
    fn watch(&self, watch: Value) {
        self.say(Told::Watch(watch));
    }
    fn over(&self, _: Over) {}
    fn undo_asked(&self, by: Option<String>) {
        self.say(Told::Undo(by.is_some()));
    }
}

/// Somebody at the table, whose answers the test gives.
struct Player {
    told: Receiver<Told>,
    answers: SyncSender<Answer>,
    ctl: Arc<Ctl>,
    book: Arc<Book>,
    q: u64,
}

impl Player {
    fn next(&self) -> Told {
        self.told.recv_timeout(Duration::from_secs(20)).expect("something is told")
    }

    /// The next question, which has to be this one. Boards that come before it are looked at.
    fn asked(&mut self, what: &str) -> Value {
        loop {
            match self.next() {
                Told::Ask(ask) => {
                    self.q = ask["q"].as_u64().unwrap();
                    assert_eq!(ask["asks"], what, "{ask}");
                    return ask;
                }
                Told::Watch(w) => assert_eq!(w["waiting"]["name"], "the others", "{w}"),
                Told::Undo(_) => {}
            }
        }
    }

    /// The board that is shown while the others think.
    fn waits(&self) -> Value {
        loop {
            match self.next() {
                Told::Watch(w) => {
                    assert_eq!((&w["waiting"]["name"], &w["waiting"]["id"]), (&"the others".into(), &Value::Null));
                    return w["board"].clone();
                }
                Told::Undo(_) => {}
                Told::Ask(ask) => panic!("asked: {ask}"),
            }
        }
    }

    fn quiet(&self) {
        std::thread::sleep(Duration::from_millis(400));
        while let Ok(told) = self.told.try_recv() {
            assert!(!matches!(told, Told::Ask(_)), "{told:?}");
        }
    }

    fn says(&self, reply: Reply) {
        self.ctl.answered.store(self.q, Ordering::SeqCst);
        self.answers.send(Answer { q: self.q, reply }).unwrap();
    }

    /// Yes takes a mulligan.
    fn mulligan(&self, yes: bool) {
        self.says(Reply::Pick(vec![usize::from(!yes)]));
    }

    fn log(&self) -> String {
        self.book.chunk(0).to_string()
    }
}

/// The cards in the hands and libraries of the others, as this board shows them.
fn others(board: &Value, me: u64) -> Vec<(u64, u64)> {
    let of = |p: &&Value| p["id"].as_u64() != Some(me);
    let count = |p: &Value| (p["hand"].as_u64().unwrap(), p["library"].as_u64().unwrap());
    board["players"].as_array().unwrap().iter().filter(of).map(count).collect()
}

/// The hand of the player in the second seat, who is asked this.
fn names(ask: &Value) -> Vec<String> {
    let hand = ask["board"]["players"][1]["hand_cards"].as_array().unwrap();
    hand.iter().map(|c| c["name"].to_string()).collect()
}

#[test]
fn everybody_decides_about_their_hand_at_the_same_time_and_unseen() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let settings = Settings { pace: "at once".into(), ..Settings::default() };
    let stop = Arc::new(AtomicBool::new(false));
    let mut players = Vec::new();
    let mut entries = Vec::new();
    for i in 0..3 {
        let (tell, told) = mpsc::channel();
        let (answers, rx) = mpsc::sync_channel(8);
        let (ctl, book) = (Arc::new(Ctl::default()), Arc::new(Book::default()));
        let person = Person {
            line: Arc::new(Wire(Mutex::new(tell))),
            answers: rx,
            stops: Arc::new(Mutex::new(GameStops::start(3, &settings))),
            settings: Arc::new(Mutex::new(settings.clone())),
            ctl: Arc::clone(&ctl),
            book: Arc::clone(&book),
        };
        entries.push(Entry {
            name: format!("P{i}"),
            deck: deck(&world, Kind::FreeForAll, 50 + i),
            who: Who::Person(person),
        });
        players.push(Player { told, answers, ctl, book, q: 0 });
    }
    let plan = Plan {
        kind: Kind::FreeForAll,
        entries,
        seed: 1,
        online: true,
        planning: false,
        planechase: false.into(),
        live: Arc::new(Mutex::new(settings)),
        stop: Arc::clone(&stop),
        spy: None,
        key: Some([7; 32]),
        mulligan: None,
        puzzle: None,
        claude: None,
        open_lists: false,
    };
    let game = std::thread::Builder::new().stack_size(64 << 20).spawn(move || play(&world, plan).map(|_| ())).unwrap();
    let [mut a, mut b, mut c] = <[Player; 3]>::try_from(players).ok().unwrap();

    // all are asked before anybody has answered
    let first = a.asked("Mulligan");
    let hand = names(&b.asked("Mulligan"));
    c.asked("Mulligan");
    let before = others(&first["board"], 0);
    assert!(before.iter().all(|(hand, _)| *hand == 7), "{before:?}");
    // the last seat answers first, and hears nothing of the others
    c.mulligan(false);
    let seen_by_c = others(&c.waits(), 2);
    b.mulligan(true);
    b.waits();
    a.mulligan(false);
    // one of them has another hand to think about: the others are not told who, or how many cards it has
    let again = b.asked("Mulligan");
    assert_ne!(names(&again), hand);
    b.mulligan(true);
    b.asked("Mulligan");
    b.mulligan(false);
    b.asked("Bottom");
    assert_eq!(others(&a.waits(), 0), before);
    a.quiet();
    c.quiet();
    for p in [&a, &b, &c] {
        assert!(!p.log().contains("mulligan") && !p.log().contains("keeps"), "{}", p.log());
    }
    // nothing was learned since: the last answer can be taken back
    b.says(Reply::Undo);
    b.asked("Mulligan");
    // a new hand was drawn since the one before that, so the others have to allow it, who are asked nothing else
    b.says(Reply::Undo);
    for p in [&a, &c] {
        while !matches!(p.next(), Told::Undo(true)) {}
        p.ctl.vote.store(1, Ordering::SeqCst);
    }
    // (the question is shown while the others are asked, and then the one before it)
    b.asked("Mulligan");
    let back = b.asked("Mulligan");
    assert_eq!(names(&back), names(&again));
    b.mulligan(true);
    b.asked("Mulligan");
    b.mulligan(false);
    b.asked("Bottom");
    b.says(Reply::Pick(vec![0]));
    // now all is told
    let log = loop {
        if a.log().contains("keeps") {
            break a.log();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(log.matches("mulligan").count(), 2, "{log}");
    assert_eq!(log.matches(" cards\"").count(), 3, "{log}");
    assert!(log.contains("6 cards"), "{log}");
    assert_eq!(seen_by_c.len(), 2);
    stop.store(true, Ordering::SeqCst);
    game.join().unwrap().unwrap();
}

/// What was shown and answered at the same time is found to be so when the match is checked, also with answers that
/// were taken back and connections that were cut.
#[test]
fn hands_chosen_together_are_checked_after_the_match() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    for seed in 0..6 {
        let (reports, _server) = support::play(
            &world,
            config(Kind::FreeForAll, 3, &["Simple"], 1, None),
            &["Ann", "Bo", "Cy"],
            seed,
            |i, o| {
                o.world = Some(Arc::clone(&world));
                o.undo_every = Some(1 + (seed as u64 + i as u64) % 3);
                o.cut_every = (seed % 3 == 1).then_some(Duration::from_millis(300));
                o.concede_after = Some(12 + 3 * i as u64);
            },
            |_, _| {},
        );
        for r in &reports {
            assert!(r.checked.iter().all(|c| c.wrong.is_empty() && c.illegal.is_empty()), "{seed} {}: {r:?}", r.name);
            assert!(r.checked.iter().any(|c| c.fine == 1), "{seed} {}: {:?} {}", r.name, r.checked, r.ended);
        }
        assert!(reports.iter().any(|r| r.undos > 0), "nothing was taken back");
    }
}
