//! "Pass until my turn" is one click: nothing is asked for priority again before the turn of the one who said it,
//! whoever's turns come first and whatever they cast. "Pass the turn" is one click as well when only triggers are put
//! on the stack. "Resolve stack" is one click for each stack, and passes nothing else. The end of a combat is shown
//! before another one.

#[path = "support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use rf_app::formats::Kind;
use rf_app::online::runner::{self, Entry, Person, Plan, Who};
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

/// Answers priority with `reply`, on their own turn or on those of the others, and all else as plainly as it can.
struct Clicker {
    tx: mpsc::Sender<Answer>,
    reply: Reply,
    on_mine: bool,
    /// What else was asked.
    others: Mutex<Vec<String>>,
    /// Each question of priority: the turn, whose it was, and how many things were on the stack.
    asked: Mutex<Vec<(u64, u64, usize)>>,
    /// Attacks with this creature once, plays a land when it can, and passes the turn once it was asked for an attack
    /// this often.
    attacker: Option<(&'static str, usize)>,
    /// Then also: the step of each question, and the life of the player who is attacked.
    steps: Mutex<Vec<(String, u64)>>,
}

impl Line for Clicker {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let min = ask["min"].as_u64().unwrap_or(0) as usize;
        let mut reply = Reply::Pick((0..min).collect());
        if let Some((name, passes)) = self.attacker {
            let board = &ask["board"];
            let step = if ask["priority"] == true { &board["phase"] } else { &ask["asks"] };
            let mut steps = self.steps.lock().unwrap();
            steps.push((step.as_str().unwrap_or("").to_owned(), board["players"][1]["life"].as_u64().unwrap_or(0)));
            let attacks = steps.iter().filter(|(step, _)| step == "Attack").count();
            let choices = ask["choices"].as_array().cloned().unwrap_or_default();
            let with =
                |c: &Value| c["kind"] == "play" || attacks == 1 && c["text"].as_str().is_some_and(|t| t.contains(name));
            reply = match choices.iter().position(with) {
                Some(i) => Reply::Pick(vec![i]),
                None if ask["priority"] == true && attacks == passes => Reply::PassTurn,
                None => Reply::Pick((0..min).collect()),
            };
        } else if ask["priority"] == true {
            let board = &ask["board"];
            let active = board["active"].as_u64().unwrap_or(0);
            let stack = board["stack"].as_array().map_or(0, Vec::len);
            self.asked.lock().unwrap().push((board["turn"].as_u64().unwrap_or(0), active, stack));
            if (active == 0) == self.on_mine {
                reply = self.reply.clone();
            }
        } else {
            self.others.lock().unwrap().push(ask["question"].as_str().unwrap_or("").to_owned());
        }
        let _ = self.tx.send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

const NAMES: [&str; 4] = ["Me", "Ada", "Ben", "Cleo"];

fn table(world: &World) -> Game {
    let rules = |name: &str| world.library.find(name).expect(name);
    let names = NAMES;
    let decks = names.map(|n| (n.to_owned(), vec![rules("Forest"); 20])).to_vec();
    Game::new(world.library.clone(), decks, 3, true)
}

/// Ada, Ben and Cleo have a turn each and cast what they hold, then I have mine: when I was asked for priority. With
/// `idle` I have no land, so that there is never anything to do but pass.
fn three_turns(world: &World, reply: Reply, idle: bool) -> Vec<(u64, u64, usize)> {
    let rules = |name: &str| world.library.find(name).expect(name);
    let mut game = table(world);
    (game.turn, game.phase, game.active) = (4, Phase::Cleanup, PlayerId(1));
    for p in game.player_ids().collect::<Vec<_>>() {
        if p != ME || !idle {
            for name in ["Forest", "Forest", "Forest"] {
                game.place(rules(name), p, Zone::Battlefield);
            }
        }
        if p != ME {
            for name in ["Grizzly Bears", "Llanowar Elves"] {
                game.place(rules(name), p, Zone::Hand);
            }
        }
    }
    let line = play(&mut game, reply, false, 4);
    let creatures = |p: u8| game.battlefield.iter().filter(|c| game.card(**c).controller == PlayerId(p)).count();
    assert!((1..4).all(|p| creatures(p) > 4), "everybody cast something");
    line.asked.lock().unwrap().clone()
}

fn play(game: &mut Game, reply: Reply, on_mine: bool, turns: u32) -> Arc<Clicker> {
    play_as(game, reply, on_mine, turns, None)
}

fn play_as(
    game: &mut Game,
    reply: Reply,
    on_mine: bool,
    turns: u32,
    attacker: Option<(&'static str, usize)>,
) -> Arc<Clicker> {
    let (tx, answers) = mpsc::channel();
    let (others, asked, steps) = Default::default();
    let line = Arc::new(Clicker { tx, reply, on_mine, others, asked, attacker, steps });
    let ctl = Arc::new(Ctl::default());
    let mut people = vec![Some((line.clone() as Arc<dyn Line>, ctl.clone(), Arc::default()))];
    people.extend([None, None, None]);
    let settings = Settings::default();
    let seat = Seat::new(Wiring {
        line: line.clone(),
        answers,
        stop: Arc::new(AtomicBool::new(false)),
        me: ME,
        table: Arc::new(Table::local(NAMES.map(str::to_owned).to_vec(), people, &Default::default())),
        ctl,
        online: false,
        stops: Arc::new(Mutex::new(GameStops::start(4, &settings))),
        settings: Arc::new(Mutex::new(settings)),
        undo: Arc::new(Undo::default()),
    });
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat)];
    agents.extend((1..4).map(|_| Box::new(Simple::default()) as Box<dyn Agent>));
    let until = game.turn + turns;
    game.resume(&mut agents, until).expect("played");
    line
}

#[test]
fn one_click_passes_the_turns_of_all_the_others() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let others = |asked: &[(u64, u64, usize)]| asked.iter().filter(|(_, active, _)| *active != 0).count();
    let mine = |asked: &[(u64, u64, usize)]| asked.last().is_some_and(|(turn, active, _)| (*turn, *active) == (8, 0));
    // passed one by one: at stops on each of their turns, and for what they cast
    let one_by_one = three_turns(&world, Reply::Pick(vec![0]), false);
    assert!(others(&one_by_one) > 6 && one_by_one.iter().any(|(_, _, stack)| *stack > 0), "{one_by_one:?}");
    let once = three_turns(&world, Reply::PassTurn, false);
    assert_eq!(others(&once), 1, "{once:?}");
    assert!(mine(&once), "asked again on my own turn: {once:?}");
}

