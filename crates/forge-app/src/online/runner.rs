//! Plays one game of a match, for any mix of people on the window or on the internet and computers. The caller gives it
//! its own thread (the engine wants a big stack) and does what comes after: counting the game, telling everybody.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use forge_engine::agents::Simple;
use forge_engine::{Agent, Decision, Game, Mulligan, Outcome, PlayerId, Question};
use serde_json::Value;

use super::chance;
use super::table::{Table, Watched};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::seat::{Answer, Ctl, Line, Over, Seat, Wiring};
use crate::setup::{self, Settings};
use crate::stops::GameStops;
use crate::undo::{Kept, Undo};
use crate::view::{Book, Printings};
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
    /// The computer player of this name (`setup::AIS`).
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
}

/// A game that was played to its end.
pub struct Finished {
    pub text: String,
    pub winner: Option<usize>,
    pub game: Game,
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
        let text = if won { format!("You won on turn {}.", self.game.turn) } else { self.text.clone() };
        let over = Over { text, won, view: view.board(&self.game, None), score };
        let shown = serde_json::json!({ "text": over.text, "won": over.won, "view": over.view, "match": over.score });
        self.table.spied(seat, &self.game, &shown, "over");
        over
    }
}

/// The computer player that a seat chose: the AI of `forge-ai`, or the engine's simple one.
fn computer(ai: &str, seed: i64, planning: bool) -> Box<dyn Agent> {
    if ai == "Simple" {
        return Box::new(Simple::default());
    }
    let mut player = forge_ai::Ai::new(seed);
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

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[forge_engine::Choice]) -> bool {
        self.inner.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        self.inner.settled(game, d, answer);
    }
}

/// How many copies of the game are kept, one as each of the last turns began, to take answers back from.
const COPIES: usize = 4;

/// The printing of each card of the decks, by seat.
fn printings(entries: &[Entry]) -> Vec<Printings> {
    entries
        .iter()
        .map(|e| {
            let mut out: Printings = HashMap::new();
            for l in e.deck.all().chain(&e.deck.extra) {
                if let Some(set) = &l.set {
                    out.entry(l.name.to_lowercase())
                        .or_insert_with(|| (set.clone(), l.art.clone().unwrap_or_default()));
                }
            }
            out
        })
        .collect()
}

/// Plays the game to its end. `Ok(None)` if it was stopped (`plan.stop`).
pub fn play(world: &World, plan: Plan) -> Result<Option<Finished>, String> {
    let Plan { kind, entries, seed, online, planning, planechase, live, stop, spy, key } = plan;
    let players: Vec<(String, Deck)> = entries.iter().map(|e| (e.name.clone(), e.deck.clone())).collect();
    let prints = printings(&entries);
    // the same chance each time the game is begun anew to take an answer back (`crate::undo`): online a fresh key
    let key = key.or_else(|| online.then(chance::key));
    // the host's rule for the mulligan holds for everybody at the table
    let rule = live.lock().ok().and_then(|s| Mulligan::named(&s.mulligan)).unwrap_or_default();
    let begin = || {
        let game = match key {
            Some(key) => setup::keyed_game(&world.library, kind, players.clone(), &world.cards, true, planechase, key),
            None => setup::game(&world.library, kind, players.clone(), &world.cards, seed, true, planechase),
        };
        game.map(|mut g| {
            g.mulligan = rule;
            g
        })
    };
    let mut game = begin()?;
    let undo = Arc::new(Undo::default());
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    let persons: Vec<Option<super::table::Seated>> = entries
        .iter()
        .map(|e| match &e.who {
            Who::Person(p) => Some((Arc::clone(&p.line), Arc::clone(&p.ctl), Arc::clone(&p.book))),
            Who::Computer(_) => None,
        })
        .collect();
    let table =
        Arc::new(if online { Table::online(names, persons, &prints, spy) } else { Table::local(names, persons) });
    let mut agents: Vec<Box<dyn Agent>> = Vec::new();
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
                let paced = Paced { inner, live: Arc::clone(&live), stop: Arc::clone(&stop) };
                Box::new(Watched { inner: Box::new(paced), table: Arc::clone(&table), me })
            }
        });
    }
    let mut agents: Vec<Box<dyn Agent>> = agents
        .into_iter()
        .enumerate()
        .map(|(i, inner)| {
            let kept = Kept { inner, undo: Arc::clone(&undo), table: Arc::clone(&table), me: PlayerId(i as u8) };
            Box::new(kept) as Box<dyn Agent>
        })
        .collect();
    // one turn after the other, with a copy of the game as each of the last turns began: an answer that is taken back
    // is played again up to from the copy before it, not from the beginning (`crate::undo`)
    let mut copies: VecDeque<(Game, usize)> = VecDeque::new();
    let mut fresh = true;
    let result = loop {
        let result = if fresh { game.play(&mut agents, 1) } else { game.resume(&mut agents, game.turn + 1) };
        if stop.load(Ordering::SeqCst) {
            break result;
        }
        if let Some(cut) = undo.rewind() {
            while copies.back().is_some_and(|(_, step)| *step > cut) {
                copies.pop_back();
            }
            match copies.back() {
                Some((copy, step)) => {
                    game = copy.clone();
                    undo.from_step(*step);
                    fresh = false;
                }
                None => {
                    game = begin()?;
                    fresh = true;
                }
            }
            continue;
        }
        match result {
            Ok(Outcome::TurnLimit) => {
                copies.push_back((game.clone(), undo.steps()));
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
    let (text, winner) = match result {
        Ok(Outcome::Finished(Some(p))) => (format!("{} won on turn {}.", game.player(p).name, game.turn), Some(p)),
        Ok(_) => ("The game is a draw.".to_owned(), None),
        Err(e) => (format!("The game cannot go on: {e:?}"), None),
    };
    Ok(Some(Finished { text, winner: winner.map(|p| usize::from(p.0)), game, table }))
}
