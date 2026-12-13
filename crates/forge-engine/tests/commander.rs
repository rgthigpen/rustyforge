//! Commanders, and games with more than two players. What is right is whatever Forge does.

mod common;

use common::{ME, Position, THIRD, YOU, rules};
use forge_engine::Outcome;
use forge_engine::rules::{Kw, Zone};

const PLAINS: &[&str] = &["Plains"; 8];

#[test]
fn a_commander_costs_more_each_time() {
    let mut p = Position::new();
    p.field(ME, &PLAINS[..4]);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    assert_eq!(p.life(ME), 40);
    // it costs {W}, then {2}{W}; with 4 lands that is all
    p.moves(ME, &["cast Isamaru, Hound of Konda", "yes", "cast Isamaru, Hound of Konda"]);
    p.moves(YOU, &["main1", "cast Murder", "Isamaru, Hound of Konda"]);
    p.run(1);
    assert_eq!((p.zone(dog), p.game.card(dog).commander_casts), (Zone::Battlefield, 2), "{}", p.log());
    let lands = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Plains");
    assert!(lands.into_iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn a_commander_can_stay_in_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    p.moves(ME, &["cast Isamaru, Hound of Konda", "no"]);
    p.moves(YOU, &["main2", "cast Murder", "Isamaru, Hound of Konda"]);
    p.run(3);
    // nobody asks again
    assert_eq!(p.zone(dog), Zone::Graveyard, "{}", p.log());
}

#[test]
fn damage_by_one_commander_adds_up() {
    let mut p = Position::new();
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    p.game.add_commanders(YOU, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.field(ME, PLAINS);
    p.game.player_mut(YOU).commander_damage.push((dog, 19));
    p.moves(ME, &["cast Isamaru, Hound of Konda", "attack Isamaru, Hound of Konda"]);
    assert_eq!(p.run(3), Outcome::Finished(Some(ME)), "{}", p.log());
    assert_eq!(p.life(YOU), 38);
}

#[test]
fn lieutenants_look_for_your_commander() {
    let mut p = Position::new();
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let angel = p.field(ME, &["Angelic Field Marshal"])[0];
    let size = |p: &Position| (p.game.card(angel).now.power, p.game.has(angel, Kw::Vigilance));
    assert_eq!(size(&p), (3, false));
    p.moves(ME, &["cast Isamaru, Hound of Konda"]);
    p.run(1);
    assert_eq!(size(&p), (5, true), "{}", p.log());
}

#[test]
fn myriad_attacks_everybody_else() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    p.field(ME, &["Blade of Selves", "Craw Wurm"]);
    p.moves(ME, &["use Blade of Selves", "Craw Wurm", "attack Craw Wurm", "yes"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(THIRD)), (14, 14), "{}", p.log());
    // the copy is gone after combat
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Craw Wurm").count(), 1, "{}", p.log());
}

#[test]
fn a_goaded_creature_attacks_somebody_else() {
    let mut p = Position::with_players(3);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Island", "Island", "Island"]);
    p.hand(ME, &["Psychic Impetus"]);
    p.moves(ME, &["cast Psychic Impetus", "Grizzly Bears"]);
    p.run(2);
    assert_eq!((p.life(ME), p.life(THIRD)), (20, 16), "{}", p.log());
    assert!(p.game.card(bear).tapped);
}

#[test]
fn what_a_player_owns_leaves_with_them() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Island", "Island", "Island", "Island"]);
    let angel = p.field(THIRD, &["Serra Angel"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.game.card(angel).controller, ME, "{}", p.log());
    p.game.player_mut(THIRD).life = 0;
    p.run(1);
    assert_eq!(p.zone(angel), Zone::Nowhere, "{}", p.log());
    assert!(!p.game.player(ME).lost && !p.game.player(YOU).lost);
}
