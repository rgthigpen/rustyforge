//! Replacement effects, rules that resolved spells leave behind, and triggers that wait. What is
//! right is whatever Forge does; the Java is named where a test depends on it.

mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::{Face, Phase, Zone};
use rf_engine::state::{Attack, CardId, Combat, PlayerId, Target};
use rf_engine::{Choice, Outcome};

const LANDS: &[&str] =
    &["Plains", "Plains", "Plains", "Plains", "Island", "Island", "Swamp", "Swamp", "Mountain", "Mountain", "Forest"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

// --- replacement effects ---

/// The question for the order says which event it is about, in words for the one who is asked.
#[test]
fn the_order_of_replacements_says_what_is_replaced() {
    let mut p = with_lands();
    p.field(ME, &["Alhammarret's Archive", "Honor Troll"]);
    p.hand(ME, &["Thragtusk"]);
    p.moves(ME, &["cast Thragtusk", "If you would gain life, you gain twice that much life instead."]);
    common::ABOUT.with(|a| a.borrow_mut().clear());
    p.run(1);
    let told = common::ABOUT.with(|a| a.borrow().clone());
    assert!(told.iter().any(|t| t == "you would gain 5 life"), "{told:?}");
}

/// `ReplacementHandler.run`: each one applies once, in the order the affected player likes.
#[test]
fn two_changes_to_one_gain_apply_in_the_chosen_order() {
    let twice = "If you would gain life, you gain twice that much life instead.";
    let one_more = "If you would gain life, you gain that much life plus 1 instead.";
    for (first, life) in [(twice, 20 + 5 * 2 + 1), (one_more, 20 + (5 + 1) * 2)] {
        let mut p = with_lands();
        p.field(ME, &["Alhammarret's Archive", "Honor Troll"]);
        // gains 5
        p.hand(ME, &["Thragtusk"]);
        p.moves(ME, &["cast Thragtusk", first]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{first}\n{}", p.log());
    }
}

#[test]
fn a_regenerated_creature_stays_tapped_and_healed() {
    let mut p = with_lands();
    let bones = p.field(ME, &["Drudge Skeletons"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["respond", "use Drudge Skeletons"]);
    p.moves(YOU, &["cast Shock", "Drudge Skeletons"]);
    p.run(1);
    assert_eq!((p.zone(bones), p.game.card(bones).tapped), (Zone::Battlefield, true), "{}", p.log());
    // the shield was used up, and nothing is left of it
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

#[test]
fn wrath_of_god_does_not_allow_regeneration() {
    let mut p = with_lands();
    let bones = p.field(ME, &["Drudge Skeletons"])[0];
    p.hand(ME, &["Wrath of God"]);
    p.moves(ME, &["use Drudge Skeletons", "cast Wrath of God"]);
    p.run(1);
    assert_eq!(p.zone(bones), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_shield_takes_the_first_damage_only() {
    let mut p = with_lands();
    p.field(ME, &["Samite Healer"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["use Samite Healer", "me"]);
    p.moves(YOU, &["main1", "cast Shock", "me", "cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 17, "{}", p.log());
}

#[test]
fn damage_that_cant_be_prevented_gets_through() {
    let mut p = with_lands();
    p.field(ME, &["Samite Healer"]);
    p.hand(YOU, &["Skullcrack"]);
    p.moves(ME, &["use Samite Healer", "me"]);
    p.moves(YOU, &["cast Skullcrack", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 17, "{}", p.log());
}

#[test]
fn combat_damage_is_prevented_for_one_turn() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(YOU, &["Holy Day"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Grizzly Bears"]);
    p.moves(YOU, &["cast Holy Day"]);
    p.run(3);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn an_effect_replaces_dying_for_what_it_remembers() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Exile Instead", "Wrath of God"]);
    p.moves(ME, &["cast Exile Instead", "Grizzly Bears", "cast Wrath of God"]);
    p.run(1);
    let mut zones = [p.zone(bears[0]), p.zone(bears[1])];
    zones.sort_unstable();
    assert_eq!(zones, [Zone::Graveyard, Zone::Exile], "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

/// `SpellAbilityEffect.replaceDying`.
#[test]
fn a_spell_exiles_what_dies_later_that_turn() {
    let mut p = with_lands();
    let giant = p.field(YOU, &["Honor Troll"])[0];
    p.hand(ME, &["Magma Spray", "Shock"]);
    p.moves(ME, &["cast Magma Spray", "Honor Troll", "cast Shock", "Honor Troll"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Exile, "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

#[test]
fn umbra_armor_is_destroyed_instead() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let umbra = p.hand(ME, &["Hyena Umbra"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Hyena Umbra", "main2", "cast Shock", "Grizzly Bears", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(umbra)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    assert_eq!(p.game.card(bears).damage, 0);
}

/// `ReplaceDamageEffect` says how much it prevented.
#[test]
fn a_shield_can_do_something_with_what_it_prevented() {
    let mut p = with_lands();
    p.hand(ME, &["Prevent and Gain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["respond", "cast Prevent and Gain", "me"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

#[test]
fn only_an_opponent_puts_this_onto_the_battlefield() {
    let mut p = with_lands();
    let pods = p.hand(ME, &["Dodecapod", "Dodecapod"]);
    p.hand(YOU, &["Mind Rot"]);
    p.moves(YOU, &["main1", "cast Mind Rot", "me"]);
    p.run(2);
    assert!(pods.iter().all(|id| p.zone(*id) == Zone::Battlefield), "{}", p.log());

    let mut p = with_lands();
    let pods = p.hand(ME, &["Mind Rot", "Dodecapod", "Dodecapod"]);
    p.moves(ME, &["cast Mind Rot", "me"]);
    p.run(1);
    assert!(pods.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
}

#[test]
fn damage_can_stay_and_legends_can_meet() {
    let mut p = with_lands();
    p.field(ME, &["Patient Zero", "Mirror Gallery", "Isamaru, Hound of Konda", "Isamaru, Hound of Konda"]);
    let troll = p.field(YOU, &["Honor Troll"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Honor Troll"]);
    p.run(2);
    assert_eq!(p.game.card(troll).damage, 2, "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| n.starts_with("Isamaru")).count(), 2);
}

#[test]
fn nobody_draws_past_the_limit() {
    let mut p = with_lands();
    p.field(YOU, &["Spirit of the Labyrinth"]);
    p.hand(ME, &["Meditate"]);
    p.moves(ME, &["cast Meditate"]);
    p.run(1);
    assert_eq!(p.game.player(ME).drawn, 1, "{}", p.log());
}

// --- triggers ---

/// `TriggerHandler.handlePlayerDefinedDelTriggers`.
#[test]
fn a_delayed_trigger_waits_for_the_turn_of_its_player() {
    let mut p = with_lands();
    p.hand(ME, &["Regret Next Turn"]);
    p.moves(ME, &["cast Regret Next Turn", "me"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    p.run(5);
    assert_eq!((p.life(ME), p.life(YOU)), (17, 17), "{}", p.log());
}

#[test]
fn an_extra_turn_has_its_own_trigger() {
    let mut p = with_lands();
    p.hand(ME, &["Final Fortune"]);
    p.moves(ME, &["cast Final Fortune"]);
    p.run(5);
    assert!(p.game.player(ME).lost, "{}", p.log());
    assert_eq!(p.game.turn, 2);
}

#[test]
fn a_boon_triggers_once() {
    let mut p = with_lands();
    p.hand(ME, &["One More Spell", "Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["cast One More Spell", "cast Grizzly Bears", "cast Grizzly Bears"]);
    p.run(3);
    assert_eq!(p.life(ME), 24, "{}", p.log());
}

#[test]
fn a_delayed_trigger_waits_for_its_phase() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Doom Later"]);
    p.moves(ME, &["cast Doom Later", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
    assert!(p.game.delayed.is_empty());
}

#[test]
fn entering_can_trigger_twice_or_not_at_all() {
    // Elvish Visionary is a creature, so Panharmonicon repeats its ability and Torpor Orb stops it
    for (artifact, drawn) in [("Panharmonicon", 2), ("Torpor Orb", 0), ("Glorious Anthem", 1)] {
        let mut p = with_lands();
        p.field(ME, &[artifact, "Forest"]);
        p.hand(ME, &["Elvish Visionary"]);
        p.moves(ME, &["cast Elvish Visionary"]);
        p.run(1);
        // the first turn of the game has no draw step
        assert_eq!(p.game.player(ME).hand.len(), drawn, "{artifact}\n{}", p.log());
    }
}

// --- turns and the end of the game ---

#[test]
fn an_extra_turn_comes_before_the_next_player() {
    let mut p = with_lands();
    p.hand(ME, &["Time Walk"]);
    p.moves(ME, &["cast Time Walk"]);
    p.run(2);
    assert_eq!(p.game.active, YOU, "{}", p.log());
    assert_eq!(p.log().matches("Turn 2, me's turn").count(), 1, "{}", p.log());
}

#[test]
fn a_skipped_turn_does_not_happen() {
    let mut p = with_lands();
    p.hand(ME, &["Meditate"]);
    p.moves(ME, &["cast Meditate"]);
    p.run(3);
    let log = p.log();
    assert!(log.contains("Turn 2, you's turn") && log.contains("Turn 3, you's turn"), "{log}");
}

#[test]
fn nobody_loses_to_platinum_angel() {
    let mut p = with_lands();
    p.field(YOU, &["Platinum Angel"]);
    p.game.player_mut(YOU).life = 1;
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    assert_eq!(p.run(2), Outcome::TurnLimit, "{}", p.log());
    assert_eq!(p.life(YOU), -1);
}

// --- rules ---

#[test]
fn one_spell_each_turn() {
    let mut p = with_lands();
    p.field(YOU, &["Rule of Law"]);
    let shocks = p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    let left = shocks.iter().filter(|id| p.zone(**id) == Zone::Hand).count();
    assert_eq!((left, p.life(YOU)), (1, 18), "{}", p.log());
}

#[test]
fn nothing_attacks_or_blocks_under_pacifism() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Pacifism"]);
    p.field(ME, &["Craw Wurm"]);
    p.moves(ME, &["cast Pacifism", "Grizzly Bears", "attack Craw Wurm"]);
    p.run(2);
    assert_eq!((p.life(YOU), p.life(ME)), (14, 20), "{}", p.log());
    assert!(p.board(YOU).contains(&"Grizzly Bears"));
}

#[test]
fn protection_stops_damage_blocks_and_attachments() {
    let mut p = with_lands();
    let knight = p.field(ME, &["Silver Knight"])[0];
    p.field(YOU, &["Raging Goblin"]);
    p.hand(YOU, &["Pyroclasm"]);
    p.moves(ME, &["attack Silver Knight"]);
    // the goblin is red and can't block
    p.moves(YOU, &["cast Pyroclasm"]);
    p.run(2);
    assert_eq!((p.zone(knight), p.life(YOU)), (Zone::Battlefield, 18), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Raging Goblin"));
}

#[test]
fn landwalk_depends_on_the_lands_of_the_defender() {
    for (land, life) in [("Swamp", 17), ("Forest", 20)] {
        let mut p = Position::new();
        p.field(ME, &["Bog Wraith"]);
        p.field(YOU, &[land, "Giant Spider"]);
        p.moves(ME, &["attack Bog Wraith"]);
        if land == "Forest" {
            p.moves(YOU, &["Giant Spider blocks Bog Wraith"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{land}\n{}", p.log());
    }
}

#[test]
fn a_shield_only_works_against_the_chosen_source() {
    for (source, life) in [("Shock", 20), ("Raging Goblin", 18)] {
        let mut p = Position::new();
        // one land, so that nothing else can be done before the source is chosen
        p.field(ME, &["Plains", "Circle of Protection: Red"]);
        p.field(YOU, &["Mountain", "Raging Goblin"]);
        p.hand(YOU, &["Shock"]);
        p.moves(ME, &["respond", "use Circle of Protection: Red", source]);
        p.moves(YOU, &["cast Shock", "me"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{source}\n{}", p.log());
    }
}

#[test]
fn damage_can_be_dealt_to_something_else_instead() {
    let mut p = with_lands();
    let nomads = p.field(ME, &["Nomads en-Kor"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(YOU, &["Shock"]);
    // each shield moves 1 damage
    p.moves(ME, &["respond", "use Nomads en-Kor", "Grizzly Bears", "use Nomads en-Kor", "Grizzly Bears"]);
    p.moves(YOU, &["cast Shock", "Nomads en-Kor"]);
    p.run(1);
    assert_eq!((p.zone(nomads), p.zone(bears)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

#[test]
fn more_counters_are_put_than_the_spell_says() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears", "Hardened Scales"])[0];
    p.hand(ME, &["Battlegrowth"]);
    p.moves(ME, &["cast Battlegrowth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bear).now.power, 4, "{}", p.log());
}

#[test]
fn an_extra_combat_phase_is_followed_by_an_extra_main_phase() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Aggravated Assault", "Mountain"]);
    p.hand(ME, &["Shock"]);
    let moves = ["attack Grizzly Bears", "main2", "use Aggravated Assault", "attack Grizzly Bears", "main2"];
    p.moves(ME, &moves);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn dredge_replaces_a_draw_if_the_library_is_big_enough() {
    let mut p = with_lands();
    let imp = p.put(ME, Zone::Graveyard, &["Stinkweed Imp"])[0];
    p.moves(ME, &["yes"]);
    p.run(3);
    assert_eq!(p.zone(imp), Zone::Hand, "{}", p.log());
    assert_eq!((p.game.player(ME).library.len(), p.game.player(ME).graveyard.len()), (5, 5));
}

#[test]
fn an_effect_lasts_until_the_next_turn_of_its_controller() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Hold Still"]);
    p.moves(ME, &["cast Hold Still", "Grizzly Bears"]);
    // not in turn 2, but in turn 4
    p.run(1);
    assert_eq!(p.game.cards_in(Zone::Command).len(), 1, "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(3);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert!(p.log().contains("Turn 4, you's turn\nyou draws a card\nGrizzly Bears (2/2) attacks me"), "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

#[test]
fn a_trigger_for_the_next_turn_is_gone_after_it() {
    let mut p = with_lands();
    p.hand(ME, &["Later Growth"]);
    p.moves(ME, &["main1", "cast Later Growth"]);
    p.run(3);
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert!(p.game.delayed.is_empty());
}

#[test]
fn a_creature_can_be_made_to_attack_a_certain_player() {
    for (active, life) in [(YOU, 18), (ME, 20)] {
        let mut p = with_lands();
        p.field(ME, &["Alluring Siren"]);
        p.field(YOU, &["Grizzly Bears"]);
        p.moves(ME, &["use Alluring Siren", "Grizzly Bears"]);
        // the bears only attack if they have to, and nobody has to attack on someone else's turn
        p.game.active = active;
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

/// `EndTurnEffect`: spells are exiled with the one that says so, and only cleanup is left.
#[test]
fn ending_the_turn_stops_everything() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let shock = p.hand(ME, &["Shock"])[0];
    let stop = p.hand(YOU, &["Time Stop"])[0];
    p.field(YOU, &["Island", "Island", "Island", "Island", "Island", "Island"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["cast Time Stop"]);
    p.run(2);
    assert_eq!((p.zone(shock), p.zone(stop)), (Zone::Exile, Zone::Exile), "{}", p.log());
    assert_eq!((p.life(YOU), p.game.turn), (20, 2));
}

#[test]
fn some_creatures_block_shadow_without_having_it() {
    let mut p = with_lands();
    let soldier = p.field(ME, &["Soltari Foot Soldier"])[0];
    let others = p.field(YOU, &["Heartwood Dryad", "Grizzly Bears"]);
    assert!(p.game.can_block(others[0], soldier));
    assert!(!p.game.can_block(others[1], soldier));
}

#[test]
fn someone_else_can_control_a_triggered_ability() {
    let mut p = with_lands();
    p.field(ME, &["Spiteful Gift"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 22), "{}", p.log());
}

/// `GameAction.setupStaticEffect`.
#[test]
fn what_returns_is_changed_as_long_as_it_stays() {
    let mut p = with_lands();
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Rise as a Skeleton", "Wrath of God"]);
    p.moves(ME, &["cast Rise as a Skeleton"]);
    p.run(1);
    assert!(p.game.card(bears).rules.types.has_subtype("Skeleton"), "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Command).len(), 1);
    p.moves(ME, &["cast Wrath of God"]);
    p.run(3);
    assert!(p.zone(bears) == Zone::Graveyard && p.game.cards_in(Zone::Command).is_empty(), "{}", p.log());
    assert!(!p.game.card(bears).rules.types.has_subtype("Skeleton"));
}

/// `SpellAbilityRestriction.canPlay`.
#[test]
fn some_spells_can_only_be_cast_at_certain_times() {
    let mut p = with_lands();
    p.hand(ME, &["Before the Fight"]);
    p.moves(ME, &["cast Before the Fight"]);
    p.run(2);
    let log = p.log();
    let (turn, cast) = (log.find("Turn 2").unwrap(), log.find("casts Before the Fight").unwrap());
    assert!(turn < cast && p.life(ME) == 23, "{log}");
}

#[test]
fn a_spell_may_only_come_from_a_hand() {
    let mut p = with_lands();
    p.field(YOU, &["Drannith Magistrate"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn an_effect_for_the_next_spell_is_gone_after_that() {
    for (then, effects) in [(None, 1), (Some("cast Mind Rot"), 0)] {
        let mut p = with_lands();
        p.hand(ME, &["Quicken the Next", "Mind Rot"]);
        p.moves(ME, &["cast Quicken the Next"]);
        p.moves(ME, &then.map_or(vec![], |cast| vec![cast, "you"]));
        p.run(1);
        assert_eq!(p.game.cards_in(Zone::Command).len(), effects, "{}", p.log());
    }
}

#[test]
fn an_effect_lets_a_card_be_played_from_exile() {
    let mut p = with_lands();
    p.hand(ME, &["Borrow the Top"]);
    // the top card is a Forest
    p.moves(ME, &["cast Borrow the Top", "play Forest"]);
    p.run(1);
    assert!(p.game.player(ME).exile.is_empty(), "{}", p.log());
    assert_eq!(p.board(ME).len(), LANDS.len() + 1);
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

#[test]
fn x_can_be_an_amount_of_life() {
    let mut p = with_lands();
    p.put(ME, Zone::Library, &["Plains", "Plains", "Plains", "Plains"]);
    p.field(ME, &["Swamp", "Swamp"]);
    p.hand(ME, &["Necrologia"]);
    p.moves(ME, &["cast Necrologia", "3"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).drawn), (17, 3), "{}", p.log());
}

#[test]
fn an_aura_protects_from_the_color_chosen_for_it() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Pentarch Ward"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Pentarch Ward", "red"]);
    p.run(1);
    let shock = p.game.player(YOU).hand[0];
    let red = p.game.could_target(YOU, shock, rf_engine::state::Target::Card(p.game.obj(bears)));
    assert!(!red, "{}", p.log());
}

/// CR 614.12: what counts is what it will be on the battlefield.
#[test]
fn a_god_without_devotion_does_not_enter_as_a_creature() {
    let mut p = with_lands();
    p.field(YOU, &["Imposing Sovereign"]);
    let thassa = p.hand(ME, &["Thassa, Deep-Dwelling", "Grizzly Bears"]);
    p.moves(ME, &["cast Thassa, Deep-Dwelling", "cast Grizzly Bears"]);
    p.run(1);
    let tapped = |id| p.game.card(id).tapped;
    assert_eq!((tapped(thassa[0]), tapped(thassa[1])), (false, true), "{}", p.log());
}

/// `Card.manifest` turns the card face down first, so it counts as a creature in the library.
#[test]
fn what_cannot_be_manifested_goes_to_the_graveyard() {
    let mut p = with_lands();
    p.field(YOU, &["Closed Library"]);
    p.hand(ME, &["Dread Arrival"]);
    p.moves(ME, &["cast Dread Arrival"]);
    p.run(1);
    // with the spell itself
    assert_eq!(p.game.player(ME).graveyard.len(), 3, "{}", p.log());
    assert_eq!(p.board(ME).len(), LANDS.len());
}

#[test]
fn mana_that_an_effect_adds_can_be_counted_on() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island"]);
    // the second one costs three
    p.hand(ME, &["High Tide", "Meditate"]);
    p.moves(ME, &["cast High Tide", "cast Meditate"]);
    p.run(1);
    assert_eq!(p.game.player(ME).drawn, 4, "{}", p.log());
}

#[test]
fn a_trigger_knows_what_was_sacrificed_for_it() {
    let mut p = with_lands();
    p.field(ME, &["Surtland Flinger", "Grizzly Bears"]);
    p.moves(ME, &["attack Surtland Flinger", "yes", "you"]);
    p.run(1);
    // 4 from the attack and 2 from the bears
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

// --- limits on combat and targets ---

/// `GlobalAttackRestrictions` and `StaticAbilityBlockRestrict`.
#[test]
fn only_one_creature_attacks_and_one_blocks() {
    let mut p = with_lands();
    p.field(ME, &["Silent Arbiter", "Grizzly Bears", "Craw Wurm"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());

    for (defenders, blocks) in [(&["Silent Arbiter", "Craw Wurm"], 1), (&["Grizzly Bears", "Craw Wurm"], 2)] {
        let mut p = with_lands();
        p.field(ME, &["Taunting Elf"]);
        p.field(YOU, defenders);
        p.moves(ME, &["attack Taunting Elf"]);
        p.run(1);
        assert_eq!(p.log().matches("blocks Taunting Elf").count(), blocks, "{}", p.log());
    }
}

#[test]
fn crawlspace_only_limits_attacks_on_its_controller() {
    for (owner, life) in [(YOU, 16), (ME, 14)] {
        let mut p = with_lands();
        p.field(owner, &["Crawlspace"]);
        p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
        p.moves(ME, &["attack Grizzly Bears", "attack Grizzly Bears", "attack Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn a_new_creature_attacks_as_though_it_had_haste() {
    let mut p = with_lands();
    p.field(ME, &["Forest"]);
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Grizzly Bears", "Instill Energy"]);
    p.moves(ME, &["cast Grizzly Bears", "cast Instill Energy", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// `StaticAbilityMustTarget`.
#[test]
fn opponents_have_to_target_a_flagbearer() {
    for (owner, dies) in [(YOU, "Standard Bearer"), (ME, "Grizzly Bears")] {
        let mut p = with_lands();
        p.field(owner, &["Standard Bearer"]);
        p.field(YOU, &["Grizzly Bears"]);
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", "Grizzly Bears"]);
        p.run(1);
        let left = [p.board(ME), p.board(YOU)].concat();
        assert!(!left.contains(&dies), "{}", p.log());
    }
}

/// The requirement is on the spell as a whole: a part that cannot target a Flagbearer does not make up for one that can.
#[test]
fn one_part_of_a_spell_has_to_target_the_flagbearer() {
    for (theirs, fought) in [("Craw Wurm", false), ("Standard Bearer", true)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        let bearer = p.field(YOU, &["Standard Bearer", "Craw Wurm"])[0];
        let spell = p.hand(ME, &["Prey Upon"])[0];
        p.moves(ME, &["cast Prey Upon", "Grizzly Bears", theirs]);
        p.run(1);
        assert_eq!(
            (p.zone(spell) == Zone::Graveyard, p.zone(bearer) == Zone::Graveyard),
            (fought, fought),
            "{}",
            p.log()
        );
        assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    }
}

/// A part that needs no target and got none does not count (CR 601.2c).
#[test]
fn up_to_one_may_be_nothing_beside_a_flagbearer() {
    let mut p = with_lands();
    p.field(YOU, &["Standard Bearer"]);
    p.hand(ME, &["Spare Shot"]);
    p.moves(ME, &["cast Spare Shot", "nothing"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
    assert!(p.board(YOU).contains(&"Standard Bearer"), "{}", p.log());
}

// --- becoming attached and unattached ---

#[test]
fn an_aura_becomes_attached_when_it_enters() {
    let mut p = with_lands();
    p.field(ME, &["Bramble Elemental", "Grizzly Bears"]);
    p.hand(ME, &["Rancor", "Rancor"]);
    p.field(ME, &["Forest"]);
    p.moves(ME, &["cast Rancor", "Bramble Elemental", "cast Rancor", "Grizzly Bears"]);
    p.run(1);
    let tokens = p.board(ME).iter().filter(|n| n.starts_with("Elemental")).count();
    assert_eq!(tokens, 2, "{}", p.log());
}

/// `Card.unattachFromEntity`: moving on, and leaving the battlefield.
#[test]
fn grafted_wargear_takes_what_it_leaves_with_it() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.field(ME, &["Grafted Wargear"]);
    p.moves(ME, &["use Grafted Wargear", "Grizzly Bears", "use Grafted Wargear", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

// --- turns ---

#[test]
fn final_fortune_loses_the_game_in_the_extra_turn() {
    let mut p = with_lands();
    p.hand(ME, &["Final Fortune"]);
    p.moves(ME, &["cast Final Fortune"]);
    assert_eq!(p.run(2), Outcome::Finished(Some(YOU)), "{}", p.log());
}

#[test]
fn sundial_of_the_infinite_skips_the_losing_end_step() {
    let mut p = with_lands();
    p.field(ME, &["Sundial of the Infinite"]);
    p.hand(ME, &["Final Fortune"]);
    // it loses at the end step of the second turn, which never comes
    p.moves(ME, &["cast Final Fortune", "end", "main1", "main2", "use Sundial of the Infinite"]);
    p.run(3);
    assert!(!p.log().contains("loses the game"), "{}", p.log());
}

#[test]
fn taunt_makes_creatures_attack_in_the_next_turn_only() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Taunt"]);
    p.moves(ME, &["cast Taunt", "you"]);
    p.run(4);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

/// `StaticAbilityMustAttack.getAttackRequirements` and `mustAttackSpecific`.
#[test]
fn some_attack_because_others_do_or_because_somebody_has_to() {
    let mut p = with_lands();
    p.field(ME, &["Ekundu Cyclops", "Grizzly Bears"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(3);
    // both in the first turn and neither in the next one
    assert_eq!(p.life(YOU), 15, "{}", p.log());

    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.field(YOU, &["Seeker of Slaanesh"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// Java: `InputAttack.onOk` and `InputBlock.onOk`, which accept nothing that is not allowed and say why.
#[test]
fn who_wants_to_is_asked_again_about_what_is_not_allowed() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.field(YOU, &["Seeker of Slaanesh"]);
    p.told = Some(Default::default());
    p.moves(ME, &["stay back", "attack Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    assert_eq!(*p.told.iter().next().unwrap().borrow(), [(ME, "Grizzly Bears has to attack you".to_owned())]);

    let mut p = with_lands();
    p.field(ME, &["Taunting Elf", "Craw Wurm"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.told = Some(Default::default());
    p.moves(ME, &["attack Taunting Elf", "attack Craw Wurm"]);
    p.moves(YOU, &["Grizzly Bears blocks Craw Wurm", "stay back", "Grizzly Bears blocks Taunting Elf"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    let why = || (YOU, "Grizzly Bears has to block Taunting Elf".to_owned());
    assert_eq!(*p.told.iter().next().unwrap().borrow(), [why(), why()]);
}

/// Java: `CombatUtil.validateBlocks`, which looks for others to block together with what has to.
#[test]
fn what_has_to_block_something_with_menace_takes_another_along() {
    for (blockers, life) in [(&["Razorgrass Screen", "Grizzly Bears"][..], 20), (&["Razorgrass Screen"][..], 17)] {
        let mut p = with_lands();
        p.field(ME, &["Boggart Brute"]);
        p.field(YOU, blockers);
        p.moves(ME, &["attack Boggart Brute"]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn phasing_in_triggers() {
    let mut p = with_lands();
    let efreet = p.field(ME, &["Shimmering Efreet"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["Grizzly Bears"]);
    p.run(3);
    // it is gone in the first turn, and back in the next one of its controller
    assert_eq!((p.zone(efreet), p.zone(bears)), (Zone::Battlefield, Zone::PhasedOut), "{}", p.log());
}

/// `GameEntityCounterTable.replaceCounterEffect`: what is paid is not an effect.
#[test]
fn doubling_season_leaves_costs_alone() {
    let mut p = with_lands();
    p.field(ME, &["Doubling Season"]);
    let stone = p.field(ME, &["Counted Stone"])[0];
    p.moves(ME, &["use Counted Stone"]);
    p.run(1);
    let mut counters: Vec<_> = p.game.card(stone).counters.iter().map(|(k, n)| (format!("{k:?}"), *n)).collect();
    counters.sort();
    assert_eq!(counters.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [1, 2], "{counters:?}\n{}", p.log());
}

/// `StaticAbilityContinuous.buildIgnoreEffectAbility`.
#[test]
fn a_curse_can_be_ignored_for_a_turn() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(YOU, &["Volrath's Curse"]);
    let curse = "special Ignore Volrath's Curse";
    p.moves(YOU, &["cast Volrath's Curse", "Craw Wurm"]);
    // in the third turn it is paid for, and in the fifth it is not
    p.moves(ME, &["end", "main1", curse, "Plains", "attack Craw Wurm"]);
    p.run(5);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert_eq!(p.board(ME).len(), 11, "{}", p.log());
}

/// `ChangeTargetsEffect` tells what the spell targets now.
#[test]
fn ward_notices_a_spell_that_is_redirected() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Warded Bear"])[0];
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Deflection"]);
    p.moves(ME, &["cast Shock", "you", "no"]);
    p.moves(YOU, &["respond", "cast Deflection", "Warded Bear"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Battlefield, 20), "{}", p.log());
    assert!(p.log().contains("Shock is countered"), "{}", p.log());
}

/// `SpellAbilityProperty`, `MayPlaySource`.
#[test]
fn what_kaldring_lets_be_played_enters_tapped() {
    for (card, how) in [("Snowy Forest", "play Snowy Forest"), ("Snowy Relic", "cast Snowy Relic")] {
        let mut p = with_lands();
        p.field(ME, &["Kaldring, the Rimestaff"]);
        let old = p.put(ME, Zone::Graveyard, &[card])[0];
        p.moves(ME, &["use Kaldring, the Rimestaff", how]);
        p.run(1);
        assert_eq!((p.zone(old), p.game.card(old).tapped), (Zone::Battlefield, true), "{}", p.log());
        assert!(p.game.cards_in(Zone::Command).is_empty());
    }
}

/// `Untap.doUntap`: only the untap step of its controller is closed to it.
#[test]
fn staying_tapped_does_not_stop_others_from_untapping_it() {
    let mut p = with_lands();
    p.field(ME, &["Drumbellower"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Heavy Spell"]);
    p.moves(ME, &["attack Grizzly Bears", "cast Heavy Spell", "Grizzly Bears"]);
    p.run(2);
    assert!(!p.game.card(bears).tapped, "{}", p.log());
}

/// `GameAction.dealDamageAndTriggerLifelink`: combat damage has no cause, so no effect puts those counters.
#[test]
fn doubling_season_leaves_combat_damage_alone() {
    let mut p = with_lands();
    p.field(YOU, &["Doubling Season"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.field(ME, &["Wither Bear"]);
    p.moves(ME, &["attack Wither Bear"]);
    p.moves(YOU, &["Craw Wurm blocks Wither Bear"]);
    p.run(1);
    let counters: Vec<_> = p.game.card(wurm).counters.iter().map(|(_, n)| *n).collect();
    assert_eq!(counters, [2], "{}", p.log());
}

#[test]
fn a_metamorphic_alteration_lasts_as_long_as_it_is_attached() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Metamorphic Alteration"]);
    p.moves(ME, &["cast Metamorphic Alteration", "Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.game.name(bears), p.game.card(bears).now.power), ("Craw Wurm", 6), "{}", p.log());
}

#[test]
fn only_one_creature_attacks_a_planeswalker_of_tomik() {
    for (tomik, left) in [(&["Tomik, Orzhov Lawmage"][..], 1), (&[][..], 2)] {
        let mut p = with_lands();
        let jace = p.field(YOU, &["Jace Beleren"])[0];
        p.game.card_mut(jace).counters = vec![(rf_engine::rules::CounterKind::Loyalty, 9)];
        p.field(YOU, tomik);
        p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
        let mut agents = [attacker(jace), attacker(jace)].map(|a| Box::new(a) as Box<dyn rf_engine::Agent>);
        p.game.resume(&mut agents, p.game.turn + 1).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(p.log().matches("Grizzly Bears (2/2) attacks Jace Beleren").count(), left, "{}", p.log());
    }
}

/// Attacks this planeswalker with everything, and does nothing else.
fn attacker(whom: rf_engine::state::CardId) -> impl rf_engine::Agent {
    struct Attacker(rf_engine::state::CardId);
    impl rf_engine::Agent for Attacker {
        fn decide(&mut self, _: &rf_engine::Game, d: &rf_engine::Decision) -> Vec<usize> {
            let at = |c: &rf_engine::Choice| matches!(c, rf_engine::Choice::Attack(_, rf_engine::state::Target::Card(o)) if o.id == self.0);
            let all: Vec<_> = (0..d.choices.len()).filter(|i| at(&d.choices[*i])).collect();
            if all.is_empty() { (0..d.min).collect() } else { all }
        }
    }
    Attacker(whom)
}

#[test]
fn a_king_of_the_oathbreakers_notices_what_phases_in() {
    let mut p = with_lands();
    let king = p.field(ME, &["King of the Oathbreakers"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "King of the Oathbreakers"]);
    p.run(3);
    assert_eq!((p.zone(king), p.game.card(king).damage), (Zone::Battlefield, 0), "{}", p.log());
    assert!(p.board(ME).contains(&"Goblin Token"), "{}", p.log());
}

/// What I could do in my main phase, as far as it is about this card.
fn allowed(p: &mut Position, id: CardId) -> Vec<Choice> {
    (p.game.active, p.game.phase) = (ME, Phase::Main1);
    let about = |c: &Choice| match c {
        Choice::PlayLand(c) | Choice::Cast(c) => *c == id,
        Choice::PlayLandAs(c, _) | Choice::CastAs(c, _) => *c == id,
        Choice::Special(c, _) | Choice::Activate(c, _) => *c == id,
        _ => false,
    };
    p.game.allowed(ME).into_iter().filter(about).collect()
}

/// Found by comparing what could have been done. Java: `CostSacrifice.canPay`.
#[test]
fn what_cannot_be_sacrificed_pays_for_nothing() {
    let mut p = with_lands();
    let suit = p.field(ME, &["Assault Suit"])[0];
    let weapon = p.field(ME, &["Weaponize the Monsters", "Grizzly Bears"])[0];
    p.run(0);
    assert_eq!(allowed(&mut p, weapon).len(), 1);
    p.game.attach_somewhere(suit);
    assert_eq!(allowed(&mut p, weapon), []);
}

/// Java: the `canPlay` of suspend in `CardFactoryUtil` asks `StaticAbilityCantBeCast`.
#[test]
fn who_cannot_cast_a_card_cannot_suspend_it() {
    let mut p = with_lands();
    p.field(ME, &["Rule of Law"]);
    let [bolt, shock] = p.hand(ME, &["Rift Bolt", "Shock"])[..] else { panic!() };
    p.run(0);
    let suspends = |p: &mut Position| allowed(p, bolt).iter().any(|c| matches!(c, Choice::Special(..)));
    assert!(suspends(&mut p));
    let cast = p.game.snap(shock);
    p.game.cast_this_turn.push(cast);
    assert!(!suspends(&mut p));
}

/// Java: `StaticAbilityAlternativeCost` is about spells.
#[test]
fn a_land_is_not_played_for_another_cost() {
    let mut p = with_lands();
    p.field(ME, &["Leyline of Mutation"]);
    let [forest, bears] = p.hand(ME, &["Forest", "Grizzly Bears"])[..] else { panic!() };
    p.run(0);
    assert_eq!((allowed(&mut p, forest).len(), allowed(&mut p, bears).len()), (1, 2));
}

/// Java: `Combat.isPlayerAttacked`, which is over once every attacker is gone.
#[test]
fn nobody_defends_once_the_attackers_are_dead() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Hill Giant"]);
    let yare = p.hand(ME, &["Yare"])[0];
    p.run(0);
    let attack = Attack {
        attacker: p.game.obj(bears),
        defender: Target::Player(YOU),
        band: 0,
        blocked: false,
        blockers: Vec::new(),
    };
    p.game.combat = Some(Combat { attacks: vec![attack], ..Combat::default() });
    assert_eq!(allowed(&mut p, yare).len(), 1);
    p.game.battlefield.retain(|id| *id != bears);
    p.game.card_mut(bears).zone = Zone::Graveyard;
    assert_eq!(allowed(&mut p, yare), []);
}

/// The second creature has to be controlled by the same player as the first. Java: `SpellAbility.setupTargets`.
#[test]
fn a_target_that_depends_on_another_has_to_exist_too() {
    for (theirs, able) in [(1, 0), (2, 1)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        p.field(YOU, &vec!["Hill Giant"; theirs]);
        let mutiny = p.hand(ME, &["Mutiny"])[0];
        p.run(0);
        assert_eq!(allowed(&mut p, mutiny).len(), able);
    }
}

/// Java: `Overload` in `CardFactoryUtil.addSpellAbility` takes everything in the zone that the target is in.
#[test]
fn an_overloaded_spell_about_graveyards_looks_there() {
    let mut p = with_lands();
    p.field(ME, &["Mountain", "Mountain", "Mountain"]);
    let shocks = p.put(ME, Zone::Graveyard, &["Shock", "Shock"]);
    p.hand(ME, &["Mizzix's Mastery"]);
    p.moves(ME, &["cast Mizzix's Mastery with Overload"]);
    p.run(1);
    assert!(shocks.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
}

/// Java: `Card.getAllPossibleAbilities` asks the front, which loses its abilities like the rest.
#[test]
fn what_lost_its_abilities_cannot_be_turned_up_for_its_morph_cost() {
    let mut p = with_lands();
    let cleric = p.field(ME, &["Fallen Cleric"])[0];
    p.run(0);
    p.game.show_face(cleric, Face::FaceDown);
    p.game.refresh();
    assert_eq!(allowed(&mut p, cleric).len(), 1);
    p.field(ME, &["Dress Down"]);
    p.game.refresh();
    assert_eq!(allowed(&mut p, cleric), []);
}

/// The fight in which these attack the other player, and the first of the blockers has to block the first of them.
fn fight(p: &mut Position, attackers: &[CardId], whom: PlayerId, blockers: &[CardId]) {
    let attack = |(band, id): (usize, &CardId)| Attack {
        attacker: p.game.obj(*id),
        defender: Target::Player(whom),
        band,
        blocked: false,
        blockers: Vec::new(),
    };
    let attacks: Vec<_> = attackers.iter().enumerate().map(attack).collect();
    let first = attacks[0].attacker;
    p.game.card_mut(blockers[0]).marks.must_block.push((first, false));
    p.game.combat = Some(Combat { attacks, ..Combat::default() });
}

/// `CombatUtil.validateBlocks` says the same about this position.
#[test]
fn nothing_has_to_join_two_others_that_block_already() {
    let mut p = with_lands();
    let lancer = p.field(ME, &["Rohirrim Lancer"])[0];
    let own = p.field(YOU, &["Liberated Dwarf", "Ornithopter", "Elite Vanguard"]);
    p.run(0);
    fight(&mut p, &[lancer], YOU, &own);
    let refused = |ids: &[CardId]| {
        let blocks: Vec<_> = ids.iter().map(|id| (*id, lancer)).collect();
        p.game.refuses_blocks(YOU, &blocks).is_some()
    };
    assert!(refused(&[]));
    assert!(refused(&own[..1]));
    assert!(!refused(&own[..2]));
    assert!(!refused(&own[1..]));
}

/// Java refuses whatever is declared here, and a person could not go on.
#[test]
fn who_cannot_meet_a_requirement_may_go_on() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let own = p.field(YOU, &["Orcish Conscripts"]);
    p.run(0);
    fight(&mut p, &[bears], YOU, &own);
    assert!(p.game.refuses_blocks(YOU, &[]).is_some());
    assert!(p.game.changes_blocks(YOU, &[]).is_none());
    // but it still cannot block alone
    assert!(p.game.changes_blocks(YOU, &[(own[0], bears)]).is_some());
}

/// Java: `AttackConstraints` compares with the best attack, and something else that attacks is no worse than both.
#[test]
fn what_cannot_attack_alone_is_not_made_to_join_by_goading() {
    let mut p = with_lands();
    let brawler = p.field(ME, &["Sightless Brawler"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let impetus = p.field(YOU, &["Martial Impetus"])[0];
    p.run(0);
    p.game.card_mut(impetus).attached_to = Some(brawler);
    p.game.refresh();
    let you = Target::Player(YOU);
    let refused = |attacks: &[(CardId, Target)]| p.game.allowed_attack(ME, attacks).1.is_some();
    assert!(refused(&[(brawler, you)]));
    assert_eq!(refused(&[]), refused(&[(bears, you)]));
    assert!(!refused(&[(brawler, you), (bears, you)]));
}

#[test]
fn the_defending_player_needs_only_one_of_several_kinds() {
    for (theirs, able) in [(&["Grizzly Bears"][..], 0), (&["Grizzly Bears", "Glorious Anthem"][..], 1)] {
        let mut p = with_lands();
        p.field(ME, &["Godhunter Octopus"]);
        p.field(YOU, theirs);
        p.run(0);
        assert_eq!(p.game.may_attack(ME).len(), able);
    }
    let mut p = with_lands();
    p.field(ME, &["Godhunter Octopus"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let impetus = p.field(ME, &["Martial Impetus"])[0];
    p.run(0);
    p.game.card_mut(impetus).attached_to = Some(bears);
    p.game.refresh();
    assert_eq!(p.game.may_attack(ME).len(), 1);
}

/// Java asks what an Equipment is attached to for whom it attacks, and finds nobody.
#[test]
fn an_equipment_that_attacks_can_be_blocked_by_anybody() {
    for (name, able) in [("Komainu Battle Armor", true), ("Grizzly Bears", false)] {
        let mut p = with_lands();
        let attacker = p.field(ME, &[name])[0];
        let own = p.field(YOU, &["Hill Giant"]);
        p.run(0);
        // it attacks somebody else
        fight(&mut p, &[attacker], ME, &own);
        let combat = p.game.combat.clone().unwrap();
        assert_eq!(p.game.defends(YOU, &combat, &combat.attacks[0]), able);
    }
}

/// Game 88292: Java accepts this of a person too, as the only one that could help is busy.
#[test]
fn what_has_to_block_with_another_may_block_elsewhere_if_the_other_does() {
    let mut p = with_lands();
    let attackers = p.field(ME, &["Rohirrim Lancer", "Grizzly Bears", "Hill Giant"]);
    let own = p.field(YOU, &["Liberated Dwarf", "Elite Vanguard"]);
    p.run(0);
    fight(&mut p, &attackers, YOU, &own);
    let (lancer, bears, giant) = (attackers[0], attackers[1], attackers[2]);
    assert!(p.game.refuses_blocks(YOU, &[(own[0], bears), (own[1], giant)]).is_none());
    assert!(p.game.refuses_blocks(YOU, &[(own[0], bears)]).is_none());
    assert!(p.game.refuses_blocks(YOU, &[]).is_some());
    assert!(p.game.refuses_blocks(YOU, &[(own[0], lancer), (own[1], lancer)]).is_none());
    // nothing that was declared is lost if adding to it is enough
    assert!(matches!(p.game.changes_blocks(YOU, &[(own[0], lancer)]), Some((_, true))));
    let kept = p.game.nearest_allowed_blocks(YOU, &[(own[0], lancer)]);
    assert_eq!(kept, [(own[0], lancer), (own[1], lancer)]);
}

#[test]
fn nothing_has_to_block_what_has_left() {
    let mut p = with_lands();
    let attackers = p.field(ME, &["Grizzly Bears", "Hill Giant"]);
    let own = p.field(YOU, &["Elite Vanguard"]);
    p.run(0);
    fight(&mut p, &attackers, YOU, &own);
    assert!(p.game.refuses_blocks(YOU, &[]).is_some());
    // it is another object now, such as after it was exiled and came back
    p.game.card_mut(attackers[0]).stay += 1;
    assert!(p.game.refuses_blocks(YOU, &[]).is_none());
}

/// Game 88167. Nobody is asked again here, and Java then only takes back the blocks of creatures without the company
/// they need: the end of `PhaseHandler.declareBlockersTurnBasedAction`. The others are not changed for that.
#[test]
fn a_block_without_company_is_taken_back_and_nothing_is_added() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let own = p.field(YOU, &["Orcish Conscripts", "Grizzly Bears", "Hill Giant"]);
    p.moves(ME, &["attack Craw Wurm"]);
    p.moves(YOU, &["Orcish Conscripts blocks Craw Wurm", "Grizzly Bears blocks Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
    let there: Vec<_> = own.iter().map(|id| p.zone(*id) == Zone::Battlefield).collect();
    assert_eq!(there, [true, false, true], "{}", p.log());
}
