//! How long a game takes with a crowd on the table: thousands of tokens.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use std::time::Instant;

use common::{ME, Position, YOU};
use forge_engine::decide::{Agent, Choice, Decision, Question};
use forge_engine::state::Game;

/// Attacks with everything, blocks the first attacker with everything, passes otherwise; tells how long each
/// question waited since the last.
struct Crowd(Instant);

impl Agent for Crowd {
    fn decide(&mut self, _g: &Game, d: &Decision) -> Vec<usize> {
        let since = self.0.elapsed();
        if since.as_millis() > 20 {
            eprintln!("  {:?} before {:?} ({} choices)", since, d.question, d.choices.len());
        }
        let answer = match d.question {
            Question::Attack => {
                let mut seen = std::collections::HashSet::new();
                (0..d.choices.len())
                    .filter(|i| matches!(d.choices[*i], Choice::Attack(id, _) if seen.insert(id)))
                    .collect()
            }
            Question::Block(_) => vec![0],
            _ => vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)]
                .into_iter()
                .take(d.max.max(d.min))
                .collect(),
        };
        self.0 = Instant::now();
        answer
    }
}

/// `CROWD=2000 cargo test --release --test crowd -- --ignored --nocapture`
#[test]
#[ignore = "a measure, not a check"]
fn a_crowd_of_squirrels() {
    let n: usize = std::env::var("CROWD").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
    let mut p = Position::new();
    p.field(ME, &vec!["g_1_1_squirrel"; n]);
    p.field(YOU, &vec!["g_1_1_squirrel"; n / 4]);
    p.run(1);
    let t = Instant::now();
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Crowd(Instant::now())), Box::new(Crowd(Instant::now()))];
    let until = p.game.turn + 2;
    p.game.resume(&mut agents, until).unwrap();
    eprintln!("{n} against {}: two turns of attacks in {:?}", n / 4, t.elapsed());
}

/// `CROWD=2000 cargo test --release --test crowd -- --ignored --nocapture`
#[test]
#[ignore = "a measure, not a check"]
fn the_crowd_doubles() {
    let n: usize = std::env::var("CROWD").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
    let mut p = Position::with_players(4);
    p.field(ME, &["Forest"; 8]);
    p.field(ME, &["The Unbeatable Squirrel Girl"]);
    p.field(ME, &vec!["g_1_1_squirrel"; n]);
    let t = Instant::now();
    p.moves(ME, &["use The Unbeatable Squirrel Girl"]);
    p.run(1);
    eprintln!("{} squirrels made with {n} on the table, and the turn over: {:?}", n + 1, t.elapsed());
    let t = Instant::now();
    p.game.check().unwrap();
    eprintln!("  of which the test's own check of the game: about {:?}", t.elapsed());
}

/// Tokens that come with an ability of their own are each looked at, however many of them are made together: four
/// that enter at once each see the three others.
#[test]
fn tokens_made_together_each_see_the_others_enter() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Welcome Party"]);
    p.moves(ME, &["cast Welcome Party"]);
    let before = p.life(ME);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|c| **c == "t_1_1_welcomer").count(), 4, "{}", p.log());
    assert_eq!(p.life(ME) - before, 12, "{}", p.log());
}
