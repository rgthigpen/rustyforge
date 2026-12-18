//! Play-outs: the AI plays its options out on copies and takes the one that wins most often.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use std::time::Duration;

use common::{ME, Position, YOU};
use forge_ai::Ai;
use forge_ai::playout::{Alloc, Config};
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;
use forge_engine::{Agent, Decision, Game, Question};

/// Play-outs by counting, not by the clock: the same every time.
fn on(horizon: u32) -> Config {
    Config { on: true, horizon, budget: Duration::ZERO, cap: 16, ..Config::default() }
}

fn ai(config: Config) -> Ai {
    let mut ai = Ai::new(7);
    ai.planning = false;
    ai.playouts = config;
    ai
}

/// Plays `turns` turns with the AI for me and the simple player for you.
fn play(p: &mut Position, turns: u32, config: Config) {
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(ai(config)), Box::new(Simple::default())];
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
}

#[test]
fn counters_a_spell_that_is_lethal() {
    for horizon in [0, 2] {
        let mut p = Position::new();
        p.field(ME, &["Island", "Island"]);
        p.field(YOU, &["Mountain"]);
        let counter = p.hand(ME, &["Counterspell"])[0];
        let bolt = p.hand(YOU, &["Lightning Bolt"])[0];
        p.game.player_mut(ME).life = 3;
        play(&mut p, 2, on(horizon));
        assert_eq!(p.zone(counter), Zone::Graveyard, "horizon {horizon}\n{}", p.log());
        assert_eq!(p.zone(bolt), Zone::Graveyard);
        assert_eq!(p.life(ME), 3, "horizon {horizon}\n{}", p.log());
    }
}

/// Their harmless spell now, and a threat that is in the library of every opponent's deck.
fn hold_position() -> (Position, forge_engine::state::CardId, forge_engine::state::CardId) {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.field(YOU, &["Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    let counter = p.hand(ME, &["Counterspell"])[0];
    let bears = p.hand(YOU, &["Grizzly Bears"])[0];
    p.put(YOU, Zone::Library, &["Craw Wurm"; 80]);
    (p, counter, bears)
}

#[test]
fn holds_a_counterspell_when_a_bigger_threat_is_likely_later() {
    let (mut p, counter, bears) = hold_position();
    play(&mut p, 2, on(2));
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.zone(counter), Zone::Hand, "{}", p.log());
}

#[test]
fn counters_the_same_spell_when_nothing_better_is_coming() {
    // the same, but the library holds only lands: this is the best spell they will ever cast
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.field(YOU, &["Forest", "Forest"]);
    let counter = p.hand(ME, &["Counterspell"])[0];
    let giant = p.hand(YOU, &["Craw Wurm"])[0];
    p.field(YOU, &["Forest", "Forest", "Forest", "Forest"]);
    play(&mut p, 2, on(2));
    assert_eq!(p.zone(counter), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
}

/// The triggers of two creatures when a third comes in: one gains 5 life, the other hits for the life total.
fn triggers(gain_first: bool) -> Position {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    let names: [&str; 2] =
        if gain_first { ["Cleric of Plenty", "Fortune Striker"] } else { ["Fortune Striker", "Cleric of Plenty"] };
    p.field(ME, &names);
    p.hand(ME, &["Grizzly Bears"]);
    p.game.player_mut(ME).life = 17;
    p
}

#[test]
fn puts_lifegain_before_the_damage_that_counts_life() {
    for gain_first in [true, false] {
        let mut p = triggers(gain_first);
        play(&mut p, 1, on(0));
        assert_eq!(p.life(ME), 22, "gain first: {gain_first}\n{}", p.log());
        assert_eq!(p.game.winner, Some(Some(ME)), "gain first: {gain_first}\n{}", p.log());
    }
}

#[test]
fn the_usual_order_of_triggers_is_wrong_for_one_of_the_layouts() {
    // so that the test above shows something: without play-outs one of the two does not win
    let wins: Vec<bool> = [true, false]
        .into_iter()
        .map(|gain_first| {
            let mut p = triggers(gain_first);
            play(&mut p, 1, Config { on: false, ..on(0) });
            p.game.winner == Some(Some(ME))
        })
        .collect();
    assert!(wins.contains(&false), "{wins:?}");
}

/// The same decision twice, for a game and the AI that it is given.
fn decide(g: &Game, config: Config) -> (Vec<usize>, Option<Vec<(f64, usize)>>) {
    let mut a = ai(config);
    a.keep_report = true;
    let choices = g.priority_choices(ME, false);
    let d = Decision { player: ME, question: Question::Priority, source: None, choices, min: 1, max: 1, about: None };
    let answer = a.decide(g, &d);
    (answer, a.found.clone().map(|f| f.values))
}

fn open_position(reverse: bool, swap: bool) -> Game {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Hill Giant", "Lightning Bolt"]);
    p.field(YOU, &["Grizzly Bears"]);
    let yours = p.hand(YOU, &["Grizzly Bears", "Hill Giant"]);
    p.put(YOU, Zone::Library, &["Craw Wurm", "Hill Giant", "Shock"]);
    let mut g = p.game;
    if reverse {
        g.player_mut(ME).library.reverse();
        g.player_mut(YOU).library.reverse();
    }
    if swap {
        // one of their cards in hand and one in the library change places
        let top = g.player(YOU).library[0];
        let at = g.player(YOU).hand.iter().position(|c| *c == yours[0]).expect("held");
        g.player_mut(YOU).hand[at] = top;
        g.player_mut(YOU).library[0] = yours[0];
        g.card_mut(top).zone = Zone::Hand;
        g.card_mut(yours[0]).zone = Zone::Library;
    }
    g
}

#[test]
fn plays_out_without_looking_at_what_it_may_not_know() {
    let plain = decide(&open_position(false, false), on(2));
    assert!(plain.1.is_some(), "it did not play anything out");
    assert_eq!(plain, decide(&open_position(true, false), on(2)));
    assert_eq!(plain, decide(&open_position(false, true), on(2)));
    assert_eq!(plain, decide(&open_position(true, true), on(2)));
}

#[test]
fn plays_out_the_same_way_with_the_same_seed() {
    let a = decide(&open_position(false, false), on(2));
    let b = decide(&open_position(false, false), on(2));
    assert_eq!(a, b);
    let ucb = Config { alloc: Alloc::Ucb, ..on(2) };
    assert_eq!(decide(&open_position(false, false), ucb), decide(&open_position(false, false), ucb));
}

#[test]
fn does_not_play_out_when_it_is_off() {
    let (answer, found) = decide(&open_position(false, false), Config { on: false, ..on(2) });
    assert!(!answer.is_empty());
    assert!(found.is_none());
}
