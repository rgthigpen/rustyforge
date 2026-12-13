//! Replacement effects, rules that resolved spells leave behind, and triggers that wait. What is
//! right is whatever Forge does; the Java is named where a test depends on it.

mod common;

use common::{ME, Position, YOU};
use forge_engine::Outcome;
use forge_engine::rules::Zone;

const LANDS: &[&str] =
    &["Plains", "Plains", "Plains", "Plains", "Island", "Island", "Swamp", "Swamp", "Mountain", "Mountain", "Forest"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

// --- replacement effects ---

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

// --- triggers ---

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
    assert_eq!(p.log().matches("--- Turn 2: me ---").count(), 1, "{}", p.log());
}

#[test]
fn a_skipped_turn_does_not_happen() {
    let mut p = with_lands();
    p.hand(ME, &["Meditate"]);
    p.moves(ME, &["cast Meditate"]);
    p.run(3);
    let log = p.log();
    assert!(log.contains("--- Turn 2: you ---") && log.contains("--- Turn 3: you ---"), "{log}");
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
    assert!(p.log().contains("--- Turn 4: you ---\nyou draws a card\nGrizzly Bears attacks me"), "{}", p.log());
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
