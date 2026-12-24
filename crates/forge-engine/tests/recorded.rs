//! Games that were recorded with Java and differed from this engine until each of these was settled.

#[allow(dead_code)]
mod common;

use common::*;
use forge_engine::rules::{Face, Zone};

/// Ratchet, Rescue Racer is a creature during its controller's turn, and its own death triggers its convert.
#[test]
fn a_vehicle_that_dies_as_a_creature_triggers_its_own_convert() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    let ratchet = p.field(ME, &["Ratchet, Field Medic"])[0];
    p.game.show_face(ratchet, Face::Backside);
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["cast Murder", "Ratchet, Rescue Racer"]);
    p.run(1);
    assert!(
        p.log().contains("Whenever one or more nontoken artifacts you control are put into a graveyard"),
        "{}",
        p.log()
    );
}

/// The plane goes to the command zone of whoever has the turn, which is another player gaining control of it
/// (Zidane, Tantalus Thief; seed 97200, game 59).
#[test]
fn a_plane_that_changes_hands_with_the_turn_is_a_permanent_that_changed_control() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Plain Plane", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    p.field(ME, &["Zidane, Tantalus Thief"]);
    p.run(1);
    assert_eq!(p.board(ME), ["Zidane, Tantalus Thief"], "{}", p.log());
    p.run(1);
    assert_eq!(p.board(ME), ["Treasure Token", "Zidane, Tantalus Thief"], "{}", p.log());
}

/// The white colour and the Zombie type of an embalmed token stay as it turns over (Skyclave Aerialist, seed 97200,
/// game 343).
#[test]
fn an_embalmed_token_that_transforms_is_still_a_white_zombie() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Naktamun", "Plain Plane"]);
    p.put(ME, Zone::Graveyard, &["Skyclave Aerialist"]);
    p.field(ME, &["Island", "Island", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.moves(ME, &["use Skyclave Aerialist"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("the token");
    assert_eq!(p.game.card(token).rules.name, "Skyclave Aerialist", "{}", p.log());
    p.moves(ME, &["use Skyclave Aerialist"]);
    p.run(2);
    let card = p.game.card(token);
    assert_eq!(card.rules.name, "Skyclave Invader", "{}", p.log());
    assert!(card.rules.types.has_subtype("Zombie") && card.rules.colors.count() == 1, "{}", p.log());
}

/// Two abilities of a card in the graveyard can cost the same, and the one with the exile is told apart by its text
/// (Soul of Shandalar, seed 97200, game 49).
#[test]
fn embalm_is_the_second_ability_of_a_card_with_one_for_the_graveyard() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Naktamun", "Plain Plane"]);
    let soul = p.put(ME, Zone::Graveyard, &["Soul of Shandalar"])[0];
    p.field(ME, &["Mountain"; 6]);
    p.moves(ME, &["use Soul of Shandalar #1"]);
    p.run(1);
    assert_eq!(p.zone(soul), Zone::Exile, "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Soul of Shandalar").count(), 1, "{}", p.log());
}

/// Underdark Beholder is asked to cast what it finds, even if nothing lets that be cast from the library (seed 97200,
/// game 201, with Weathered Runestone), and the card stays where it was.
#[test]
fn underdark_beholder_is_asked_about_a_card_that_cannot_be_cast_from_the_library() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 6]);
    p.field(YOU, &["Weathered Runestone"]);
    p.hand(ME, &["Underdark Beholder"]);
    let bearers = p.put(ME, Zone::Library, &["Glory Bearers"])[0];
    p.moves(ME, &["cast Underdark Beholder"]);
    p.run(1);
    p.moves(ME, &["attack Underdark Beholder", "cast Glory Bearers"]);
    p.run(2);
    assert_eq!(p.zone(bearers), Zone::Library, "{}", p.log());
}

