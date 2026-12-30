//! Where the player is asked for priority. Forge's rule (`PlayerControllerHuman.isUiSetToSkipPhase`, and the
//! `PHASE_HUMAN_*` / `PHASE_AI_*` preferences that fill it): a step of a turn is stopped at when the player whose
//! turn it is has a stop set there; where there is none, priority is passed without asking, unless something is on
//! the stack. Questions that are not about priority are always asked.
//!
//! The engine has one step for combat damage (`Phase::CombatDamage`): it does not give first strikers a step of
//! their own, so the stop for first-strike damage is read as part of combat damage.

use rf_engine::rules::Phase;

use crate::setup::{STEPS, Settings, StopSet};

/// The names of the twelve steps, in turn order, as the table shows them.
pub const NAMES: [&str; STEPS] = [
    "Upkeep",
    "Draw",
    "Main 1",
    "Beginning of combat",
    "Declare attackers",
    "Declare blockers",
    "First-strike damage",
    "Combat damage",
    "End of combat",
    "Main 2",
    "End step",
    "Cleanup",
];

/// The stud of a phase: which of the twelve steps it is. Nothing is asked in the untap step.
pub fn step_of(phase: Phase) -> Option<usize> {
    Some(match phase {
        Phase::Untap => return None,
        Phase::Upkeep => 0,
        Phase::Draw => 1,
        Phase::Main1 => 2,
        Phase::BeginCombat => 3,
        Phase::DeclareAttackers => 4,
        Phase::DeclareBlockers => 5,
        Phase::CombatDamage => 7,
        Phase::EndCombat => 8,
        Phase::Main2 => 9,
        Phase::End => 10,
        Phase::Cleanup => 11,
    })
}

/// The stops of every player of the game that is being played, by seat: they start from the settings (the player's
/// set for the player, the opponents' set for everyone else) and are changed for this game only.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GameStops {
    pub players: Vec<StopSet>,
}

impl GameStops {
    /// For a game of `n` players, the first of them the window's player.
    pub fn start(n: usize, settings: &Settings) -> Self {
        Self { players: (0..n).map(|i| if i == 0 { settings.stops_yours } else { settings.stops_theirs }).collect() }
    }

    /// The same for a person who sits in seat `me`.
    pub fn start_as(n: usize, me: usize, settings: &Settings) -> Self {
        Self { players: (0..n).map(|i| if i == me { settings.stops_yours } else { settings.stops_theirs }).collect() }
    }

    /// Whether the player `whose` (the one whose turn it is) has a stop at this phase.
    pub fn stops_at(&self, whose: usize, phase: Phase) -> bool {
        let Some(set) = self.players.get(whose) else { return false };
        match step_of(phase) {
            None => false,
            // first strikers have no step of their own here
            Some(7) => set[6] || set[7],
            Some(i) => set[i],
        }
    }

    /// Turns a stop on or off.
    pub fn set(&mut self, whose: usize, step: usize, on: bool) -> bool {
        match self.players.get_mut(whose).and_then(|s| s.get_mut(step)) {
            Some(slot) => {
                *slot = on;
                true
            }
            None => false,
        }
    }
}

/// What the seat knows when it is asked for priority.
pub struct Facts {
    /// Something is on the stack.
    pub stack: bool,
    /// What is on top of it is a triggered ability.
    pub trigger: bool,
    /// The only things to do are to pass and to tap for mana.
    pub only_mana: bool,
    /// "Pass the turn" was said for this turn.
    pub passing_turn: bool,
    /// "Pass until my turn" was said, and it is not their turn yet.
    pub until_mine: bool,
    /// "Resolve stack" was said about what is on the stack.
    pub resolving: bool,
    /// The player whose turn it is has a stop at this step.
    pub stop: bool,
}

