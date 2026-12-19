//! The life-currency estimate: everything valued in life points (`crates/forge-ai/src/life.rs`).

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use common::{ME, Position, YOU};
use forge_ai::Ai;
use forge_ai::eval::{DeckStats, Eval};
use forge_ai::life::{Rates, value};
use forge_engine::Agent;
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;

fn play(p: &mut Position, eval: Eval) {
    let mut ai = Ai::new(7).valuing(eval);
    ai.planning = false;
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(ai), Box::new(Simple::default())];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
}

fn life() -> Eval {
    Eval::Life(Rates::default())
}

fn worth(p: &Position) -> f64 {
    let stats = DeckStats::of(&p.game, ME);
    value(&p.game, ME, &stats, &Rates::default())
}

#[test]
fn holds_a_card_rather_than_casting_something_worthless() {
    for card in ["Ornithopter", "Fog Bank"] {
        let mut p = Position::new();
        p.field(ME, &["Island", "Island", "Island", "Island"]);
        let c = p.hand(ME, &[card])[0];
        play(&mut p, life());
        assert_eq!(p.zone(c), Zone::Hand, "{card}\n{}", p.log());
    }
}

#[test]
fn still_casts_a_creature_that_is_worth_more_than_the_card() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    play(&mut p, life());
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn plays_a_land() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let land = p.hand(ME, &["Forest"])[0];
    play(&mut p, life());
    assert_eq!(p.zone(land), Zone::Battlefield, "{}", p.log());
}

#[test]
fn goes_face_with_burn_when_the_opponent_is_low_and_the_creature_is_minor() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let bolt = p.hand(ME, &["Lightning Bolt"])[0];
    let minor = p.field(YOU, &["Ornithopter"])[0];
    p.game.player_mut(YOU).life = 3;
    play(&mut p, life());
    assert_eq!(p.zone(bolt), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(minor), Zone::Battlefield, "{}", p.log());
    assert!(p.game.winner == Some(Some(ME)) || p.life(YOU) <= 0, "{}", p.log());
}

#[test]
fn values_life_more_when_low() {
    let loss = |from: i32| {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        p.game.player_mut(ME).life = from;
        let before = worth(&p);
        p.game.player_mut(ME).life = from - 3;
        before - worth(&p)
    };
    assert!(loss(4) > 1.5 * loss(18), "{} against {}", loss(4), loss(18));
}

#[test]
fn a_card_in_hand_is_worth_less_than_a_creature_that_attacks() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    p.hand(ME, &["Grizzly Bears"]);
    let held = worth(&p);
    let mut q = Position::new();
    q.field(ME, &["Forest", "Forest", "Grizzly Bears"]);
    assert!(worth(&q) > held + 2.0, "{} against {held}", worth(&q));
}

#[test]
fn does_not_peek_at_the_opponents_hand_or_library() {
    // the same cards in the opponent's hand and library together, in another arrangement
    let make = |hand: &str, library: &[&str]| {
        let mut p = Position::new();
        p.field(ME, &["Forest", "Grizzly Bears"]);
        p.hand(YOU, &[hand]);
        p.put(YOU, Zone::Library, library);
        p
    };
    let mut rest = vec!["Craw Wurm"; 9];
    let mut other = vec!["Lightning Bolt"];
    other.append(&mut rest);
    let mut first = vec!["Craw Wurm"; 10];
    first.truncate(10);
    let a = make("Lightning Bolt", &first);
    let b = make("Craw Wurm", &other);
    let (a, b) = (worth(&a), worth(&b));
    assert!((a - b).abs() < 1e-9, "{a} against {b}");
}