/// What the others cast is only shown to somebody who has nothing to do about it: the words to pass are there too.
#[test]
fn one_click_is_enough_with_nothing_to_do_but_pass() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let others = |asked: &[(u64, u64, usize)]| asked.iter().filter(|(_, active, _)| *active != 0).count();
    let one_by_one = three_turns(&world, Reply::Pick(vec![0]), true);
    assert!(
        others(&one_by_one) >= 6 && one_by_one.iter().all(|(_, active, n)| *active == 0 || *n > 0),
        "{one_by_one:?}"
    );
    let once = three_turns(&world, Reply::PassTurn, true);
    assert_eq!(others(&once), 1, "{once:?}");
}

#[test]
fn passing_the_turn_lets_triggers_resolve_and_asks_what_they_need() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let rules = |name: &str| world.library.find(name).expect(name);
    let my_turn = |reply: Reply| {
        let mut game = table(&world);
        (game.turn, game.phase, game.active) = (4, Phase::Cleanup, ME);
        // with a land there is always something else to do than to pass. At the beginning of my upkeep a token, and of my
        // combat a counter on a creature that I choose
        for name in ["Forest", "Tendershoot Dryad", "Luminarch Aspirant"] {
            game.place(rules(name), ME, Zone::Battlefield);
        }
        // and at the end of the turn, a trigger of somebody else
        game.place(rules("Wound Reflection"), PlayerId(1), Zone::Battlefield);
        let line = play(&mut game, reply, true, 1);
        let board: Vec<_> = game.battlefield.iter().map(|c| (game.name(*c), game.card(*c).token)).collect();
        assert_eq!(board.iter().filter(|(_, token)| *token).count(), 1, "it triggered: {board:?}");
        let asked =
            line.asked.lock().unwrap().iter().filter(|(_, active, _)| *active == 0).copied().collect::<Vec<_>>();
        (asked, line.others.lock().unwrap().clone())
    };
    let (one_by_one, _) = my_turn(Reply::Pick(vec![0]));
    assert!(one_by_one.iter().filter(|(_, _, stack)| *stack > 0).count() >= 3, "{one_by_one:?}");
    let (once, others) = my_turn(Reply::PassTurn);
    assert_eq!(once.len(), 1, "{once:?}");
    assert!(others.iter().any(|q| q.starts_with("Target creature")), "{others:?}");
}

