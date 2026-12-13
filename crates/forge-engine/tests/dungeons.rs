//! Dungeons, the initiative and incubating.

mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Zone};

const LANDS: &[&str] = &["Plains", "Plains", "Plains", "Swamp", "Swamp"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

/// Java: `VentureEffect.ventureIntoDungeon`. The last room is only left once its ability is gone.
#[test]
fn a_dungeon_is_walked_room_by_room_and_then_completed() {
    let mut p = with_lands();
    p.field(ME, &["Delver", "Dungeon Crawler"]);
    let tunnels = "Mine Tunnels — You gain 100 life.  (Leads to: Temple of Dumathoin)";
    for choice in ["Lost Mine of Phandelver", tunnels, "nothing to choose"] {
        p.moves(ME, &["use Delver", choice]);
        p.run(2);
    }
    // each room once, and one more for the dungeon
    assert_eq!(p.life(ME), 20 + 1 + 100 + 1000 + 1, "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty());
    assert_eq!(p.game.player(ME).completed.len(), 1);
}

/// Java: `Player.createInitiativeEffect`.
#[test]
fn the_initiative_leads_into_the_undercity_and_can_be_taken() {
    let mut p = with_lands();
    p.hand(ME, &["Claimant"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["cast Claimant"]);
    p.run(1);
    assert_eq!((p.game.initiative, p.life(ME)), (Some(ME), 21), "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    // they enter a dungeon of their own
    assert_eq!((p.game.initiative, p.life(ME), p.life(YOU)), (Some(YOU), 19, 21), "{}", p.log());
    p.run(2);
    // their next room comes with their upkeep
    assert_eq!((p.life(ME), p.life(YOU)), (19, 31), "{}", p.log());
}

#[test]
fn incubators_enter_with_counters_and_can_be_transformed() {
    let mut p = with_lands();
    p.hand(ME, &["Egg Layer"]);
    p.moves(ME, &["cast Egg Layer", "use Incubator Token"]);
    p.run(1);
    let eggs: Vec<_> = p.game.battlefield.iter().copied().filter(|id| p.game.card(*id).token).collect();
    let seen: Vec<_> = eggs.iter().map(|id| (p.game.name(*id), p.game.card(*id).now.power)).collect();
    assert_eq!(seen, [("Phyrexian Token", 2), ("Incubator Token", 0)], "{}", p.log());
    assert!(eggs.iter().all(|id| p.game.snap(*id).counters(&CounterKind::P1P1) == 2));
}
