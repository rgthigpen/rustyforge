//! A tournament at a server's table: constructed decks that people bring, rounds of matches, standings. The room plays
//! the matches as a set (`Room::start_matches`) and does what goes over the line (`room/touring.rs`); here is what the
//! tournament knows, who is paired with whom (`pairing`) and what a match's result means. It is kept with the room
//! (`saved`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::matches::{MatchPlan, MatchResult};
use super::net::Key;
use super::tour_msg::{OpenTour, TourStage, TourState};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::limited::pods;

pub mod pairing;
pub(in crate::online) mod saved;

use pairing::{Entrant, pair, standings};
pub use pairing::{Table, rounds_for};

/// One who plays, by their number.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::online) struct Player {
    pub name: String,
    /// The room's seat.
    pub seat: usize,
    pub left: bool,
    /// Settles the last ties of the standings.
    pub lot: u32,
    /// As it was brought: every match begins with it.
    pub deck: Deck,
}

/// A player as they are at the start.
pub(in crate::online) fn new_player(name: String, seat: usize, lot: u32, deck: Deck) -> Player {
    Player { name, seat, left: false, lot, deck }
}

pub(in crate::online) struct Tour {
    pub opts: OpenTour,
    /// How long a round is, if it is not what `opts` says (tests).
    pub round_time: Option<Duration>,
    /// `None` while the room waits for its people.
    pub stage: Option<TourStage>,
    /// How many rounds there are, settled at the start.
    pub total: u32,
    pub players: Vec<Player>,
    pub rounds: Vec<Vec<Table>>,
    /// When the round's time is over: none without a limit and once it is.
    pub deadline: Option<Instant>,
    pub time_over: bool,
    /// Since when `time_over` is seen here.
    pub over_since: Option<Instant>,
    /// Since when the next round could start.
    pub go_since: Option<Instant>,
    /// When the time left was last written down.
    pub saved_at: Instant,
    /// What each person was last told, without what changes by itself.
    pub told: HashMap<Key, TourState>,
}

impl Tour {
    pub fn new(opts: OpenTour, round_time: Option<Duration>) -> Self {
        Tour {
            opts,
            round_time,
            stage: None,
            total: 0,
            players: Vec::new(),
            rounds: Vec::new(),
            deadline: None,
            time_over: false,
            over_since: None,
            go_since: None,
            saved_at: Instant::now(),
            told: HashMap::new(),
        }
    }

    pub fn begun(&self) -> bool {
        self.stage.is_some()
    }

    /// How long a round is; none without a limit.
    pub fn round_length(&self) -> Option<Duration> {
        let minutes = u64::from(self.opts.minutes);
        (minutes > 0).then(|| self.round_time.unwrap_or(Duration::from_secs(60 * minutes)))
    }

    /// The players who are still in it, by number.
    pub fn playing(&self) -> Vec<u32> {
        (0..self.players.len() as u32).filter(|&p| !self.players[p as usize].left).collect()
    }

    /// Every table of the round that is played, or of the last one, is done.
    pub fn round_done(&self) -> bool {
        self.rounds.last().is_none_or(|r| r.iter().all(|t| t.done))
    }

    /// Whether the host may start another round.
    pub fn can_go_on(&self) -> bool {
        self.stage == Some(TourStage::Rounds)
            && self.round_done()
            && (self.rounds.len() as u32) < self.total
            && self.playing().len() >= 2
    }

    /// Whether nothing more is to be played.
    pub fn finished(&self) -> bool {
        self.round_done() && ((self.rounds.len() as u32) >= self.total || self.playing().len() < 2)
    }

    pub fn standings(&self, commander: bool) -> Vec<super::tour_msg::Place> {
        let lot: Vec<u32> = self.players.iter().map(|p| p.lot).collect();
        standings(commander, &lot, &self.rounds)
    }

    /// The tables of the next round, and the matches that are to be played for them: by number of the table.
    pub fn next_round(&mut self, kind: Kind, games: u32) -> Vec<(usize, MatchPlan)> {
        let here = self.playing();
        let order: Vec<Entrant> = if self.rounds.is_empty() {
            // the first round is by the draw of the lots
            let mut all = here.clone();
            all.sort_by_key(|&p| self.players[p as usize].lot);
            all.into_iter().map(|player| Entrant { player, points: 0 }).collect()
        } else {
            self.standings(kind.commander())
                .into_iter()
                .filter(|p| here.contains(&p.player))
                .map(|p| Entrant { player: p.player, points: p.points })
                .collect()
        };
        let tables: Vec<Table> = if kind.commander() {
            let order: Vec<usize> = order.iter().map(|e| e.player as usize).collect();
            let seated = pods::seat_tables(&order).tables.into_iter();
            seated.map(|t| Table::new(t.seats.into_iter().map(|p| p as u32).collect())).collect()
        } else {
            let (pairs, bye) = pair(&order, &self.rounds);
            let mut tables: Vec<Table> = pairs.into_iter().map(|(a, b)| Table::new(vec![a, b])).collect();
            tables.extend(bye.map(|p| Table::bye(p, games / 2 + 1)));
            tables
        };
        let plans = tables
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.done)
            .map(|(i, t)| {
                let seats = t.seats.iter().map(|&p| {
                    let p = &self.players[p as usize];
                    (p.seat, Some(p.deck.clone()))
                });
                (i, MatchPlan { seats: seats.collect(), kind, games })
            })
            .collect();
        self.rounds.push(tables);
        plans
    }

    /// A match of the round is over. Who left has forfeited it, whatever the games say.
    pub fn result(&mut self, r: &MatchResult, commander: bool, games: u32) {
        let gone: Vec<bool> =
            r.seats.iter().map(|s| r.left.contains(s) || self.players.iter().any(|p| p.seat == *s && p.left)).collect();
        let Some(table) = self.rounds.last_mut().and_then(|t| t.iter_mut().find(|t| t.id == Some(r.id))) else {
            return;
        };
        let n = table.seats.len();
        let of = |list: &[u32], place: usize| list.get(place).copied().unwrap_or(0);
        let mut wins: Vec<u32> = (0..n).map(|i| of(&r.wins, i)).collect();
        let mut points: Vec<u32> = (0..n).map(|i| of(&r.points, i)).collect();
        for (i, gone) in gone.iter().enumerate().take(n) {
            if *gone {
                points[i] = 0;
            }
        }
        if !commander && n == 2 {
            let need = games / 2 + 1;
            wins = match (gone.first(), gone.get(1)) {
                (Some(true), Some(false)) => vec![wins[0].min(need - 1), need],
                (Some(false), Some(true)) => vec![need, wins[1].min(need - 1)],
                (Some(true), Some(true)) => vec![0, 0],
                _ => wins,
            };
        }
        if r.error.is_some() {
            (wins, points) = (vec![0; n], vec![0; n]);
        }
        table.played = r.played.max(wins.iter().sum());
        (table.wins, table.points) = (wins, if commander { points } else { vec![0; n] });
        (table.id, table.done) = (None, true);
    }

    /// The matches of the round that could not be started are drawn.
    pub fn not_started(&mut self) {
        for t in self.rounds.last_mut().into_iter().flatten() {
            t.done = true;
        }
    }
}