#[test]
fn resolving_the_stack_passes_for_that_stack_only() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let rules = |name: &str| world.library.find(name).expect(name);
    let stacked = |asked: &[(u64, u64, usize)]| asked.iter().filter(|(_, _, n)| *n > 0).count();
    let empty = |asked: &[(u64, u64, usize)]| asked.iter().filter(|(_, _, n)| *n == 0).count();
    // three tokens at the beginning of my upkeep, and of my combat two counters: two stacks of several things
    let my_turn = |reply: Reply| {
        let mut game = table(&world);
        (game.turn, game.phase, game.active) = (4, Phase::Cleanup, ME);
        for (name, n) in [("Forest", 1), ("Tendershoot Dryad", 3), ("Luminarch Aspirant", 2)] {
            for _ in 0..n {
                game.place(rules(name), ME, Zone::Battlefield);
            }
        }
        let line = play(&mut game, reply, true, 1);
        assert_eq!(game.battlefield.iter().filter(|c| game.card(**c).token).count(), 3, "all of it resolved");
        line.asked.lock().unwrap().iter().filter(|(_, active, _)| *active == 0).copied().collect::<Vec<_>>()
    };
    let one_by_one = my_turn(Reply::Pick(vec![0]));
    let once = my_turn(Reply::ResolveStack);
    assert_eq!(stacked(&one_by_one), 5, "{one_by_one:?}");
    assert_eq!(stacked(&once), 2, "{once:?}");
    // the stops of the turn are as they were
    assert!(empty(&once) > 0 && empty(&once) == empty(&one_by_one), "{once:?} {one_by_one:?}");
    // what the others cast one after the other is a stack each, also when nobody else had a say in between
    let one_by_one = three_turns(&world, Reply::Pick(vec![0]), false);
    let once = three_turns(&world, Reply::ResolveStack, false);
    assert!(stacked(&one_by_one) > 3, "{one_by_one:?}");
    assert_eq!(once, one_by_one);
}

/// What an attack did is seen before the question about the next one, also with nothing to do but pass. Only when
/// another combat comes right after it, and not once the turn is passed.
#[test]
fn the_end_of_a_combat_is_shown_before_another() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let rules = |name: &str| world.library.find(name).expect(name);
    let my_turn = |leader: &str, land: &str, passes: usize| {
        let mut game = table(&world);
        (game.turn, game.phase, game.active) = (4, Phase::Cleanup, ME);
        for name in [leader, "Craw Wurm", "Hill Giant"] {
            game.place(rules(name), ME, Zone::Battlefield);
        }
        game.place(rules(land), ME, Zone::Hand);
        let line = play_as(&mut game, Reply::Pick(vec![0]), true, 1, Some(("Craw Wurm", passes)));
        let steps = line.steps.lock().unwrap().clone();
        let from = steps.iter().position(|(step, _)| step == "Attack").expect("asked for an attack");
        steps[from..].iter().map(|(step, life)| format!("{step} {life}")).collect::<Vec<_>>()
    };
    // no mana: nothing to do but pass
    let (moraug, tapped) = ("Moraug, Fury of Akoum", "Tranquil Cove");
    assert_eq!(my_turn(moraug, tapped, 9), ["Attack 20", "EndCombat 13", "Attack 13"]);
    // with a land there is always something else to do than to pass
    let seen = ["Attack 20", "DeclareBlockers 20", "EndCombat 13", "Attack 13", "Main2 13"];
    assert_eq!(my_turn(moraug, "Forest", 9), seen);
    assert_eq!(my_turn(moraug, "Forest", 1), ["Attack 20", "DeclareBlockers 20", "Attack 13"]);
    // one combat only: as ever
    assert_eq!(my_turn("Hill Giant", "Forest", 9), ["Attack 20", "DeclareBlockers 20", "Main2 14"]);
    assert_eq!(my_turn("Hill Giant", tapped, 9), ["Attack 20"]);
}

/// What two people at a table of four did, in order.
#[derive(Default)]
struct Told {
    /// Counts what they answer.
    now: usize,
    /// When I said "Pass until my turn", while that stands.
    passed: Option<usize>,
    passes: usize,
    /// When Ada gave the answers that she can still take back.
    given: Vec<usize>,
    /// How many those were when she last took one back: she goes on a little before she does it again.
    reached: usize,
    /// How often she took one back, and how often my pass was said before the answer that she took back.
    backs: usize,
    stood: usize,
    asks: usize,
    /// The questions of priority that came although I had passed.
    stopped: Vec<String>,
}

