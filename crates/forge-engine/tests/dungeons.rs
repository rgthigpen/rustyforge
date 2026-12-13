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
    assert_eq!(p.board(ME)[..2], ["Incubator Token", "Phyrexian Token"]);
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

/// What the copied card chooses as it enters is chosen for the copy as well.
#[test]
fn a_clone_devours_like_what_it_copies() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Forest", "Grizzly Bears"]);
    p.field(YOU, &["Gorger Wurm"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "yes", "Gorger Wurm", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.game.name(clone), p.game.card(clone).now.power), ("Gorger Wurm", 6), "{}", p.log());
}

/// Java: `CardType.sanisfySubtypes`, which takes away the types that only creatures have.
#[test]
fn a_clone_without_card_types_keeps_only_fitting_subtypes() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    let likeness = p.hand(ME, &["Idle Likeness"])[0];
    p.moves(ME, &["cast Idle Likeness", "yes"]);
    p.run(1);
    let card = p.game.snap(likeness);
    assert_eq!(p.game.name(likeness), "Grizzly Bears", "{}", p.log());
    assert!(!card.types().has_subtype("Bear") && card.types().is(forge_cards::CoreType::Artifact));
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

/// Java: `CopySpellAbilityEffect.resetFirstTargetOnCopy` gives the new target to every part of the
/// spell that has targets, not only to the first.
#[test]
fn a_copy_for_each_creature_aims_all_of_the_spell_at_it() {
    let mut p = with_lands();
    let own = p.field(ME, &["Grizzly Bears", "Iron Bear"]);
    let other = p.field(YOU, &["Growing Hydra"])[0];
    p.field(ME, &["Echo Chamber"]);
    p.hand(ME, &["Mixed Blessing"]);
    p.moves(ME, &["cast Mixed Blessing", "Grizzly Bears", "Growing Hydra"]);
    p.run(1);
    let counters = |id| p.game.snap(id).counters(&CounterKind::P1P1);
    let seen = [own[0], own[1], other].map(|id| (counters(id), p.zone(id)));
    // the hydra is hit by its own copy and then by the spell, which is one too many
    let there = Zone::Battlefield;
    assert_eq!(seen, [(1, there), (1, there), (0, Zone::Graveyard)], "{}", p.log());
    let hits = |name: &str| p.log().matches(&format!("Mixed Blessing deals 1 damage to {name}")).count();
    assert_eq!([hits("Grizzly Bears"), hits("Iron Bear"), hits("Growing Hydra")], [0, 1, 2], "{}", p.log());
}

// --- smaller things ---

/// Java: `CardFactoryUtil.addTriggerAbility` and `addStaticAbility` for `Decayed`.
#[test]
fn a_decayed_creature_cannot_block_and_attacks_once() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Rotting Bear"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["attack Rotting Bear"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, 18), "{}", p.log());
}

#[test]
fn living_metal_is_a_creature_in_your_turn() {
    let mut p = with_lands();
    p.field(ME, &["Steel Cart"]);
    p.moves(ME, &["attack Steel Cart"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_permanent_can_have_the_chosen_color() {
    let mut p = with_lands();
    let golem = p.hand(ME, &["Painted Golem"])[0];
    p.moves(ME, &["cast Painted Golem", "red"]);
    p.run(1);
    assert_eq!(p.game.card(golem).rules.colors, forge_cards::mana::Colors::from_name("red").unwrap(), "{}", p.log());
}

/// X is decided when the ability resolves, and what it does knows that number.
#[test]
fn x_in_the_cost_of_a_trigger() {
    let mut p = with_lands();
    p.hand(ME, &["Pious Blast"]);
    p.moves(ME, &["cast Pious Blast", "yes", "3"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
}
