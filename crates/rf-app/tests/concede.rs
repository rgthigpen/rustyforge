//! Giving up a game on this computer: whoever does is out of it at once, is asked nothing more, and sees the others
//! play on if there are enough of them. (In a room: `online.rs`.)

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use rf_app::online::table::{Table, Watched};
use rf_app::seat::{Answer, Ctl, Line, Over, Reply, Seat, Wiring};
use rf_app::setup::Settings;
use rf_app::stops::GameStops;
use rf_app::undo::Undo;
use rf_engine::agents::Simple;
use rf_engine::{Agent, Game, PlayerId};
use serde_json::Value;

const ME: PlayerId = PlayerId(0);

/// Passes, and gives up instead of answering this question.
struct Quitter {
    tx: mpsc::Sender<Answer>,
    ctl: Arc<Ctl>,
    at: usize,
    asked: Mutex<usize>,
    /// For each board shown after that: whether I am out of the game on it.
    after: Mutex<Vec<bool>>,
}

impl Line for Quitter {
    fn ask(&self, ask: Value) {
        let mut asked = self.asked.lock().unwrap();
        *asked += 1;
        if *asked == self.at {
            return self.ctl.conceded.store(true, Ordering::SeqCst);
        }
        let (q, min) = (ask["q"].as_u64().unwrap_or(0), ask["min"].as_u64().unwrap_or(0) as usize);
        let _ = self.tx.send(Answer { q, reply: Reply::Pick((0..min).collect()) });
    }
    fn watch(&self, w: Value) {
        if *self.asked.lock().unwrap() >= self.at {
            self.after.lock().unwrap().push(w["board"]["players"][0]["lost"] == true);
        }
    }
    fn over(&self, _: Over) {}
}

/// Plays so many turns with the computer in the other seats: the game, and what I was told.
fn give_up(players: usize, turns: u32) -> Option<(Game, Arc<Quitter>)> {
    let world = support::world()?;
    let names: Vec<String> = ["Me", "Ada", "Ben", "Cleo"][..players].iter().map(|n| (*n).to_owned()).collect();
    let card = |name: &str| world.library.find(name).expect(name);
    let deck = [vec![card("Forest"); 20], vec![card("Grizzly Bears"); 20]].concat();
    let decks = names.iter().map(|n| (n.clone(), deck.clone())).collect();
    let mut game = Game::new(world.library.clone(), decks, 3, true);
    let (tx, answers) = mpsc::channel();
    let ctl = Arc::new(Ctl::default());
    let line = Arc::new(Quitter { tx, ctl: ctl.clone(), at: 5, asked: Mutex::default(), after: Mutex::default() });
    let mut people = vec![Some((line.clone() as Arc<dyn Line>, ctl.clone(), Arc::default()))];
    people.resize_with(players, || None);
    let table = Arc::new(Table::local(names, people, &Default::default()));
    let settings = Settings::default();
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Seat::new(Wiring {
        line: line.clone(),
        answers,
        stop: Arc::new(AtomicBool::new(false)),
        me: ME,
        table: table.clone(),
        ctl,
        online: false,
        stops: Arc::new(Mutex::new(GameStops::start(players, &settings))),
        settings: Arc::new(Mutex::new(settings)),
        undo: Arc::new(Undo::default()),
    }))];
    for i in 1..players {
        let (inner, me) = (Box::new(Simple::default()), PlayerId(i as u8));
        agents.push(Box::new(Watched { inner, table: table.clone(), me }));
    }
    game.play(&mut agents, turns).expect("played");
    assert_eq!(*line.asked.lock().unwrap(), 5, "nothing is asked after giving up");
    assert!(game.player(ME).lost);
    Some((game, line))
}

#[test]
fn the_others_play_on_and_are_watched() {
    let Some((game, line)) = give_up(4, 12) else { return eprintln!("no cards here") };
    assert_eq!((game.alive().len(), game.winner, game.turn), (3, None, 12));
    // what changes quickly is shown a little later
    let shown = || line.after.lock().unwrap().last() == Some(&true);
    let started = Instant::now();
    while !shown() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(shown(), "I see the table without me");
}

#[test]
fn the_only_other_player_wins() {
    let Some((game, _)) = give_up(2, 12) else { return eprintln!("no cards here") };
    assert_eq!(game.winner, Some(Some(PlayerId(1))));
}
