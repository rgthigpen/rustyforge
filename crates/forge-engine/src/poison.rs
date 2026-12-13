//! Counters on players, and damage that takes the form of counters.

use crate::rules::{CardRules, CounterKind};
use crate::state::{Game, PlayerId, Target};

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
    pub(crate) fn count_on(&self, t: Target, kind: &CounterKind) -> i32 {
        let counters = match t {
            Target::Card(o) => &self.card(o.id).counters,
            Target::Player(p) => &self.player(p).counters,
        };
        counters.iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }

    pub(crate) fn add_player_counters(&mut self, p: PlayerId, kind: &CounterKind, n: i32) {
        if n <= 0 || self.player(p).lost {
            return;
        }
        let counters = &mut self.player_mut(p).counters;
        match counters.iter_mut().find(|(k, _)| k == kind) {
            Some((_, have)) => *have += n,
            None => counters.push((kind.clone(), n)),
        }
        self.update_radiation(p);
        self.say(|g| format!("{} gets {n} {kind:?} counters", g.player(p).name));
    }

    /// Takes off as many as there are and says how many that were.
    pub(crate) fn remove_player_counters(&mut self, p: PlayerId, kind: &CounterKind, n: i32) -> i32 {
        let n = n.min(self.count_on(Target::Player(p), kind)).max(0);
        let counters = &mut self.player_mut(p).counters;
        counters.iter_mut().filter(|(k, _)| k == kind).for_each(|(_, have)| *have -= n);
        counters.retain(|(_, n)| *n > 0);
        self.update_radiation(p);
        n
    }
}
