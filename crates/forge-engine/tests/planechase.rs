//! Planechase: the planar deck, the plane that is face up, the planar die.

#[allow(dead_code)]
mod common;

use common::*;
use forge_engine::rules::Zone;
use forge_engine::state::CardId;

/// Two players with planar decks, in a game of Planechase. `me` goes first.
fn table(mine: &[&str], yours: &[&str]) -> (Position, Vec<CardId>, Vec<CardId>) {
    let mut p = Position::new();
    p.game.planechase = true;
    let a = p.put(ME, Zone::PlanarDeck, mine);
    let b = p.put(YOU, Zone::PlanarDeck, yours);
    (p, a, b)
}

fn command(p: &Position, who: forge_engine::PlayerId) -> Vec<&str> {
    p.game.player(who).command.iter().map(|id| p.game.name(*id)).collect()
}

/// How many cards are left in the library of the first player after a turn in which the die is not rolled.
fn cards_left() -> usize {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    p.run(1);
    p.game.player(ME).library.len()
}

#[test]
fn the_first_plane_is_face_up_and_everybody_has_the_planar_die() {
    let (mut p, mine, _) = table(&["Akoum", "Plain Plane"], &["Plain Plane"]);
    p.run(1);
    assert_eq!(p.zone(mine[0]), Zone::Command, "{}", p.log());
    assert_eq!(p.game.active_planes(), [mine[0]]);
    assert_eq!(p.game.player(ME).planar_deck, [mine[1]]);
    assert!(command(&p, ME).contains(&"Planar Dice"));
    assert!(command(&p, YOU).contains(&"Planar Dice"));
    assert_eq!(p.zone(p.game.player(YOU).planar_deck[0]), Zone::PlanarDeck);
}

#[test]
fn phenomena_on_top_of_the_deck_go_to_the_bottom_before_the_first_plane() {
    let (mut p, mine, _) = table(&["Chaotic Aether", "Interplanar Tunnel", "Akoum"], &[]);
    p.run(1);
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.game.player(ME).planar_deck, [mine[0], mine[1]]);
}

#[test]
fn nothing_is_there_in_a_game_without_planechase() {
    let mut p = Position::new();
    p.put(ME, Zone::PlanarDeck, &["Akoum"]);
    p.run(1);
    assert!(p.game.active_planes().is_empty());
    assert!(!command(&p, ME).contains(&"Planar Dice"));
}

#[test]
fn the_first_roll_of_a_turn_is_free_and_each_one_after_it_costs_one_more() {
    let (mut p, _, _) = table(&["Plain Plane", "Plain Plane", "Plain Plane", "Plain Plane"], &["Plain Plane"]);
    p.field(ME, &["Mountain"; 3]);
    // blank, blank, blank
    planar_rolls(&[2, 3, 4]);
    p.moves(ME, &["main1", "use Planar Dice", "use Planar Dice", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.game.player(ME).rolls, 3, "{}", p.log());
    // nothing for the first, one for the second and two for the third
    assert!(p.game.battlefield.iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn the_planeswalker_symbol_makes_the_roller_planeswalk_and_what_was_there_goes_to_the_bottom() {
    let (mut p, mine, _) = table(&["Akoum", "Plain Plane", "Plain Plane"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.zone(mine[0]), Zone::PlanarDeck, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::Command);
    assert_eq!(p.game.player(ME).planar_deck, [mine[2], mine[0]]);
    assert_eq!(p.game.active_planes(), [mine[1]]);
    assert_eq!(p.game.player(ME).planeswalked_to, [mine[1]]);
    // it was walked to, and left, in this turn: only the arrival gains 1 life
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

#[test]
fn leaving_a_plane_triggers_its_abilities() {
    let (mut p, _, _) = table(&["Plain Plane", "Akoum"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.life(ME), 19, "lost 1 for leaving, gained nothing at Akoum\n{}", p.log());
}

#[test]
fn chaos_triggers_the_chaos_abilities_of_the_plane() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    // 3 for chaos, and a card for rolling the die
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert_eq!(p.game.player(ME).library.len(), cards_left() - 1, "{}", p.log());
}

#[test]
fn a_blank_does_nothing_but_the_die_was_rolled() {
    let (mut p, _, _) = table(&["Plain Plane", "Akoum"], &[]);
    planar_rolls(&[5]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    assert_eq!(p.game.player(ME).library.len(), cards_left() - 1, "drew for the roll\n{}", p.log());
}

#[test]
fn the_roll_is_a_special_action_for_the_player_who_may_cast_a_sorcery() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    planar_rolls(&[5]);
    p.run(1);
    // `me` did nothing and so rolled nothing
    assert_eq!(p.game.player(ME).rolls, 0);
    // never in the other player's turn, though it is offered to nobody then
    let offers: Vec<_> =
        p.offered.borrow().iter().filter(|(who, text)| *who == YOU && text.contains("Planar Dice")).cloned().collect();
    assert!(offers.is_empty(), "{offers:?}");
}

#[test]
fn a_phenomenon_is_met_and_left_again() {
    let (mut p, mine, _) = table(&["Plain Plane", "Chaotic Aether", "Akoum"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    // Chaotic Aether's effect planeswalks away at once, to Akoum, and the phenomenon goes to the bottom
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::PlanarDeck, "{}", p.log());
}

#[test]
fn the_planeswalk_can_be_replaced_by_chaos_for_the_whole_turn_cycle_by_fixed_point_in_time() {
    let (mut p, mine, _) = table(&["Plain Plane", "Fixed Point in Time", "Akoum"], &[]);
    planar_rolls(&[0, 0]);
    p.moves(ME, &["main1", "use Planar Dice", "use Planar Dice"]);
    p.field(ME, &["Mountain"]);
    p.run(1);
    // the first roll walks to the phenomenon, which walks on to Akoum; the second is chaos instead
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::PlanarDeck, "{}", p.log());
}

#[test]
fn the_plane_belongs_to_whoever_has_the_turn() {
    let (mut p, mine, _) = table(&["Akoum"], &["Plain Plane"]);
    p.run(1);
    assert_eq!(p.game.card(mine[0]).controller, YOU, "the next turn is theirs");
    p.run(1);
    assert_eq!(p.game.card(mine[0]).controller, ME);
}

#[test]
fn a_plane_owner_who_loses_takes_the_plane_with_them() {
    let mut p = Position::with_players(3);
    p.game.planechase = true;
    let mine = p.put(ME, Zone::PlanarDeck, &["Akoum"]);
    let yours = p.put(YOU, Zone::PlanarDeck, &["Plain Plane", "Plain Plane"]);
    p.put(THIRD, Zone::PlanarDeck, &["Plain Plane"]);
    p.concedes_when(ME, |g| g.turn >= 2);
    p.run(2);
    assert_eq!(p.zone(mine[0]), Zone::Nowhere, "{}", p.log());
    // and whoever has the turn turns up the top card of their planar deck
    assert_eq!(p.zone(yours[0]), Zone::Command, "{}", p.log());
}
