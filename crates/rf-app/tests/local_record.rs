//! A game on this computer's window is as it was: the questions of a duel against the computer with a fixed seed, played
//! through the shared runner and the seat, are those that the code before the online games recorded (`before` below is
//! the hash of them, made with the base commit's `view::ask`; only the question number `q` is new, and left out).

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
use serde_json::Value;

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
        let mut out = Vec::new();
        for (i, c) in cs.iter().enumerate() {
            if !seen.contains(&c["card"]) {
                seen.push(c["card"].clone());
                out.push(i);
            }
        }
        return Reply::Pick(out);
    }
    if ask["asks"] == "Mulligan" {
        return Reply::Pick(vec![cs.iter().position(|c| c["text"] == "No").unwrap_or(0)]);
    }
    if ask["asks"] == "Block" {
        return Reply::Blocks(vec![]);
    }
    Reply::Pick((0..min.min(max).min(cs.len())).collect())
}

struct Recorder {
    tx: Mutex<mpsc::Sender<Answer>>,
    asks: Mutex<Vec<Value>>,
    /// The steps of the boards that came between questions, while the computer played or a step went by.
    watched: Mutex<Vec<u64>>,
    stop: Arc<AtomicBool>,
}

impl Line for Recorder {
    fn ask(&self, mut ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        ask.as_object_mut().map(|m| m.remove("q"));
        let mut asks = self.asks.lock().unwrap();
        asks.push(ask.clone());
        if asks.len() > 500 {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        let _ = self.tx.lock().unwrap().send(Answer { q, reply: policy(&ask) });
    }
    // the window follows the turn between its questions too; when these come depends on the clock, so they are not in
    // what is compared
    fn watch(&self, watch: Value) {
        self.watched.lock().unwrap().push(watch["board"]["step"].as_u64().unwrap_or(99));
    }
    fn over(&self, _: Over) {}
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[test]
fn a_local_game_asks_what_it_asked() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let seed: i64 = 4242;
    let deck = |cards: &str, name: &str| Deck::parse(&format!("[Main]\n{cards}"), name);
    let (d1, d2) = (deck(YOURS, "Yours"), deck(ADAS, "Ada's"));
    // only what was asked before: not the stops for what an opponent casts, nor paying by hand, which came later
    let settings = Settings {
        try_first: false,
        stack_stop: false,
        pay_by_hand: false,
        pace: "at once".into(),
        ..Settings::default()
    };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let rec = Arc::new(Recorder {
        tx: Mutex::new(tx),
        asks: Mutex::default(),
        watched: Mutex::default(),
        stop: Arc::clone(&stop),
    });
    let person = Person {
        line: rec.clone(),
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
    let plan = Plan {
        kind: Kind::Duel,
        entries,
        seed,
        online: false,
        planning: false,
        planechase: false.into(),
        live: Arc::new(Mutex::new(settings)),
        stop,
        spy: None,
        key: None,
        mulligan: None,
        puzzle: None,
        claude: None,
        open_lists: false,
    };
    let big = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let _ = play(&world, plan);
    });
    big.unwrap().join().unwrap();
    let watched = rec.watched.lock().unwrap().clone();
    assert!(!watched.is_empty(), "the window saw nothing between its questions");
    assert!(watched.iter().all(|s| *s < 12), "a board between questions with no step of the turn: {watched:?}");
    let asks = rec.asks.lock().unwrap();
    // how many lines the log has, and whether an answer can be taken back, are not what is asked
    let bare = |ask: &Value| {
        let mut ask = ask.clone();
        ask["board"].as_object_mut().map(|b| b.remove("log_len"));
        // nor whether an answer can be taken back
        ask.as_object_mut().map(|a| a.remove("undo"));
        ask.to_string()
    };
    // nor what a person is only told, such as a search that found nothing
    let text: Vec<String> = asks.iter().filter(|a| a.get("notice").is_none()).map(bare).collect();
    let joined = text.join("\n");
    eprintln!("{} questions, hash {:016x}", asks.len(), fnv(&joined));
    if let Ok(path) = std::env::var("RECORD_WRITE") {
        std::fs::write(path, &joined).unwrap();
    }
    if let Ok(before) = std::env::var("RECORD_BEFORE") {
        let want = std::fs::read_to_string(before).unwrap();
        assert_eq!(joined, want);
    }
    assert_eq!((asks.len(), fnv(&joined)), BEFORE);
}

/// How many questions, and their hash, as the last commit recorded them. The log is not in the questions any more
/// (only how many entries there are), which changed the hash once. Words changed it again: what is paid to stop an effect
/// is named, and choices start with a capital. And the other player has their first hand too while the opening hand is
/// chosen. What is on the stack says which modes were chosen (`modes`, empty in this game).
const BEFORE: (usize, u64) = (83, 0xfe2f_d209_6288_bcb0);

/// The decks of the recorded game: random ones of that time, kept so that a change to how random decks are made does not
/// change the game.
const YOURS: &str = "\
3 Tidebinder Mage
2 Hedron Scrabbler
2 Wonderscape Sage
1 Piranha Fly
3 Floodgate
3 Reito Sentinel
2 T'Pol, Vulcan Representative
2 Copper-Leaf Angel
2 Gearseeker Serpent
2 Broken Ambitions
3 Birthday Escape
1 Nagging Thoughts
4 Mirage Mirror
1 Mirror Room // Fractured Realm
1 Mind Control
2 Eagle Vision
2 Spirit Away
24 Island";
const ADAS: &str = "\
3 Olivia's Bloodsworn
2 Jace's Phantasm
3 Duskrider Falcon
1 Frogkin Kidnapper
1 Collective Drone
2 Chosen of Markov
2 Endrek Sahr, Master Breeder
3 Mystic of the Hidden Way
2 Hotshot Investigators
1 Auriok Survivors
2 Martial Coup
3 Smash to Smithereens
2 Locked in the Cemetery
3 Contagion Dispenser
2 Ancestral Memories
2 Shadow of the Enemy
1 Graypelt Refuge
1 Foreboding Ruins
1 Sacred Peaks
1 Balamb Garden, SeeD Academy
1 Suburban Sanctuary
1 Botanical Plaza
8 Island
2 Mountain
4 Plains
6 Swamp";
