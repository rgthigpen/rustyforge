//! Which number the AI names, above all when it is life that it pays or loses.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../rf-engine/tests/common/mod.rs"]
mod common;

use common::{ME, Position, YOU};
use rf_ai::Ai;
use rf_engine::agents::Simple;
use rf_engine::decide::Wanted;
use rf_engine::rules::Zone;
use rf_engine::state::{Game, PlayerId};
use rf_engine::{Agent, Choice, Decision, Question};

/// Casts what it holds, names these numbers and then the smallest, and does nothing else.
struct Caster(Vec<i32>);

impl Agent for Caster {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        match d.question {
            Question::Priority => {
                let cast = d.choices.iter().position(|c| matches!(c, Choice::Cast(_)));
                cast.or_else(|| d.choices.iter().position(|c| *c == Choice::Pass)).into_iter().collect()
            }
            Question::Choose(Wanted::Number) => {
                let n = if self.0.is_empty() { 0 } else { self.0.remove(0) };
                vec![d.choices.iter().position(|c| *c == Choice::Number(n)).unwrap_or(0)]
            }
            _ => Simple::default().decide(g, d),
        }
    }
}

fn play(p: &mut Position, mut agents: Vec<Box<dyn Agent>>) {
    while agents.len() < p.game.alive().len() {
        agents.push(Box::new(Ai::new(agents.len() as i64).unplanned().without_playouts()));
    }
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
}

/// Somebody casts this and names these numbers, and everybody else is the AI.
fn cast_at_the_ai(players: usize, life: i32, land: &str, spell: &str, numbers: &[i32]) -> Position {
    let mut p = Position::with_players(players);
    p.field(ME, &[land; 8]);
    p.hand(ME, &[spell]);
    for i in 0..players {
        let q = PlayerId(i as u8);
        p.put(q, Zone::Library, &["Forest"; 20]);
        (p.game.player_mut(q).life, p.game.player_mut(q).starting_life) = (life, life);
    }
    play(&mut p, vec![Box::new(Caster(numbers.to_vec()))]);
    p
}

#[test]
fn does_not_pay_all_its_life_for_rats() {
    for life in [20, 40] {
        let p = cast_at_the_ai(4, life, "Swamp", "Plague of Vermin", &[3]);
        for i in 1..4 {
            let q = PlayerId(i);
            assert!(p.life(q) >= life / 2, "{} of {life}\n{}", p.life(q), p.log());
            // it is a good offer all the same
            assert!(p.life(q) < life && p.board(q).len() as i32 == life - p.life(q), "{}", p.log());
        }
    }
}

#[test]
fn survives_numbers_that_cost_it_life() {
    for seat in [YOU, PlayerId(2)] {
        // as on Wheel of Misfortune, Menacing Ogre and Goblin Game
        for spell in ["Highest Bidder", "Higher Counters", "Lowest Bidder"] {
            for life in [20, 3] {
                let p = cast_at_the_ai(3, life, "Swamp", spell, &[1]);
                assert!(p.life(seat) > life / 2, "{spell}: {} of {life}\n{}", p.life(seat), p.log());
            }
        }
    }
}

#[test]
fn does_not_draw_itself_to_death() {
    let mut p = Position::new();
    p.put(ME, Zone::Library, &["Forest"; 40]);
    p.put(YOU, Zone::Library, &["Forest"; 40]);
    p.field(ME, &["Blood for Pages"]);
    play(&mut p, Vec::new());
    assert!((10..20).contains(&p.life(ME)), "{} life\n{}", p.life(ME), p.log());
}

/// The number that the AI names from 0 to `most` when the script says this about it.
fn names(p: &Position, logic: &str, most: i32) -> Vec<i32> {
    p.game.naming.borrow_mut().logic = Some(logic.to_owned());
    let choices = (0..=most).map(Choice::Number).collect();
    let question = Question::Choose(Wanted::Number);
    let d = Decision { player: ME, question, source: None, choices, min: 1, max: 1, about: None };
    let mut ai = Ai::new(1);
    (0..50).map(|_| ai.decide(&p.game, &d)[0] as i32).collect()
}

#[test]
fn goes_by_what_the_script_says_the_number_is_for() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 4]);
    let all = |p: &Position, logic: &str, most: i32, n: i32| names(p, logic, most).iter().all(|m| *m == n);
    // nothing to lose: as much as possible
    assert!(all(&p, "Max", 7, 7));
    assert!(all(&p, "Min", 7, 0));
    // as many as its permanents
    assert!(all(&p, "Damnation", 99, 4));
    assert!(all(&p, "Vermin", 20, 10));
    assert!(names(&p, "DigACard", 20).iter().all(|n| (1..=4).contains(n)));
    // with three cards to discard, or three damage
    assert!(all(&p, "LoseLife", 3, 0));
    p.game.player_mut(ME).life = 3;
    assert!(all(&p, "LoseLife", 3, 3));
    assert!(all(&p, "Damnation", 99, 2));
    for logic in ["Vermin", "DigACard", "HighestLoseLife", "HighestGetCounter"] {
        assert!(all(&p, logic, 3, 0), "{logic}");
    }
    // no life for blockers while an opponent's creatures could take what is left
    p.game.player_mut(ME).life = 20;
    p.field(YOU, &["Craw Wurm"; 3]);
    assert!(all(&p, "Vermin", 20, 0));
}
