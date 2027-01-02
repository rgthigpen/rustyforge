//! One match of a room: who plays it, its games and score, and the game that is being played. A room holds one of
//! these, or several at once. What belongs to people (their connections, names and decks) stays with the room.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::deal::Proof;
use super::gallery::Gallery;
use super::proto::MatchView;
use super::room::Phase;
use super::runner::{Finished, Plan};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::setup::Planechase;
use crate::undo::Undo;

/// What a game's thread leaves when it is over: the game, nothing if it was stopped, or what went wrong.
pub(super) type Done = Result<Option<Finished>, String>;

/// A match of a set that the host's code wants played (`Room::start_matches`).
#[derive(Clone, Debug)]
pub struct MatchPlan {
    /// The room's seats that play, in the game's order, each with its deck. A person needs one; a computer without one
    /// gets a random deck of the kind.
    pub seats: Vec<(usize, Option<Deck>)>,
    pub kind: Kind,
    /// One, three or five games.
    pub games: u32,
}

/// How a match of a set ended. The lists are by place in `seats`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MatchResult {
    pub id: u32,
    /// The room's seats that were in it.
    pub seats: Vec<usize>,
    /// Games won.
    pub wins: Vec<u32>,
    /// One for each player that was outlasted, added up over the games (`limited::pods::points_of`). A game that was
    /// not played out, because the match ended between games, gives none.
    pub points: Vec<u32>,
    pub played: u32,
    /// The room's seat that won more than half of the games, if one did.
    pub winner: Option<usize>,
    /// The room's seats whose person left or was removed during the match: they forfeited it.
    pub left: Vec<usize>,
    /// What went wrong, if a game of the match could not be played to its end.
    pub error: Option<String>,
}

pub(super) struct Match {
    /// Its number, which no other match of the room has. 0 for the one match of an ordinary room.
    pub id: u32,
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
    /// The decks of the game that is played, by seat in it, if they are public (`ToHost::List`); else none.
    pub lists: Vec<Deck>,
    /// The journal of the game that is played, which a round's end is told to (`online::tour`).
    pub undo: Option<Arc<Undo>>,
    /// What the game's thread leaves when it is done.
    pub done: Arc<Mutex<Option<Done>>>,
    /// Who was in it when it began, by place in `seats`: kept when somebody leaves.
    pub labels: Vec<String>,
    pub points: Vec<u32>,
    pub left: Vec<usize>,
    /// Where it can be watched: only a match of a set can.
    pub gallery: Option<Arc<Gallery>>,
    /// The next game, until everybody's number for its shuffle is there.
    pub dealing: Option<Box<Dealing>>,
    /// The game that is played, as its record will say it: without the tape and the marks.
    pub dealt: Option<Proof>,
    /// The journal of the game that is played may lack its end (`save.rs`): its record can't be checked.
    pub doubtful: bool,
    /// The records of the games that were played, by the room's seat of the person they are for.
    pub proofs: Vec<(usize, Proof)>,
}

/// A game that waits for the numbers of its people (`deal.rs`).
pub(super) struct Dealing {
    pub deal: u32,
    pub secret: [u8; 32],
    pub terms: String,
    /// By seat in the game.
    pub seals: Vec<Option<[u8; 32]>>,
    /// All of these are there and were sent to everybody.
    pub sealed: bool,
    pub shares: Vec<Option<[u8; 32]>>,
    pub plan: Plan,
}

impl Match {
    pub fn new(seats: Vec<usize>, kind: Kind, games: u32, planechase: Planechase) -> Self {
        let wins = vec![0; seats.len()];
        let points = wins.clone();
        Self {
            id: 0,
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
            lists: Vec::new(),
            undo: None,
            labels: Vec::new(),
            points,
            left: Vec::new(),
            gallery: None,
            dealing: None,
            dealt: None,
            doubtful: false,
            proofs: Vec::new(),
        }
    }

    /// Whether a game of it is played or waits to be.
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Playing | Phase::Between)
    }

    /// Whether this seat of the room is in the match.
    pub fn has(&self, seat: usize) -> bool {
        self.seats.contains(&seat)
    }

    pub fn result(&self, error: Option<String>) -> MatchResult {
        MatchResult {
            id: self.id,
            seats: self.seats.clone(),
            wins: self.wins.clone(),
            points: self.points.clone(),
            played: self.played,
            winner: self.winner(),
            left: self.left.clone(),
            error,
        }
    }

    pub fn view(&self) -> MatchView {
        MatchView {
            id: self.id,
            kind: self.kind.key().to_owned(),
            games: self.games,
            played: self.played,
            phase: self.phase.word().to_owned(),
            seats: self.seats.clone(),
            names: self.labels.clone(),
            wins: self.wins.clone(),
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