/// Whether priority is passed without asking.
pub fn quiet(f: &Facts, settings: &Settings) -> bool {
    if f.until_mine || f.resolving {
        return true;
    }
    // with "only mana abilities: pass", mana alone is not worth stopping for: there is nothing to spend it on
    if !settings.mana_stop && f.only_mana {
        return true;
    }
    if f.stack {
        // "Pass the turn" lets triggers resolve: what they ask, such as a target, is a question of its own
        if f.passing_turn && f.trigger {
            return true;
        }
        // "passing a spell: just pass": what is on the stack resolves when there is nothing to do about it
        return !settings.ask_pass && f.only_mana;
    }
    f.passing_turn || !f.stop
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::{THEIRS, YOURS};

    fn settings() -> Settings {
        Settings::default()
    }

    fn facts(stack: bool, only_mana: bool, stop: bool) -> Facts {
        Facts { stack, trigger: false, only_mana, passing_turn: false, until_mine: false, resolving: false, stop }
    }

    #[test]
    fn forges_defaults() {
        let s = settings();
        assert_eq!(s.stops_yours, YOURS);
        assert_eq!(s.stops_theirs, THEIRS);
        let on = |set: StopSet| NAMES.iter().zip(set).filter(|(_, o)| *o).map(|(n, _)| *n).collect::<Vec<_>>();
        assert_eq!(on(YOURS), ["Main 1", "Declare blockers", "Main 2"]);
        assert_eq!(on(THEIRS), ["Beginning of combat", "Declare attackers", "Declare blockers", "End step"]);
    }

    #[test]
    fn a_stop_that_is_set_asks() {
        assert!(!quiet(&facts(false, false, true), &settings()));
    }

    #[test]
    fn a_step_without_a_stop_passes() {
        assert!(quiet(&facts(false, false, false), &settings()));
    }

    #[test]
    fn something_on_the_stack_always_asks() {
        assert!(!quiet(&facts(true, false, false), &settings()));
    }

    #[test]
    fn only_mana_abilities_still_ask_at_a_stop_by_default() {
        // the user's choice: do not pass just because only mana can be made
        assert!(settings().mana_stop);
        assert!(!quiet(&facts(false, true, true), &settings()));
        assert!(!quiet(&facts(true, true, false), &settings()));
    }

    #[test]
    fn only_mana_abilities_pass_when_the_setting_says_so() {
        let s = Settings { mana_stop: false, ..settings() };
        assert!(quiet(&facts(false, true, true), &s));
        // but not when mana is not all there is to do
        assert!(!quiet(&facts(false, false, true), &s));
    }

    #[test]
    fn just_pass_lets_a_spell_resolve_when_there_is_nothing_to_do() {
        let s = Settings { ask_pass: false, ..settings() };
        assert!(quiet(&facts(true, true, false), &s));
        assert!(!quiet(&facts(true, false, false), &s));
    }

    #[test]
    fn passing_the_turn_skips_stops_but_not_the_stack() {
        let f = Facts { passing_turn: true, ..facts(false, false, true) };
        assert!(quiet(&f, &settings()));
        let f = Facts { passing_turn: true, ..facts(true, false, true) };
        assert!(!quiet(&f, &settings()));
    }

    #[test]
    fn passing_the_turn_lets_triggers_resolve() {
        let on_top = Facts { trigger: true, ..facts(true, false, true) };
        assert!(!quiet(&on_top, &settings()));
        assert!(quiet(&Facts { passing_turn: true, ..on_top }, &settings()));
    }

    #[test]
    fn passing_until_ones_own_turn_skips_the_stack_too() {
        for stack in [false, true] {
            let f = Facts { until_mine: true, ..facts(stack, false, true) };
            assert!(quiet(&f, &settings()));
        }
    }

    #[test]
    fn stops_follow_the_player_whose_turn_it_is() {
        let mut g = GameStops::start(2, &settings());
        // my Main 1 is a stop, theirs is not
        assert!(g.stops_at(0, Phase::Main1));
        assert!(!g.stops_at(1, Phase::Main1));
        // their end step is, mine is not
        assert!(g.stops_at(1, Phase::End));
        assert!(!g.stops_at(0, Phase::End));
        assert!(g.set(1, 2, true));
        assert!(g.stops_at(1, Phase::Main1));
        assert!(g.set(0, 2, false));
        assert!(!g.stops_at(0, Phase::Main1));
        assert!(!g.set(5, 0, true));
        assert!(!g.set(0, 12, true));
    }

    #[test]
    fn first_strike_damage_is_part_of_combat_damage() {
        let mut g = GameStops::start(1, &settings());
        assert!(!g.stops_at(0, Phase::CombatDamage));
        g.set(0, 6, true);
        assert!(g.stops_at(0, Phase::CombatDamage));
        g.set(0, 6, false);
        g.set(0, 7, true);
        assert!(g.stops_at(0, Phase::CombatDamage));
        assert!(!g.stops_at(0, Phase::Untap));
    }
}
