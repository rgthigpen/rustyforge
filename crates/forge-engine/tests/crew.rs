//! Creatures that are tapped for their power to crew, saddle or station something, and suspected ones.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Zone};

fn charge() -> CounterKind {
    CounterKind::Named("CHARGE".into())
}

#[test]
fn a_mount_knows_who_saddled_it() {
    let mut p = Position::new();
    p.field(ME, &["Giant Beaver"]);
    let bears = p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["use Giant Beaver", "Grizzly Bears", "Grizzly Bears", "attack Giant Beaver", "Grizzly Bears"]);
    p.run(1);
    let counters: Vec<_> = bears.iter().map(|id| p.game.snap(*id).counters(&CounterKind::P1P1)).collect();
    // the one that stayed untapped could not be chosen
    assert_eq!(counters.iter().sum::<i32>(), 1, "{}", p.log());
    assert_eq!(counters[2], 0, "{}", p.log());
    assert_eq!(p.life(YOU), 16);
}

#[test]
fn some_creatures_crew_with_more_than_their_power() {
    // 2/1, but as if its power were 2 greater, which is just enough for crew 4
    let mut p = Position::new();
    p.field(ME, &["Mighty Servant of Leuk-o", "Hotshot Mechanic"]);
    p.moves(ME, &["use Mighty Servant of Leuk-o", "Hotshot Mechanic", "attack Mighty Servant of Leuk-o"]);
    p.run(1);
    // only two creatures together make it draw cards
    assert_eq!((p.life(YOU), p.game.player(ME).drawn), (14, 0), "{}", p.log());
}

#[test]
fn a_vehicle_crewed_by_two_notices() {
    let mut p = Position::new();
    p.field(ME, &["Mighty Servant of Leuk-o", "Grizzly Bears", "Gearshift Ace"]);
    let moves = ["use Mighty Servant of Leuk-o", "Grizzly Bears", "Gearshift Ace", "attack Mighty Servant of Leuk-o"];
    p.moves(ME, &moves);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(ME).drawn), (14, 2), "{}", p.log());
}

/// Crewed in the turn of the one who attacks, a Vehicle is a creature until the turn ends, and blocks.
#[test]
fn a_vehicle_crewed_in_their_turn_blocks() {
    let mut p = Position::new();
    p.run(1);
    p.field(ME, &["Mighty Servant of Leuk-o", "Grizzly Bears", "Gearshift Ace"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(
        ME,
        &[
            "use Mighty Servant of Leuk-o",
            "Grizzly Bears",
            "Gearshift Ace",
            "Mighty Servant of Leuk-o blocks Grizzly Bears",
        ],
    );
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    assert!(p.log().contains("blocks"), "{}", p.log());
}

#[test]
fn a_station_becomes_a_creature_at_its_level() {
    let mut p = Position::new();
    let ship = p.field(ME, &["Pinnacle Kill-Ship"])[0];
    p.field(ME, &["Giant Beaver", "Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["use Pinnacle Kill-Ship", "Giant Beaver", "use Pinnacle Kill-Ship", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.snap(ship).counters(&charge()), 6, "{}", p.log());
    assert!(!p.game.card(ship).rules.is(forge_cards::CoreType::Creature));
    // {T} is no part of it, so it can attack in the turn it becomes a creature
    p.run(1);
    p.moves(ME, &["use Pinnacle Kill-Ship", "Grizzly Bears", "attack Pinnacle Kill-Ship"]);
    p.run(1);
    assert_eq!(p.life(YOU), 13, "{}", p.log());
}

#[test]
fn suspected_creatures_have_menace_and_cannot_block() {
    let mut p = Position::new();
    let lizard = p.field(ME, &["Rubblebelt Braggart"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    // one blocker is not enough against menace
    p.moves(ME, &["attack Rubblebelt Braggart", "yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 15, "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert!(p.game.snap(lizard).marks.suspected);
    // until something says that it no longer is
    p.field(ME, &["Plains", "Plains", "Plains", "Plains", "Plains"]);
    p.hand(ME, &["Absolving Lammasu"]);
    p.moves(ME, &["cast Absolving Lammasu"]);
    p.run(1);
    assert!(!p.game.snap(lizard).marks.suspected, "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["Rubblebelt Braggart blocks Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert!(p.game.player(YOU).graveyard.iter().any(|id| p.game.name(*id) == "Grizzly Bears"));
    assert_eq!(p.zone(lizard), Zone::Battlefield);
}

#[test]
fn a_borg_takes_creatures_from_graveyards() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 6]);
    let bears = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Borg Queen, Perfection Manifest"]);
    p.moves(ME, &["cast Borg Queen, Perfection Manifest", "Grizzly Bears"]);
    p.run(1);
    let card = p.game.snap(bears);
    assert_eq!((card.zone, card.controller), (Zone::Battlefield, ME), "{}", p.log());
    // a counter, and the Queen gives it 2 more power
    assert_eq!((card.now.power, card.now.toughness), (5, 3), "{}", p.log());
    assert!(card.types().has_subtype("Borg") && !card.types().has_subtype("Bear"));
    assert!(card.types().is(forge_cards::CoreType::Artifact));
}
