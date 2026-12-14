//! Where a card really is: `inRealZone`. Java asks the card itself, or a copy that it made of it earlier, which says
//! where the card was then.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Zone};

/// Java: `Player.playLand` keeps a copy from before the land moves.
#[test]
fn a_land_played_from_exile_counts_as_that() {
    for plays in [true, false] {
        let mut p = Position::new();
        p.field(ME, &["Visions of Phyrexia"]);
        p.moves(ME, &["play Forest"][..usize::from(plays)]);
        p.run(1);
        let made = p.board(ME).iter().filter(|n| n.to_lowercase().contains("powerstone")).count();
        assert_eq!(made, usize::from(!plays), "{}", p.log());
    }
}

#[test]
fn a_land_played_from_the_graveyard_was_not_in_the_hand() {
    for from in [Zone::Graveyard, Zone::Hand] {
        let mut p = Position::new();
        p.field(ME, &["Spider-Man 2099", "Crucible of Worlds"]);
        p.put(ME, from, &["Forest"]);
        p.moves(ME, &["play Forest"]);
        if from == Zone::Graveyard {
            p.moves(ME, &["then you"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), if from == Zone::Graveyard { 18 } else { 20 }, "{}", p.log());
    }
}

/// What became a creature only through the counters is one by the time that is asked.
#[test]
fn counters_on_what_they_make_a_creature_are_noticed() {
    for (charge, noticed) in [(4, true), (1, false)] {
        let mut p = Position::new();
        p.field(ME, &["Rikku, Resourceful Guardian", "Grizzly Bears"]);
        let ship = p.field(ME, &["Monoist Gravliner"])[0];
        p.game.card_mut(ship).counters = vec![(CounterKind::Named("CHARGE".into()), charge)];
        p.moves(ME, &["use Monoist Gravliner", "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.log().contains("Rikku, Resourceful Guardian triggers"), noticed, "{}", p.log());
    }
}

#[test]
fn a_spell_at_a_permanent_is_turned_aside() {
    let mut p = Position::new();
    let bear = p.field(ME, &["Island", "Viscera Seer", "Grizzly Bears"])[2];
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Turn Aside"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Turn Aside"]);
    p.run(2);
    assert_eq!(p.zone(bear), Zone::Battlefield, "{}", p.log());
}

/// A target that has left is where it went, so the spell does not target a permanent any more.
#[test]
#[should_panic(expected = "never happened: [\"cast Turn Aside\"]")]
fn a_target_that_left_is_no_permanent() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Viscera Seer", "Grizzly Bears"]);
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Turn Aside"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.moves(ME, &["respond", "use Viscera Seer", "Grizzly Bears", "cast Turn Aside"]);
    p.run(2);
}
