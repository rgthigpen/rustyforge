//! Who gets priority when somebody gives up in the middle of a round of passes (rule 800.4a). Java: `PhaseHandler.
//! mainLoopStep` goes round until it is back at the player who had priority first (`pFirstPriority`), and a player
//! who has lost is skipped without counting as a pass: so the step ends only when all who are left have passed.

#![allow(dead_code)]

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::Position;
use forge_engine::rules::Phase;
use forge_engine::{Agent, Decision, Game, PlayerId, Question};

/// Seat, step and turn of each time somebody was given priority.
type Hand = (u8, Phase, u32);
type Hands = Rc<RefCell<Vec<Hand>>>;
type When = fn(&[Hand]) -> bool;

/// Passes at every chance; gives up when `leaves` says so, of the hands that were given so far.
struct Passer {
    hands: Hands,
    leaves: Option<When>,
}

impl Agent for Passer {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        if d.question == Question::Priority { vec![0] } else { (0..d.min).collect() }
    }

    fn has_priority(&mut self, g: &Game, p: PlayerId, _: &[forge_engine::Choice]) -> bool {
        self.hands.borrow_mut().push((p.0, g.phase, g.turn));
        false
    }

    fn concedes(&mut self, _: &Game, _: PlayerId) -> bool {
        self.leaves.is_some_and(|f| f(&self.hands.borrow()))
    }
}

/// Plays one turn with players that only pass; `leaver` is the seat that gives up when `when` is true of the hands.
/// Returns the seats that were given priority in the first step, in order.
fn first_step(players: usize, leaver: u8, when: When) -> Vec<u8> {
    let mut p = Position::with_players(players);
    let hands: Hands = Rc::default();
    let mut agents: Vec<Box<dyn Agent>> = (0..players as u8)
        .map(|i| Box::new(Passer { hands: Rc::clone(&hands), leaves: (i == leaver).then_some(when) }) as Box<dyn Agent>)
        .collect();
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).unwrap_or_else(|e| panic!("{e:?}"));
    let all = hands.borrow();
    let (_, phase, turn) = all[0];
    all.iter().filter(|h| h.1 == phase && h.2 == turn).map(|h| h.0).collect()
}

#[test]
fn a_step_ends_only_after_every_player_who_is_left_has_passed() {
    // nobody leaves: everybody passes once
    assert_eq!(first_step(4, 9, |_| false), [0, 1, 2, 3]);
}

#[test]
fn in_a_game_of_four_the_last_player_gets_priority_when_one_who_passed_gives_up() {
    // the first two passed, the second gives up before the third has priority: the third and the fourth still pass
    // (Java: the first priority player is not yet reached again)
    let seats = first_step(4, 1, |h| h.iter().any(|x| x.0 == 1));
    assert_eq!(seats, [0, 1, 2, 3], "the fourth player never had priority");
}

#[test]
fn in_a_game_of_three_nobody_gets_priority_twice_when_the_third_gives_up_before_their_turn() {
    // the first two passed, and the third gives up before they have priority: the step ends
    let seats = first_step(3, 2, |h| h.len() >= 2);
    assert_eq!(seats, [0, 1], "somebody who had passed was given priority again");
}
