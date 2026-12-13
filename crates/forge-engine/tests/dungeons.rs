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

// --- copies ---

/// CR 616.1c: it becomes a copy first, and then enters the way that what it copies does.
/// Java: `ReplacementLayer.Copy` comes before `Other`.
#[test]
fn a_clone_enters_like_what_it_copies() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Forest"]);
    p.field(YOU, &["Growing Hydra"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "yes"]);
    p.run(1);
    let card = p.game.card(clone);
    assert_eq!((p.game.name(clone), card.now.power, card.now.toughness), ("Growing Hydra", 3, 3), "{}", p.log());
    assert!(p.game.snap(clone).types().has_subtype("Rogue"));
    // and it stays one
    p.moves(ME, &["use Growing Hydra"]);
    p.run(2);
    assert_eq!((p.game.name(clone), p.life(ME)), ("Growing Hydra", 21), "{}", p.log());
}

#[test]
fn a_clone_that_copies_nothing_is_itself() {
    let mut p = with_lands();
    p.field(ME, &["Island"]);
    p.field(YOU, &["Growing Hydra"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "no"]);
    p.run(1);
    assert_eq!(p.zone(clone), Zone::Graveyard, "{}", p.log());
}

#[test]
fn populating_copies_a_creature_token() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains", "Plains"]);
    p.hand(ME, &["Egg Layer", "Second Harvest"]);
    p.moves(ME, &["cast Egg Layer", "use Incubator Token", "main2", "cast Second Harvest"]);
    p.run(1);
    let names = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).map(|id| p.game.name(*id));
    let names: Vec<_> = names.collect();
    // the copy has the same side up, but no counters, and dies at once
    assert_eq!(names, ["Phyrexian Token", "Incubator Token"], "{}", p.log());
    assert_eq!(p.log().matches("creates 1 Incubator Token").count(), 3, "{}", p.log());
}

/// Java: `SacrificeEffect.removeCandidates` keeps what is the only one of its kind for that kind.
#[test]
fn as_many_kinds_as_possible_are_sacrificed() {
    let mut p = with_lands();
    let iron = p.field(YOU, &["Iron Bear"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Triple Doom"]);
    p.moves(ME, &["cast Triple Doom"]);
    p.run(1);
    assert_eq!((p.zone(iron), p.zone(bear)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    let lands = p.game.battlefield.iter().filter(|id| p.game.card(**id).controller == YOU).count();
    assert_eq!(lands, LANDS.len() - 1);
}
