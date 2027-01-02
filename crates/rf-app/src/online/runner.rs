//! Plays one game of a match, for any mix of people on the window or on the internet and computers. The caller gives it
//! its own thread (the engine wants a big stack) and does what comes after: counting the game, telling everybody.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use rf_engine::agents::Simple;
use rf_engine::position::Puzzle;
use rf_engine::{Agent, Decision, Game, Mulligan, Outcome, PlayerId, Question};
use serde_json::Value;

use super::chance;
use super::gallery::Gallery;
use super::table::{Table, Watched};
use crate::claude::seat::ClaudeSeat;
use crate::claude::{self, Access};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::seat::{Answer, Ctl, Line, Over, Seat, Wiring};
use crate::setup::{self, Settings};
use crate::stops::GameStops;
use crate::undo::{Kept, Undo};
use crate::view::{self, Book};
use crate::world::World;

/// A person at a seat: where their questions go and answers come from.
pub struct Person {
    pub line: Arc<dyn Line>,
    pub answers: Receiver<Answer>,
    /// Their stops and settings, which they change as they play.
    pub stops: Arc<Mutex<GameStops>>,
    pub settings: Arc<Mutex<Settings>>,
    pub ctl: Arc<Ctl>,
    /// What they are told of the game's log, as it is made.
    pub book: Arc<Book>,
}

pub enum Who {
    Person(Person),
    /// The computer player of this name (`setup::AIS`, or `claude::NAME`).
    Computer(String),
}

pub struct Entry {
    pub name: String,
    pub deck: Deck,
    pub who: Who,
}

pub struct Plan {
    pub kind: Kind,
    /// By seat.
    pub entries: Vec<Entry>,
    /// The seed of the chance of a game on this computer, and of the computers' play. Not used online.
    pub seed: i64,
    /// A game over the internet: secure chance and numbers made for each person, and nobody waits to pass.
    pub online: bool,
    pub planning: bool,
    /// A game of Planechase.
    pub planechase: crate::setup::Planechase,
    /// The host's settings: the pace of the computers.
    pub live: Arc<Mutex<Settings>>,
    pub stop: Arc<AtomicBool>,
    /// Looks at every message to a person (tests).
    pub spy: Option<Arc<dyn super::table::Spy>>,
    /// The chance of the whole game, to play it again: only for tests. Otherwise a fresh key from the system.
    pub key: Option<[u8; 32]>,
    /// The rule for the mulligan, if it was settled before the game; otherwise what the host's settings say.
    pub mulligan: Option<Mulligan>,
    /// A puzzle: the game is set up from it and played from there. The decks of the players are not used.
    pub puzzle: Option<Arc<Puzzle>>,
    /// The way to Claude, for the seats that it plays. Without it the built-in AI has them.
    pub claude: Option<Arc<Access>>,
    /// Everybody may look up every deck.
    pub open_lists: bool,
}

/// What everybody is told of the end of a game, and who won it.
pub fn ending(game: &Game, result: Result<Outcome, rf_engine::Stop>) -> (String, Option<usize>) {
    match result {
        Ok(Outcome::Finished(Some(p))) => {
            (format!("{} won on turn {}.", game.player(p).name, game.turn), Some(usize::from(p.0)))
        }
        // only a round's end stops a game between two turns
        Ok(Outcome::TurnLimit) => ("Time is up: the game is a draw.".to_owned(), None),
        Ok(_) => ("The game is a draw.".to_owned(), None),
        Err(e) => (format!("The game cannot go on: {e:?}"), None),
    }
}

/// The same for one of its players.
pub fn told(game: &Game, text: &str, won: bool) -> String {
    if won { format!("You won on turn {}.", game.turn) } else { text.to_owned() }
}

/// A game that was played to its end.
pub struct Finished {
    pub text: String,
    pub winner: Option<usize>,
    pub game: Game,
    /// All that the players told the engine (`undo::write`).
    pub tape: String,
    table: Arc<Table>,
}

impl Finished {
    /// What the player of this seat is told.
    pub fn over(&self, seat: usize, score: Value) -> Over {
        let me = PlayerId(seat as u8);
        let mut view = self.table.view(me);
        let new = view.observe(&self.game);
        self.table.told(seat, &self.game, &new);
        let won = self.winner == Some(seat);
        let text = told(&self.game, &self.text, won);
        let over = Over { text, won, view: view.board(&self.game, None), score };
        let shown = serde_json::json!({ "text": over.text, "won": over.won, "view": over.view, "match": over.score });
        self.table.spied(seat, &self.game, &shown, "over");
        over
    }
}