/// What taxes activated abilities does not tax rolling the planar die, which is a special action (Suppression Field,
/// seed 97400, game 79).
#[test]
fn the_free_roll_of_the_planar_die_is_not_an_activated_ability() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Plain Plane", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    p.field(YOU, &["Suppression Field"]);
    planar_rolls(&[5]);
    p.moves(ME, &["use Planar Dice"]);
    p.run(1);
    assert!(p.log().contains("rolls the planar die: Blank"), "{}", p.log());
}

/// What The Matrix of Time exiled from the library of a player can be cast by whoever has the turn and controls the
/// plane (seed 97400, game 261).
#[test]
fn the_other_player_casts_what_the_matrix_of_time_exiled_from_my_library() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Plain Plane", "The Matrix of Time"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.retain(|id| *id != bears);
    p.game.player_mut(ME).library.insert(0, bears);
    p.field(YOU, &["Forest", "Forest"]);
    planar_rolls(&[0]);
    p.moves(ME, &["use Planar Dice"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    p.moves(YOU, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// A plane that Norn's Seedcore walks to again is a new card in Java, but what was exiled with it stays its own
/// (The Matrix of Time, seed 97400, game 261).
#[test]
fn what_the_matrix_of_time_exiled_is_still_its_after_it_was_walked_to_again() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Plain Plane", "Norn's Seedcore", "The Matrix of Time", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.retain(|id| *id != bears);
    p.game.player_mut(ME).library.insert(0, bears);
    p.field(ME, &["Forest", "Forest", "Forest"]);
    p.field(YOU, &["Forest", "Forest"]);
    planar_rolls(&[0, 1, 1]);
    p.moves(ME, &["use Planar Dice", "use Planar Dice", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    p.moves(YOU, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// Three Foods can be sacrificed from the command zone for the mana to cast a spell, by whoever has the turn and
/// controls the plane (The Food Court, rec-p6200, game 68).
#[test]
fn a_spell_is_cast_with_the_mana_of_an_ability_in_the_command_zone() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["The Food Court", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    p.field(YOU, &["Aeolipile", "Aeolipile", "Aeolipile"]);
    let ship = p.hand(YOU, &["U.S.S. Cerritos, Following Up"])[0];
    p.run(1);
    p.moves(YOU, &["cast U.S.S. Cerritos, Following Up"]);
    p.run(1);
    assert_eq!(p.zone(ship), Zone::Battlefield, "{}", p.log());
}

/// What enters with a counter for each creature card in the graveyard counts the one that was sacrificed to put it
/// there (Industrial Advancement, seed 1, game 88657).
#[test]
fn a_troll_that_a_sacrifice_puts_onto_the_battlefield_counts_what_was_sacrificed() {
    let mut p = Position::new();
    p.field(ME, &["Industrial Advancement", "Grizzly Bears"]);
    p.put(ME, Zone::Graveyard, &["Rosheen Meanderer", "Gene Pollinator"]);
    let troll = p.put(ME, Zone::Library, &["Golgari Grave-Troll"])[0];
    p.game.player_mut(ME).library.retain(|id| *id != troll);
    p.game.player_mut(ME).library.insert(0, troll);
    p.moves(ME, &["stay back", "yes", "Golgari Grave-Troll"]);
    p.run(1);
    assert_eq!(p.zone(troll), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(troll).counters.iter().map(|(_, n)| *n).sum::<i32>(), 3, "{}", p.log());
}

/// A copy of a spell that Neera puts on the bottom of the library is remembered as having been moved, so that the rest
/// of the effect goes on (Signature Spells, seed 91078).
#[test]
fn neera_goes_on_digging_after_the_copy_that_she_moved() {
    use forge_engine::state::{Obj, Target};
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Island", "Island"]);
    p.field(ME, &["Neera, Wild Mage"]);
    let scepter = p.field(ME, &["Isochron Scepter"])[0];
    let shock = p.put(ME, Zone::Exile, &["Shock"])[0];
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.retain(|id| *id != bears);
    p.game.player_mut(ME).library.insert(0, bears);
    let obj = |p: &Position, id| Obj { id, stay: p.game.card(id).stay };
    let (here, there) = (obj(&p, scepter), obj(&p, shock));
    p.game.card_mut(scepter).imprinted.push(Target::Card(there));
    p.game.card_mut(shock).exiled_with = Some(here);
    p.moves(ME, &["use Isochron Scepter", "cast Shock", "you", "yes", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// It does not matter whose hand is empty (Veiled Crocodile, rec-p6200, game 13).
#[test]
fn veiled_crocodile_wakes_when_another_player_has_no_cards_in_hand() {
    let mut p = Position::new();
    let croc = p.field(ME, &["Veiled Crocodile"])[0];
    p.hand(ME, &["Forest", "Forest", "Forest"]);
    p.run(1);
    assert!(p.game.card(croc).rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

/// The hand of a player who has lost is empty when the planes are looked after, and they still count (Veiled Crocodile,
/// rec-p6200, game 13).
#[test]
fn veiled_crocodile_wakes_as_the_planes_are_looked_after_for_a_player_who_lost() {
    let mut p = Position::with_players(3);
    p.game.planechase = true;
    for who in [ME, YOU, THIRD] {
        p.put(who, Zone::PlanarDeck, &["Plain Plane", "Plain Plane"]);
        p.hand(who, &["Forest"]);
    }
    let croc = p.field(YOU, &["Veiled Crocodile"])[0];
    p.game.player_mut(ME).life = 0;
    p.run(2);
    assert!(p.game.card(croc).rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

/// An opponent who lost life and then the game still lost life this turn (Stromkirk Bloodthief, rec-p6200, game 65).
#[test]
fn what_an_opponent_who_has_lost_lost_in_life_still_counts_this_turn() {
    let mut p = Position::with_players(3);
    let thief = p.field(ME, &["Stromkirk Bloodthief", "Mountain"])[0];
    p.hand(ME, &["Shock"]);
    p.game.player_mut(THIRD).life = 2;
    p.moves(ME, &["cast Shock", "third"]);
    p.run(1);
    assert_eq!(p.game.card(thief).counters.iter().map(|(_, n)| *n).sum::<i32>(), 1, "{}", p.log());
}

/// What Gardens of Tranquil Repose has exiled is forgotten as it leaves the command zone (rec-p6200, game 95).
#[test]
fn the_cards_that_the_gardens_remembers_are_forgotten_as_it_goes_back_to_the_deck() {
    use forge_engine::state::Target;
    let mut p = Position::new();
    p.game.planechase = true;
    let deck = p.put(ME, Zone::PlanarDeck, &["Gardens of Tranquil Repose", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    let bears = p.put(ME, Zone::Exile, &["Grizzly Bears"])[0];
    let obj = p.game.obj(bears);
    p.game.card_mut(deck[0]).remembered.push(Target::Card(obj));
    planar_rolls(&[0]);
    p.moves(ME, &["use Planar Dice"]);
    p.run(1);
    assert!(p.game.card(deck[0]).remembered.is_empty(), "{}", p.log());
}

/// Whoever sacrifices a creature together with another sees it die (Grand Nagus Zek, seed 97200, game 210).
#[test]
fn a_creature_sees_what_is_sacrificed_with_it_by_another_player() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp"]);
    p.field(ME, &["Grand Nagus Zek"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Wasteland Raider"]);
    p.moves(ME, &["cast Wasteland Raider", "Grand Nagus Zek"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Treasure Token"), "{}", p.log());
}

/// A card in the graveyard with flashback from an effect can also be cast with retrace on top of it, and Forge's AI does
/// (Flame Jab with Otaria, seed 97400, game 297).
#[test]
fn flashback_from_a_plane_can_have_retrace_on_top_of_it() {
    let mut p = Position::new();
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["Otaria", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    let jab = p.put(ME, Zone::Graveyard, &["Flame Jab"])[0];
    let land = p.hand(ME, &["Mountain"])[0];
    p.field(ME, &["Mountain"]);
    p.moves(ME, &["cast Flame Jab with Flashback #1", "you"]);
    p.run(1);
    assert_eq!((p.zone(jab), p.zone(land)), (Zone::Exile, Zone::Graveyard), "{}", p.log());
}
