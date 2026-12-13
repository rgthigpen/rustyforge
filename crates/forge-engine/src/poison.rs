//! Counters on players, and damage that takes the form of counters.

use crate::effects::Io;
use crate::rules::{CardRules, CounterKind};
use crate::state::{Game, PlayerId, Target};
use crate::turn::Stop;

pub(crate) fn energy() -> CounterKind {
    CounterKind::Named("ENERGY".into())
}

pub(crate) fn poison() -> CounterKind {
    CounterKind::Named("POISON".into())
}

pub(crate) fn rad() -> CounterKind {
    CounterKind::Named("RAD".into())
}

/// Poison counters that make a player lose.
pub(crate) const DEADLY: i32 = 10;

impl CardRules {
    /// Poison counters that combat damage to a player comes with. Java: `getKeywordMagnitude`.
    pub(crate) fn toxic(&self) -> i32 {
        self.named.iter().filter_map(|n| n.name.strip_prefix("Toxic:")?.parse::<i32>().ok()).sum()
    }
}

impl Game {
    pub(crate) fn add_player_counters(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        kind: &CounterKind,
        n: i32,
        by: PlayerId,
    ) -> Result<(), Stop> {
        self.put_counters(io, vec![(Target::Player(p), kind.clone(), n)], by)
    }
}
