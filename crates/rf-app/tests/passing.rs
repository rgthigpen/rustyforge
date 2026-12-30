//! "Pass until my turn" is one click: nothing is asked for priority again before the turn of the one who said it,
//! whoever's turns come first and whatever they cast.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};

use rf_app::online::table::Table;
use rf_app::seat::{Answer, Ctl, Line, Over, Reply, Seat, Wiring};
use rf_app::setup::Settings;
use rf_app::stops::GameStops;
use rf_app::undo::Undo;
use rf_app::world::World;
use rf_engine::agents::Simple;
use rf_engine::rules::{Phase, Zone};
use rf_engine::{Agent, Game, PlayerId};
use serde_json::Value;

const ME: PlayerId = PlayerId(0);

/// Answers priority on another player's turn with `reply`, and all else as plainly as it can.
struct Clicker {
    tx: mpsc::Sender<Answer>,
    reply: Reply,
    /// Each question of priority: the turn, whose it was, and how many things were on the stack.
    asked: Mutex<Vec<(u64, u64, usize)>>,
}

impl Line for Clicker {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let min = ask["min"].as_u64().unwrap_or(0) as usize;
        let mut reply = Reply::Pick((0..min).collect());
        if ask["priority"] == true {
            let board = &ask["board"];
            let active = board["active"].as_u64().unwrap_or(0);
            let stack = board["stack"].as_array().map_or(0, Vec::len);
            self.asked.lock().unwrap().push((board["turn"].as_u64().unwrap_or(0), active, stack));
            if active != 0 {
                reply = self.reply.clone();
            }
        }
        let _ = self.tx.send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

/// Ada, Ben and Cleo have a turn each and cast what they hold, then I have mine: when I was asked for priority.
fn three_turns(world: &World, reply: Reply) -> Vec<(u64, u64, usize)> {
    let rules = |name: &str| world.library.find(name).expect(name);
    let names = ["Me", "Ada", "Ben", "Cleo"];
    let decks = names.map(|n| (n.to_owned(), vec![rules("Forest"); 20])).to_vec();
    let mut game = Game::new(world.library.clone(), decks, 3, true);
    // my turn is about to end: the next one is Ada's
    (game.turn, game.phase, game.active) = (4, Phase::Cleanup, ME);
    for p in game.player_ids().collect::<Vec<_>>() {
        for name in ["Forest", "Forest", "Forest"] {
            game.place(rules(name), p, Zone::Battlefield);
        }
        if p != ME {
            for name in ["Grizzly Bears", "Llanowar Elves"] {
                game.place(rules(name), p, Zone::Hand);
            }
        }
    }
    let (tx, answers) = mpsc::channel();
    let line = Arc::new(Clicker { tx, reply, asked: Mutex::default() });
    let ctl = Arc::new(Ctl::default());
    let mut people = vec![Some((line.clone() as Arc<dyn Line>, ctl.clone(), Arc::default()))];
    people.extend([None, None, None]);
    let settings = Settings::default();
    let seat = Seat::new(Wiring {
        line: line.clone(),
        answers,
        stop: Arc::new(AtomicBool::new(false)),
        me: ME,
        table: Arc::new(Table::local(names.map(str::to_owned).to_vec(), people, &Default::default())),
        ctl,
        online: false,
        stops: Arc::new(Mutex::new(GameStops::start(4, &settings))),
        settings: Arc::new(Mutex::new(settings)),
        undo: Arc::new(Undo::default()),
    });
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat)];
    agents.extend((1..4).map(|_| Box::new(Simple::default()) as Box<dyn Agent>));
    let until = game.turn + 4;
    game.resume(&mut agents, until).expect("played");
    let creatures = |p: u8| game.battlefield.iter().filter(|c| game.card(**c).controller == PlayerId(p)).count();
    assert!((1..4).all(|p| creatures(p) > 4), "everybody cast something");
    line.asked.lock().unwrap().clone()
}

#[test]
fn one_click_passes_the_turns_of_all_the_others() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let others = |asked: &[(u64, u64, usize)]| asked.iter().filter(|(_, active, _)| *active != 0).count();
    let mine = |asked: &[(u64, u64, usize)]| asked.iter().any(|(_, active, _)| *active == 0);
    // passed one by one: at stops on each of their turns, and for what they cast
    let one_by_one = three_turns(&world, Reply::Pick(vec![0]));
    assert!(others(&one_by_one) > 6 && one_by_one.iter().any(|(_, _, stack)| *stack > 0), "{one_by_one:?}");
    let once = three_turns(&world, Reply::PassTurn);
    assert_eq!(others(&once), 1, "{once:?}");
    assert!(mine(&once), "asked again on my own turn: {once:?}");
}
