//! Mechanics of digital cards, and others that Forge's AI does not use much.

mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;

#[test]
fn intensity_grows_wherever_the_cards_are() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Static Discharge", "Static Discharge"]);
    p.moves(ME, &["cast Static Discharge", "you", "cast Static Discharge", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 3 - 4, "{}", p.log());
}

#[test]
fn double_team_makes_another_one_without_it() {
    let mut p = Position::new();
    let rouser = p.field(ME, &["Genasi Rabble-Rouser"])[0];
    p.moves(ME, &["attack Genasi Rabble-Rouser"]);
    p.run(1);
    let made = p.game.player(ME).hand.iter().copied().find(|id| p.game.name(*id) == "Genasi Rabble-Rouser");
    let made = made.unwrap_or_else(|| panic!("{}", p.log()));
    assert!(p.game.card(made).rules.triggers.is_empty() && p.game.card(rouser).rules.triggers.is_empty());
    // it attacks again, and nothing happens
    p.moves(ME, &["attack Genasi Rabble-Rouser"]);
    p.run(2);
    assert_eq!(p.log().matches("makes Genasi").count(), 1, "{}", p.log());
}

#[test]
fn a_leyline_begins_the_game_on_the_battlefield() {
    for (answer, zone) in [("Leyline of Sanctity", Zone::Battlefield), ("nothing", Zone::Hand)] {
        let mut p = Position::new();
        let leyline = p.hand(YOU, &["Leyline of Sanctity"])[0];
        p.moves(YOU, &[answer]);
        p.run(1);
        assert_eq!(p.zone(leyline), zone, "{}", p.log());
    }
}

#[test]
fn populate_copies_a_token() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Krenko's Command", "Wake the Reflections"]);
    p.moves(ME, &["cast Krenko's Command", "cast Wake the Reflections"]);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Goblin Token").count(), 3, "{}", p.log());
}

#[test]
fn everybody_gets_back_what_they_own() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Homeward Path"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Serra Angel", "main2", "use Homeward Path"]);
    p.run(1);
    assert_eq!(p.game.card(angel).controller, YOU, "{}", p.log());
}

#[test]
fn only_so_many_untap() {
    let mut p = Position::new();
    p.field(ME, &["Winter Orb"]);
    let lands = p.field(YOU, &["Island", "Forest", "Plains"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    lands.iter().chain([&bear]).for_each(|id| p.game.card_mut(*id).tapped = true);
    p.moves(YOU, &["Forest"]);
    p.run(2);
    let tapped: Vec<_> = lands.iter().chain([&bear]).map(|id| p.game.card(*id).tapped).collect();
    assert_eq!(tapped, [true, false, true, false], "{}", p.log());
}

#[test]
fn some_need_company() {
    let mut p = Position::new();
    p.field(ME, &["Mogg Flunkies"]);
    p.moves(ME, &["attack Mogg Flunkies"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["attack Mogg Flunkies", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(YOU), 20 - 3 - 2, "{}", p.log());
}

#[test]
fn legends_band_together() {
    for (cathedral, life) in [(&["Cathedral of Serra"][..], 20), (&[], 15)] {
        let mut p = Position::new();
        p.field(ME, cathedral);
        p.field(ME, &["Isamaru, Hound of Konda", "Torsten Von Ursus"]);
        p.field(YOU, &["Giant Spider"]);
        p.moves(ME, &["attack Isamaru, Hound of Konda", "attack Torsten Von Ursus", "Torsten Von Ursus"]);
        p.moves(YOU, &["Giant Spider blocks Isamaru, Hound of Konda"]);
        p.run(1);
        // a band is blocked as one
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}