/// The computer player that a seat chose: the AI of `rf-ai`, or the engine's simple one.
fn computer(ai: &str, seed: i64, planning: bool) -> Box<dyn Agent> {
    if ai == "Simple" {
        return Box::new(Simple::default());
    }
    let mut player = rf_ai::Ai::new(seed);
    player.planning = planning;
    Box::new(player)
}

/// The computer player with a pause before what it does, so that it can be followed (the settings' pace).
struct Paced {
    inner: Box<dyn Agent>,
    live: Arc<Mutex<Settings>>,
    stop: Arc<AtomicBool>,
}

impl Agent for Paced {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.inner.decide(game, d);
        // only what it does is worth a pause: not passing, and not what it is asked in between
        if d.question == Question::Priority && answer.first().is_some_and(|i| *i != 0) {
            let ms = self.live.lock().map_or(250, |s| s.pace_ms());
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end && !self.stop.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
        answer
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        self.inner.concedes(game, player)
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[rf_engine::Choice]) -> bool {
        self.inner.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        self.inner.settled(game, d, answer);
    }
}

/// The rule for the mulligan that these settings say.
pub fn rule_of(settings: &Mutex<Settings>) -> Mulligan {
    settings.lock().ok().and_then(|s| Mulligan::named(&s.mulligan)).unwrap_or_default()
}

/// How many copies of the game are kept, one as each of the last turns began, to take answers back from.
const COPIES: usize = 4;

/// Plays the game to its end. `Ok(None)` if it was stopped (`plan.stop`).
pub fn play(world: &World, plan: Plan) -> Result<Option<Finished>, String> {
    play_watched(world, plan, None)
}

/// [`play`], for a game that others than its players can watch from `gallery`. Only for a game over the internet.
pub fn play_watched(world: &World, plan: Plan, gallery: Option<Arc<Gallery>>) -> Result<Option<Finished>, String> {
    play_recorded(world, plan, gallery, Arc::default())
}

