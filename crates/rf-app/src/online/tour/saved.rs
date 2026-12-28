//! A tournament as a room's snapshot has it (`room/keeping.rs`). A round's time is kept as what is left of it, so that
//! the time in which the program is not there does not count.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{Player, Table, Tour};
use crate::online::tour_msg::{OpenTour, TourStage};

#[derive(Serialize, Deserialize)]
pub(in crate::online) struct SavedTour {
    opts: OpenTour,
    round_time_ms: Option<u64>,
    stage: Option<TourStage>,
    total: u32,
    players: Vec<Player>,
    rounds: Vec<Vec<Table>>,
    left_ms: Option<u64>,
    time_over: bool,
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

impl Tour {
    pub(in crate::online) fn saved(&self) -> SavedTour {
        SavedTour {
            opts: self.opts.clone(),
            round_time_ms: self.round_time.map(millis),
            stage: self.stage,
            total: self.total,
            players: self.players.clone(),
            rounds: self.rounds.clone(),
            left_ms: self.deadline.map(|d| millis(d.saturating_duration_since(Instant::now()))),
            time_over: self.time_over,
        }
    }

    /// The tournament again, for a room of `seats` seats. `None` if it does not hang together.
    pub(in crate::online) fn restored(t: SavedTour, seats: usize) -> Option<Box<Tour>> {
        let n = t.players.len();
        let inside = |table: &Table| {
            let k = table.seats.len();
            table.seats.iter().all(|p| (*p as usize) < n) && table.wins.len() == k && table.points.len() == k
        };
        if t.players.iter().any(|p| p.seat >= seats) || !t.rounds.iter().flatten().all(inside) {
            return None;
        }
        let mut tour = Tour::new(t.opts, t.round_time_ms.map(Duration::from_millis));
        (tour.stage, tour.total, tour.players, tour.rounds) = (t.stage, t.total, t.players, t.rounds);
        tour.deadline = t.left_ms.map(|ms| Instant::now() + Duration::from_millis(ms));
        tour.time_over = t.time_over;
        tour.over_since = t.time_over.then(Instant::now);
        Some(Box::new(tour))
    }
}
