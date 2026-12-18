//! Trying an action on a copy of the game, as a window does to show a person what it will do before it is taken.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;
use forge_engine::state::Target;
use forge_engine::{Agent, Choice};

#[test]
fn a_tried_spell_shows_what_it_taps_and_triggers_and_leaves_the_game_alone() {
    let mut p = Position::new();
    let mountain = p.field(ME, &["Mountain"])[0];
    let pyromancer = p.field(ME, &["Young Pyromancer"])[0];
    let shock = p.hand(ME, &["Shock"])[0];
    let choices = p.game.priority_choices(ME, false);
    assert!(choices.contains(&Choice::Cast(shock)), "{choices:?}");
    assert!(!p.game.priority_choices(ME, false).iter().any(|c| matches!(c, Choice::MakeMana(..))));
    assert!(p.game.priority_choices(ME, true).contains(&Choice::MakeMana(mountain, 0)));

    let mut copy = p.game.clone();
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Simple::default()), Box::new(Simple::default())];
    assert!(copy.try_action(&mut agents, ME, &Choice::Cast(shock)).expect("tried"));
    // Shock, and above it what it triggered
    assert_eq!(copy.stack.len(), 2);
    assert_eq!(copy.stack[0].spell, Some(shock));
    assert!(matches!(copy.stack[0].steps[0].targets[..], [Target::Player(YOU)] | [Target::Card(_)]));
    assert!(copy.stack[1].trigger.is_some());
    assert_eq!(copy.stack[1].ctx.source.obj.id, pyromancer);
    assert!(copy.card(mountain).tapped);
    // nothing resolved
    assert_eq!(copy.player(YOU).life, 20);

    assert!(p.game.stack.is_empty());
    assert!(!p.game.card(mountain).tapped);
    assert_eq!(p.game.card(shock).zone, Zone::Hand);
}

#[test]
fn what_cannot_be_paid_is_not_done() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let shock = p.hand(ME, &["Shock"])[0];
    let mut copy = p.game.clone();
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Simple::default()), Box::new(Simple::default())];
    assert!(!copy.try_action(&mut agents, ME, &Choice::Cast(shock)).expect("tried"));
}