/// [`play_watched`] with its journal given: one that is kept on disk, or that of a game that is brought back.
pub fn play_recorded(
    world: &World,
    plan: Plan,
    gallery: Option<Arc<Gallery>>,
    undo: Arc<Undo>,
) -> Result<Option<Finished>, String> {
    let Plan { kind, entries, seed, online, planning, planechase, live, stop, spy, key, mulligan, puzzle, .. } = plan;
    let (claude, open_lists) = (plan.claude, plan.open_lists);
    let players: Vec<(String, Deck)> = entries.iter().map(|e| (e.name.clone(), e.deck.clone())).collect();
    // the same chance each time the game is begun anew to take an answer back (`crate::undo`): online a fresh key
    let key = key.or_else(|| online.then(chance::key));
    // the host's rule for the mulligan holds for everybody at the table
    let rule = mulligan.unwrap_or_else(|| rule_of(&live));
    let begin = || {
        if let Some(puzzle) = &puzzle {
            let empty = players.iter().map(|(name, _)| (name.clone(), Vec::new())).collect();
            let mut game = Game::new(world.library.clone(), empty, seed, true);
            let opening = puzzle.set_up(&mut game)?;
            return Ok((game, Some(opening)));
        }
        let game = match key {
            Some(key) => setup::keyed_game(&world.library, kind, players.clone(), &world.cards, true, planechase, key),
            None => setup::game(&world.library, kind, players.clone(), &world.cards, seed, true, planechase),
        };
        game.map(|mut g| {
            g.mulligan = rule;
            (g, None)
        })
    };
    let (mut game, mut opening) = begin()?;
    // the same for a game that is begun anew, which makes the same cards
    let arts = match &opening {
        Some(o) => view::printed(&game, &o.printings),
        None => view::arts(&game, players.iter().map(|(_, d)| d)),
    };
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    let persons: Vec<Option<super::table::Seated>> = entries
        .iter()
        .map(|e| match &e.who {
            Who::Person(p) => Some((Arc::clone(&p.line), Arc::clone(&p.ctl), Arc::clone(&p.book))),
            Who::Computer(_) => None,
        })
        .collect();
    let table = if online { Table::online(names, persons, &arts, spy) } else { Table::local(names, persons, &arts) };
    let table = if online { table.following(Arc::clone(&undo)) } else { table };
    let table = Arc::new(match gallery.filter(|_| online) {
        Some(g) => table.watched_from(g, &arts),
        None => table,
    });
    let people: Vec<bool> = entries.iter().map(|e| matches!(e.who, Who::Person(_))).collect();
    let mut agents: Vec<Box<dyn Agent>> = Vec::new();
    let spent = Arc::default();
    for (i, e) in entries.into_iter().enumerate() {
        let me = PlayerId(i as u8);
        agents.push(match e.who {
            Who::Person(p) => Box::new(Seat::new(Wiring {
                line: p.line,
                answers: p.answers,
                stop: Arc::clone(&stop),
                me,
                table: Arc::clone(&table),
                ctl: p.ctl,
                online,
                stops: p.stops,
                settings: p.settings,
                undo: Arc::clone(&undo),
            })),
            Who::Computer(ai) => {
                let own = if online { chance::seed() } else { seed.wrapping_add(i as i64) };
                let inner = computer(&ai, own, planning);
                if let Some(access) = claude.as_ref().filter(|_| ai == claude::NAME) {
                    table.seats_claude();
                    if open_lists {
                        table.opens_lists();
                    }
                    agents.push(Box::new(ClaudeSeat::new(claude::seat::Wiring {
                        access: Arc::clone(access),
                        me,
                        decks: players.clone(),
                        open: open_lists,
                        table: Arc::clone(&table),
                        undo: Arc::clone(&undo),
                        stop: Arc::clone(&stop),
                        arts: Arc::clone(&arts),
                        spent: Arc::clone(&spent),
                        helper: inner,
                    })));
                    continue;
                }
                let paced = Paced { inner, live: Arc::clone(&live), stop: Arc::clone(&stop) };
                Box::new(Watched { inner: Box::new(paced), table: Arc::clone(&table), me })
            }
        });
    }
    let mut agents: Vec<Box<dyn Agent>> = agents
        .into_iter()
        .enumerate()
        .map(|(i, inner)| {
            let (undo, table, me) = (Arc::clone(&undo), Arc::clone(&table), PlayerId(i as u8));
            let kept = Kept { inner, undo, table, me, person: people[i] };
            Box::new(kept) as Box<dyn Agent>
        })
        .collect();
    // one turn after the other, with a copy of the game as each of the last turns began: an answer that is taken back
    // is played again up to from the copy before it, not from the beginning (`crate::undo`)
    let mut copies: VecDeque<(Game, usize, u32)> = VecDeque::new();
    let mut fresh = true;
    // the turns that are done, for a round of a tournament that ends (`Undo::turn_done`)
    let mut turns = 0;
    let result = loop {
        let result = match (&puzzle, &opening) {
            _ if !fresh => game.resume(&mut agents, game.turn + 1),
            (Some(puzzle), Some(opening)) => {
                puzzle.finish(&mut game, &mut agents, opening).and_then(|who| game.finish_turn(&mut agents, who))
            }
            _ => game.play(&mut agents, 1),
        };
        if stop.load(Ordering::SeqCst) {
            break result;
        }
        if let Some(cut) = undo.rewind() {
            while copies.back().is_some_and(|(_, step, _)| *step > cut) {
                copies.pop_back();
            }
            match copies.back() {
                Some((copy, step, done)) => {
                    (game, turns) = (copy.clone(), *done);
                    undo.from_step(*step);
                    fresh = false;
                }
                None => {
                    (game, opening) = begin()?;
                    (fresh, turns) = (true, 0);
                }
            }
            continue;
        }
        match result {
            Ok(Outcome::TurnLimit) => {
                turns += 1;
                if undo.turn_done(turns) {
                    break Ok(Outcome::TurnLimit);
                }
                copies.push_back((game.clone(), undo.steps(), turns));
                if copies.len() > COPIES {
                    copies.pop_front();
                }
                fresh = false;
            }
            other => break other,
        }
    };
    // the end of the game, or of the program, is the last thing anybody at the table is told
    table.close();
    if stop.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let (text, winner) = ending(&game, result);
    table.ended(&game, &text);
    Ok(Some(Finished { text, winner, game, tape: undo.written(), table }))
}
