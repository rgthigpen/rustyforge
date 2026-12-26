//! One match of a room: who plays it, its games and score, and the game that is being played. A room holds one of
//! these, or several at once. What belongs to people (their connections, names and decks) stays with the room.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::room::Phase;
use super::runner::Finished;
use crate::formats::Kind;
use crate::setup::Planechase;

/// What a game's thread leaves when it is over: the game, nothing if it was stopped, or what went wrong.
pub(super) type Done = Result<Option<Finished>, String>;

pub(super) struct Match {
    /// The room's seats that are in this match.
    pub seats: Vec<usize>,
    pub kind: Kind,
    /// One, three or five games.
    pub games: u32,
    pub planechase: Planechase,
    pub phase: Phase,
    pub played: u32,
    /// Games won, by place in `seats`.
    pub wins: Vec<u32>,
    /// The room's seats that played the last game, in the game's order, and their names then.
    pub playing: Vec<usize>,
    pub names: Vec<String>,
    /// Ends the game that is played.
    pub stop: Arc<AtomicBool>,
    /// What the game's thread leaves when it is done.
    pub done: Arc<Mutex<Option<Done>>>,
}

impl Match {
    pub fn new(seats: Vec<usize>, kind: Kind, games: u32, planechase: Planechase) -> Self {
        let wins = vec![0; seats.len()];
        Self {
            seats,
            kind,
            games,
            planechase,
            phase: Phase::Lobby,
            played: 0,
            wins,
            playing: Vec::new(),
            names: Vec::new(),
            stop: Arc::new(AtomicBool::new(false)),
            done: Arc::default(),
        }
    }

    /// No game is played yet.
    pub fn reset(&mut self) {
        self.played = 0;
        self.wins = vec![0; self.seats.len()];
    }

    pub fn wins_of(&self, seat: usize) -> u32 {
        self.seats.iter().position(|s| *s == seat).and_then(|i| self.wins.get(i)).copied().unwrap_or(0)
    }

    pub fn wins_mut(&mut self, seat: usize) -> Option<&mut u32> {
        let i = self.seats.iter().position(|s| *s == seat)?;
        self.wins.get_mut(i)
    }

    /// Over once somebody has won more than half of the games, or all were played.
    pub fn decided(&self) -> bool {
        self.wins.iter().any(|w| *w * 2 > self.games) || self.played >= self.games
    }

    /// The room's seat that has won more than half of the games.
    pub fn winner(&self) -> Option<usize> {
        let best = self.wins.iter().enumerate().max_by_key(|(_, w)| **w)?;
        (*best.1 * 2 > self.games).then(|| self.seats[best.0])
    }

    /// The score as the page shows it: the seats that play, in the game's order.
    pub fn score(&self) -> Value {
        let wins: Vec<u32> = self.playing.iter().map(|i| self.wins_of(*i)).collect();
        json!({
            "games": self.games, "played": self.played, "wins": wins, "names": self.names,
            "over": self.decided() || self.phase == Phase::Over, "limited": Value::Null,
        })
    }
}