/// Me, or Ada, who takes an answer back now and then.
struct Sitting {
    me: bool,
    tx: Mutex<mpsc::Sender<Answer>>,
    told: Arc<Mutex<Told>>,
    stop: Arc<AtomicBool>,
}

const MOST: usize = 700;

impl Line for Sitting {
    fn ask(&self, ask: Value) {
        let mut told = self.told.lock().unwrap();
        told.now += 1;
        told.asks += 1;
        if told.asks > MOST {
            return self.stop.store(true, Ordering::SeqCst);
        }
        let now = told.now;
        let cs = ask["choices"].as_array().cloned().unwrap_or_default();
        let min = ask["min"].as_u64().unwrap_or(0) as usize;
        let mine = ask["board"]["active"] == ask["board"]["me"];
        let priority = ask["priority"] == true;
        if self.me && mine {
            told.passed = None;
        }
        let acts = || cs.iter().position(|c| c["kind"] == "play" || c["kind"] == "cast");
        let reply = if self.me && priority && !mine {
            if told.passed.is_some() {
                let stack = &ask["board"]["stack"];
                told.stopped
                    .push(format!("turn {}: {} on the stack {stack}", ask["board"]["turn"], ask["board"]["phase"]));
            }
            (told.passed, told.passes) = (Some(now), told.passes + 1);
            Reply::PassTurn
        } else if !self.me && ask["undo"] == "free" && told.given.len() > told.reached + 3 {
            told.reached = told.given.len();
            let to = told.given.pop().unwrap_or_default();
            told.backs += 1;
            match told.passed {
                Some(at) if at > to => told.passed = None,
                Some(_) => told.stood += 1,
                None => {}
            }
            Reply::Undo
        } else {
            if !self.me {
                told.given.push(now);
            }
            match () {
                () if priority => Reply::Pick(vec![acts().unwrap_or(0)]),
                () if ask["asks"] == "Mulligan" => {
                    Reply::Pick(vec![cs.iter().position(|c| c["text"] == "No").unwrap_or(0)])
                }
                () if ask["asks"] == "Block" => Reply::Blocks(vec![]),
                () => Reply::Pick((0..min).collect()),
            }
        };
        drop(told);
        let q = ask["q"].as_u64().unwrap_or(0);
        let _ = self.tx.lock().unwrap().send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

/// Whole games of Commander with random decks: once I passed, nothing asks me for priority before my turn, whatever is
/// cast, and also when Ada takes an answer back that she gave after I passed.
#[test]
fn nothing_stops_the_pass_in_whole_games() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let games = (0..4).map(|seed| {
        let world = world.clone();
        let game = move || {
            let told: Arc<Mutex<Told>> = Arc::default();
            let stop = Arc::new(AtomicBool::new(false));
            let settings = Settings { try_first: false, wait_ms: 0, pace: "at once".into(), ..Settings::default() };
            let entries = (0..4)
                .map(|i| {
                    let deck = support::deck(&world, Kind::Commander, 900 + 10 * seed + i as i64);
                    let who = if i > 1 {
                        Who::Computer("Simple".into())
                    } else {
                        let (tx, answers) = mpsc::channel();
                        let (told, stop) = (told.clone(), stop.clone());
                        Who::Person(Person {
                            line: Arc::new(Sitting { me: i == 0, tx: Mutex::new(tx), told, stop }),
                            answers,
                            stops: Arc::new(Mutex::new(GameStops::start_as(4, i, &settings))),
                            settings: Arc::new(Mutex::new(settings.clone())),
                            ctl: Arc::default(),
                            book: Arc::default(),
                        })
                    };
                    Entry { name: NAMES[i].into(), deck, who }
                })
                .collect();
            let plan = Plan {
                kind: Kind::Commander,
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
            let _ = runner::play(&world, plan);
            std::mem::take(&mut *told.lock().unwrap())
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(game).unwrap()
    });
    let (mut passes, mut stood) = (0, 0);
    for (seed, game) in games.collect::<Vec<_>>().into_iter().enumerate() {
        let told = game.join().unwrap();
        eprintln!(
            "game {seed}: {} questions, {} passes, {} taken back, {} after a pass",
            told.asks, told.passes, told.backs, told.stood
        );
        assert!(told.stopped.is_empty(), "game {seed}: {:#?}", told.stopped);
        (passes, stood) = (passes + told.passes, stood + told.stood);
    }
    assert!(passes > 10 && stood > 10, "{passes} passes, {stood} of them with something taken back after them");
}
