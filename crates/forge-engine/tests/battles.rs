//! Battles: who can attack and block for them, and what becomes of them.

mod common;

use common::{ME, Position, THIRD, YOU};
use forge_engine::rules::{CounterKind, Face, Zone};
use forge_engine::state::CardId;

const LANDS: &[&str] = &["Mountain", "Mountain", "Forest", "Forest", "Plains", "Island", "Swamp", "Swamp"];

/// I have cast a Siege with three defense, and YOU protect it.
fn with_siege(moves: &[&str]) -> (Position, CardId) {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    let siege = p.hand(ME, &["Invasion of Zendikar"])[0];
    p.moves(ME, &["cast Invasion of Zendikar"]);
    p.moves(ME, moves);
    (p, siege)
}

fn defense(p: &Position, id: CardId) -> i32 {
    p.game.card(id).counters.iter().find(|(k, _)| *k == CounterKind::Defense).map_or(0, |(_, n)| *n)
}

#[test]
fn a_siege_enters_with_its_defense_and_an_opponent_protects_it() {
    let (mut p, siege) = with_siege(&[]);
    p.run(1);
    assert_eq!((p.zone(siege), defense(&p, siege)), (Zone::Battlefield, 3), "{}", p.log());
    assert_eq!(p.game.card(siege).marks.protector, Some(YOU), "{}", p.log());
}

#[test]
fn its_controller_attacks_it_and_casts_its_back_when_it_is_defeated() {
    let (mut p, siege) = with_siege(&["attack Craw Wurm at Invasion of Zendikar", "cast Awakened Skyclave"]);
    p.field(ME, &["Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(siege), p.game.card(siege).face), (Zone::Battlefield, Face::Backside), "{}", p.log());
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert!(p.board(ME).contains(&"Awakened Skyclave"), "{}", p.log());
}

#[test]
fn a_defeated_siege_stays_in_exile_if_its_back_is_not_cast() {
    let (mut p, siege) = with_siege(&["main2", "cast Lightning Bolt", "Invasion of Zendikar"]);
    p.field(ME, &["Mountain", "Mountain"]);
    p.hand(ME, &["Lightning Bolt"]);
    p.run(1);
    assert_eq!(p.zone(siege), Zone::Exile, "{}", p.log());
}

#[test]
fn its_protector_blocks_for_it() {
    let (mut p, siege) = with_siege(&["attack Craw Wurm at Invasion of Zendikar"]);
    p.field(ME, &["Craw Wurm"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(YOU, &["Grizzly Bears blocks Craw Wurm"]);
    p.run(1);
    assert_eq!((defense(&p, siege), p.zone(bear)), (3, Zone::Graveyard), "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened")]
fn its_protector_cannot_attack_it() {
    let (mut p, _) = with_siege(&[]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(YOU, &["attack Craw Wurm at Invasion of Zendikar"]);
    p.run(2);
}

#[test]
fn a_siege_that_its_controller_protects_gets_another_protector() {
    let (mut p, siege) = with_siege(&[]);
    p.run(1);
    p.game.card_mut(siege).marks.protector = Some(ME);
    p.run(1);
    assert_eq!(p.game.card(siege).marks.protector, Some(YOU), "{}", p.log());
    p.game.card_mut(siege).marks.protector = None;
    p.run(1);
    assert_eq!(p.game.card(siege).marks.protector, Some(YOU), "{}", p.log());
}

#[test]
fn a_battle_without_defense_is_put_into_the_graveyard() {
    let (mut p, siege) = with_siege(&[]);
    p.run(1);
    // nothing was removed, so it was not defeated
    p.game.card_mut(siege).counters.clear();
    p.run(1);
    assert_eq!(p.zone(siege), Zone::Graveyard, "{}", p.log());
}

/// Three players. I cast a siege, and the third player protects it.
fn with_third(moves: &[&str]) -> (Position, CardId) {
    let mut p = Position::with_players(3);
    p.field(ME, LANDS);
    p.field(ME, &["Craw Wurm"]);
    let siege = p.hand(ME, &["Invasion of Zendikar"])[0];
    p.moves(ME, &["cast Invasion of Zendikar", "third"]);
    p.moves(ME, moves);
    (p, siege)
}

#[test]
fn of_three_players_only_the_protector_blocks() {
    let (mut p, siege) = with_third(&["attack Craw Wurm at Invasion of Zendikar"]);
    let bystander = p.field(YOU, &["Grizzly Bears"])[0];
    let blocker = p.field(THIRD, &["Grizzly Bears"])[0];
    p.moves(THIRD, &["Grizzly Bears blocks Craw Wurm"]);
    p.run(1);
    assert_eq!(p.game.card(siege).marks.protector, Some(THIRD), "{}", p.log());
    assert_eq!((p.zone(bystander), p.zone(blocker)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    assert_eq!(defense(&p, siege), 3, "{}", p.log());
}

#[test]
fn somebody_else_can_attack_it_too() {
    let (mut p, siege) = with_third(&[]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(YOU, &["attack Craw Wurm at Invasion of Zendikar"]);
    p.run(2);
    assert!(defense(&p, siege) < 3, "{}", p.log());
    assert_eq!((p.life(ME), p.life(THIRD)), (20, 20), "{}", p.log());
}

#[test]
fn another_player_protects_it_when_the_protector_has_lost() {
    let (mut p, siege) = with_third(&[]);
    p.run(1);
    p.game.player_mut(THIRD).life = 0;
    p.run(1);
    assert!(p.game.player(THIRD).lost, "{}", p.log());
    assert_eq!(p.game.card(siege).marks.protector, Some(YOU), "{}", p.log());
}

#[test]
fn melee_counts_players_and_not_battles() {
    let (mut p, _) = with_siege(&["attack Craw Wurm at Invasion of Zendikar", "attack Deputized Protester"]);
    p.field(ME, &["Deputized Protester", "Craw Wurm"]);
    p.run(1);
    assert!(p.log().contains("deals 3 damage to you"), "{}", p.log());
}
