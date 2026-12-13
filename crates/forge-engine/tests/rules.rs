//! Small situations that must keep working. What is right is whatever Forge does: that is checked
//! by `tools/lockstep.sh`, and if one of these ever disagrees with it, this file is wrong.

mod common;

use common::{ME, Position, YOU, rules};
use forge_engine::rules::{CounterKind, Zone};
use forge_engine::state::CardId;
use forge_engine::{Outcome, PlayerId};

const LANDS: &[&str] = &["Mountain", "Mountain", "Forest", "Forest", "Plains", "Island", "Swamp", "Swamp"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

// --- the stack ---

#[test]
fn a_response_resolves_first() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Giant Growth"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.moves(YOU, &["respond", "cast Giant Growth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_spell_without_legal_targets_does_nothing() {
    let mut p = with_lands();
    let (bear, murder) = (p.field(YOU, &["Grizzly Bears"])[0], p.hand(ME, &["Shock", "Murder"])[1]);
    // Shock kills the target in response to Murder
    p.moves(ME, &["cast Murder", "Grizzly Bears", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(murder)), (Zone::Graveyard, Zone::Graveyard));
    assert!(p.log().contains("Murder has no legal target left"), "{}", p.log());
}

#[test]
fn an_ability_outlives_its_source() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you"]);
    p.moves(YOU, &["respond", "cast Shock", "Prodigal Sorcerer"]);
    p.run(1);
    assert!(!p.board(ME).contains(&"Prodigal Sorcerer"));
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn counterspell_stops_a_creature() {
    let mut p = with_lands();
    p.field(YOU, &["Island"]);
    let bear = p.hand(ME, &["Grizzly Bears"])[0];
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.moves(YOU, &["cast Counterspell", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard);
}

#[test]
fn mana_leak_can_be_paid_for() {
    for (answer, zone) in [("yes", Zone::Battlefield), ("no", Zone::Graveyard)] {
        let mut p = with_lands();
        let bear = p.hand(ME, &["Grizzly Bears"])[0];
        p.hand(YOU, &["Mana Leak"]);
        p.moves(ME, &["cast Grizzly Bears", answer]);
        p.moves(YOU, &["cast Mana Leak", "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(bear), zone, "{answer}\n{}", p.log());
    }
}

// --- combat ---

/// Fights one attacker against some blockers and returns what is left on each side.
fn fight(attacker: &str, blockers: &[&str]) -> (Position, bool, usize) {
    let mut p = Position::new();
    let a = p.field(ME, &[attacker])[0];
    let b = p.field(YOU, blockers);
    p.moves(ME, &[&format!("attack {attacker}")]);
    for name in blockers {
        p.moves(YOU, &[&format!("{name} blocks {attacker}")]);
    }
    p.run(1);
    let alive = b.iter().filter(|id| p.zone(**id) == Zone::Battlefield).count();
    let attacker_lives = p.zone(a) == Zone::Battlefield;
    (p, attacker_lives, alive)
}

#[test]
fn equal_creatures_trade() {
    let (p, attacker, blockers) = fight("Grizzly Bears", &["Grizzly Bears"]);
    assert_eq!((attacker, blockers, p.life(YOU)), (false, 0, 20));
}

#[test]
fn first_strike_kills_before_being_hit() {
    let (_, attacker, blockers) = fight("Youthful Knight", &["Grizzly Bears"]);
    assert_eq!((attacker, blockers), (true, 0));
}

#[test]
fn double_strike_hits_twice() {
    let mut p = Position::new();
    p.field(ME, &["Fencing Ace"]);
    p.moves(ME, &["attack Fencing Ace"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18);
}

#[test]
fn deathtouch_kills_anything() {
    let (_, attacker, blockers) = fight("Typhoid Rats", &["Craw Wurm"]);
    assert_eq!((attacker, blockers), (false, 0));
}

#[test]
fn trample_sends_the_rest_through() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Rancor"]);
    p.moves(ME, &["cast Rancor", "Craw Wurm", "attack Craw Wurm"]);
    p.moves(YOU, &["Grizzly Bears blocks Craw Wurm"]);
    p.run(1);
    // 6 power and 2 from Rancor, less 2 to kill the Bears
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn vigilance_does_not_tap() {
    let mut p = Position::new();
    let angel = p.field(ME, &["Serra Angel"])[0];
    p.moves(ME, &["attack Serra Angel"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16);
    assert!(!p.game.card(angel).tapped);
}

#[test]
fn only_flying_and_reach_block_flying() {
    let mut p = Position::new();
    let flyer = p.field(ME, &["Air Elemental"])[0];
    let (bear, spider) = (p.field(YOU, &["Grizzly Bears"])[0], p.field(YOU, &["Giant Spider"])[0]);
    assert!(!p.game.can_block(bear, flyer));
    assert!(p.game.can_block(spider, flyer));
}

#[test]
fn menace_needs_two_blockers() {
    let (p, attacker, blockers) = fight("Boggart Brute", &["Grizzly Bears"]);
    assert_eq!((attacker, blockers, p.life(YOU)), (true, 1, 17), "a single block is not allowed");
    let (p, attacker, _) = fight("Boggart Brute", &["Grizzly Bears", "Giant Spider"]);
    assert_eq!((attacker, p.life(YOU)), (false, 20));
}

#[test]
fn new_creatures_wait_a_turn_unless_hasty() {
    let mut p = with_lands();
    p.hand(ME, &["Raging Goblin", "Grizzly Bears"]);
    p.moves(ME, &["cast Raging Goblin", "cast Grizzly Bears", "attack Raging Goblin"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(YOU), 17);
}

// --- continuous effects and state-based actions ---

#[test]
fn an_anthem_saves_a_creature_and_damage_wears_off() {
    let mut p = with_lands();
    let (bear, _) = (p.field(ME, &["Grizzly Bears"])[0], p.field(ME, &["Glorious Anthem"]));
    assert_eq!(p.game.card(bear).now.power, 3);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["main1", "cast Shock", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.zone(bear), Zone::Battlefield, "a 3/3 survives 2 damage");
    assert_eq!(p.game.card(bear).damage, 0, "damage wears off");
}

#[test]
fn lords_do_not_count_themselves() {
    let mut p = Position::new();
    let lord = p.field(ME, &["Elvish Archdruid"])[0];
    let elf = p.field(ME, &["Llanowar Elves"])[0];
    let other = p.field(YOU, &["Llanowar Elves"])[0];
    let power = |id| p.game.card(id).now.power;
    assert_eq!((power(lord), power(elf), power(other)), (2, 2, 1));
}

#[test]
fn pump_ends_with_the_turn() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Giant Growth"]);
    p.moves(ME, &["cast Giant Growth", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(bear).now.power), (15, 2));
}

#[test]
fn an_aura_falls_off_and_rancor_returns() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let rancor = p.hand(ME, &["Rancor"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Rancor", "Grizzly Bears"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(rancor), Zone::Hand, "{}", p.log());
}

#[test]
fn an_aura_whose_target_died_never_enters() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let rancor = p.hand(ME, &["Rancor"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Rancor", "Grizzly Bears"]);
    p.moves(YOU, &["respond", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    // it went from the stack to the graveyard, so it does not return
    assert_eq!(p.zone(rancor), Zone::Graveyard);
}

#[test]
fn equipment_stays_when_the_creature_dies() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.field(ME, &["Vulshok Morningstar"]);
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"]);
    p.moves(ME, &["use Vulshok Morningstar", "Grizzly Bears", "attack Grizzly Bears"]);
    p.moves(YOU, &["main2", "cast Murder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bear)), (16, Zone::Graveyard));
    assert!(p.board(ME).contains(&"Vulshok Morningstar"));
}

#[test]
fn the_legend_rule_keeps_one() {
    let mut p = with_lands();
    p.field(ME, &["Isamaru, Hound of Konda"]);
    p.field(YOU, &["Isamaru, Hound of Konda"]);
    p.hand(ME, &["Isamaru, Hound of Konda"]);
    p.moves(ME, &["cast Isamaru, Hound of Konda"]);
    p.run(1);
    let count = |who| p.board(who).iter().filter(|n| n.starts_with("Isamaru")).count();
    assert_eq!((count(ME), count(YOU)), (1, 1));
}

#[test]
fn hexproof_stops_only_opponents() {
    let mut p = with_lands();
    let scout = p.field(ME, &["Gladecover Scout"])[0];
    p.hand(ME, &["Giant Growth"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Giant Growth", "Gladecover Scout", "attack Gladecover Scout"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(scout)), (16, Zone::Battlefield));
    // Shock could not have been aimed at it
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 18);
}

// --- counters, planeswalkers and Sagas ---

fn counters(p: &Position, id: forge_engine::state::CardId) -> Vec<(String, i32)> {
    p.game.card(id).counters.iter().map(|(k, n)| (k.name().to_owned(), *n)).collect()
}

#[test]
fn a_planeswalker_is_used_once_a_turn_and_attacked() {
    let mut p = with_lands();
    p.field(ME, &["Island"]);
    let jace = p.hand(ME, &["Jace Beleren"])[0];
    p.field(YOU, &["Serra Angel"]);
    p.moves(ME, &["cast Jace Beleren", "use Jace Beleren"]);
    p.run(1);
    assert_eq!(counters(&p, jace), [("LOYALTY".to_owned(), 5)], "3 and 2 more\n{}", p.log());
    // a loyalty ability does not work in the turn of somebody else
    p.moves(YOU, &["attack Serra Angel at Jace Beleren"]);
    p.run(1);
    assert_eq!((counters(&p, jace), p.life(ME)), (vec![("LOYALTY".to_owned(), 1)], 20), "{}", p.log());
    p.run(1);
    p.moves(YOU, &["attack Serra Angel at Jace Beleren"]);
    p.run(1);
    assert_eq!((p.zone(jace), p.life(ME)), (Zone::Graveyard, 20), "{}", p.log());
}

#[test]
fn a_saga_tells_its_chapters_and_ends() {
    let mut p = with_lands();
    p.field(ME, &["Plains"]);
    let saga = p.hand(ME, &["History of Benalia"])[0];
    p.moves(ME, &["cast History of Benalia"]);
    p.run(1);
    let knights = |p: &Position| p.board(ME).iter().filter(|n| **n == "Knight Token").count();
    assert_eq!((knights(&p), counters(&p, saga)), (1, vec![("LORE".to_owned(), 1)]), "{}", p.log());
    p.run(2);
    assert_eq!((knights(&p), counters(&p, saga)), (2, vec![("LORE".to_owned(), 2)]), "{}", p.log());
    p.moves(ME, &["attack Knight Token"]);
    p.run(2);
    // chapter III gives them +2/+1 before the Saga goes
    assert_eq!((p.zone(saga), p.life(YOU)), (Zone::Graveyard, 16), "{}", p.log());
}

#[test]
fn stun_counters_go_before_it_untaps() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Procrastinate"]);
    p.moves(ME, &["cast Procrastinate", "1", "Grizzly Bears"]);
    p.run(2);
    assert_eq!((p.game.card(bear).tapped, counters(&p, bear)), (true, vec![("STUN".to_owned(), 1)]), "{}", p.log());
    p.run(2);
    assert_eq!((p.game.card(bear).tapped, counters(&p, bear)), (true, vec![]), "{}", p.log());
    p.run(2);
    assert!(!p.game.card(bear).tapped);
}

#[test]
fn a_shield_counter_takes_one_hit() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Boon of Safety"]);
    p.hand(YOU, &["Shock", "Murder"]);
    p.field(YOU, &["Swamp"]);
    p.moves(ME, &["cast Boon of Safety", "Grizzly Bears"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), counters(&p, bear)), (Zone::Battlefield, vec![]), "{}", p.log());
    p.moves(YOU, &["cast Murder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard);
}

#[test]
fn a_copied_spell_can_aim_elsewhere() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Mountain"]);
    p.hand(ME, &["Shock", "Reverberate"]);
    p.moves(ME, &["cast Shock", "you", "cast Reverberate", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, 18), "{}", p.log());
    // the copy is gone, not in a graveyard
    assert_eq!(p.game.player(ME).graveyard.len(), 2, "{}", p.log());
}

#[test]
fn proliferate_adds_one_of_each_kind() {
    let mut p = with_lands();
    let jace = p.field(ME, &["Jace Beleren"])[0];
    p.game.card_mut(jace).counters = vec![(CounterKind::Loyalty, 3), (CounterKind::Named("OIL".into()), 1)];
    p.hand(ME, &["Steady Progress"]);
    p.moves(ME, &["cast Steady Progress", "Jace Beleren"]);
    p.run(1);
    assert_eq!(counters(&p, jace), [("LOYALTY".to_owned(), 4), ("OIL".to_owned(), 2)], "{}", p.log());
}

#[test]
fn ten_poison_counters_lose_the_game() {
    let mut p = Position::new();
    p.game.player_mut(YOU).counters = vec![(CounterKind::Named("POISON".into()), 10)];
    assert_eq!(p.run(1), Outcome::Finished(Some(ME)));
}

#[test]
fn life_totals_can_be_set_at_once() {
    let mut p = with_lands();
    p.field(ME, &["Swamp"]);
    p.game.player_mut(ME).life = 4;
    p.hand(ME, &["Repay in Kind"]);
    p.moves(ME, &["cast Repay in Kind"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (4, 4), "{}", p.log());
}

#[test]
fn goaded_creatures_attack() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Disrupt Decorum"]);
    p.moves(ME, &["cast Disrupt Decorum"]);
    p.run(2);
    // it did not choose to, and the next turn it does not have to
    assert_eq!((p.game.card(bear).tapped, p.life(ME)), (true, 18), "{}", p.log());
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn a_detained_creature_does_nothing() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let goblin = p.field(ME, &["Raging Goblin"])[0];
    p.hand(ME, &["Inaction Injunction"]);
    p.moves(ME, &["cast Inaction Injunction", "Grizzly Bears"]);
    p.run(1);
    assert!(!p.game.can_block(bear, goblin), "{}", p.log());
    // until my next turn
    p.run(2);
    assert!(p.game.can_block(bear, goblin), "{}", p.log());
}

#[test]
fn life_totals_change_places_only_in_the_upkeep() {
    let mut p = with_lands();
    p.field(ME, &["Mirror Universe"]);
    p.game.player_mut(ME).life = 3;
    p.moves(ME, &["upkeep", "use Mirror Universe"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 3), "{}", p.log());
}

#[test]
fn a_tied_vote_has_an_outcome_of_its_own() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Tyrant's Choice"]);
    p.moves(ME, &["cast Tyrant's Choice", "Death"]);
    p.moves(YOU, &["Torture"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bear)), (16, Zone::Battlefield), "{}", p.log());

    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Tyrant's Choice"]);
    p.moves(ME, &["cast Tyrant's Choice", "Death"]);
    p.moves(YOU, &["Death"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bear)), (20, Zone::Graveyard), "{}", p.log());
}

#[test]
fn an_opponent_makes_two_piles() {
    let mut p = with_lands();
    p.hand(ME, &["Fact or Fiction"]);
    p.put(ME, Zone::Library, &["Shock", "Murder"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["cast Fact or Fiction"]);
    p.moves(YOU, &["Shock"]);
    p.run(1);
    // with nothing said, I take the first pile, which is Shock alone
    let names =
        |list: &[forge_engine::state::CardId]| list.iter().map(|id| p.game.name(*id).to_owned()).collect::<Vec<_>>();
    let me = p.game.player(ME);
    assert!(names(&me.hand).contains(&"Shock".to_owned()), "{}", p.log());
    assert_eq!(names(&me.graveyard).len(), 5, "four cards and the spell\n{}", p.log());
}

#[test]
fn a_state_triggers_once_until_it_resolves() {
    let mut p = with_lands();
    let centurion = p.field(ME, &["Synod Centurion"])[0];
    p.run(1);
    assert_eq!(p.zone(centurion), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.log().matches("Synod Centurion triggers").count(), 1, "{}", p.log());
}

#[test]
fn manabond_counters_make_lands_of_creatures() {
    let mut p = with_lands();
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Wrath of Sod"]);
    p.moves(ME, &["cast Wrath of Sod"]);
    p.run(1);
    let angel = p.game.card(angel);
    let types: Vec<_> = angel.rules.types.core.iter().map(|t| t.name()).collect();
    assert_eq!((types, angel.now.kws), (vec!["Land"], forge_engine::rules::KwSet::EMPTY), "{}", p.log());
    assert_eq!(angel.rules.activated.len(), 1, "it makes white mana");
}

#[test]
fn an_activated_ability_is_copied() {
    let mut p = with_lands();
    p.field(ME, &["Kurkesh, Onakke Ancient", "Aeolipile"]);
    let armasaur = p.field(YOU, &["Runic Armasaur"]);
    p.moves(ME, &["use Aeolipile", "you", "yes", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "the ability and its copy\n{}", p.log());
    // it only notices creatures and lands, and no mana abilities
    assert!(!p.log().contains("Runic Armasaur triggers"), "{}", p.log());
    assert_eq!(p.zone(armasaur[0]), Zone::Battlefield);
}

#[test]
fn a_land_that_is_played_enters_like_any_other() {
    let mut p = with_lands();
    p.field(ME, &["Mythweaver Poq"]);
    p.hand(ME, &["Forest"]);
    p.moves(ME, &["play Forest"]);
    p.run(1);
    assert_eq!(p.log().matches("Mythweaver Poq triggers").count(), 1, "{}", p.log());
}

#[test]
fn only_the_first_time_it_is_tapped_counts() {
    let mut p = with_lands();
    p.field(ME, &["Captain America, Living Legend", "Prodigal Sorcerer"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you", "use Prodigal Sorcerer", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "untapped once\n{}", p.log());
    assert_eq!(p.log().matches("Living Legend triggers").count(), 1, "{}", p.log());
}

#[test]
fn a_creature_becomes_renowned_only_once() {
    let mut p = with_lands();
    let blade = p.field(ME, &["Topan Freeblade"])[0];
    p.moves(ME, &["attack Topan Freeblade", "attack Topan Freeblade"]);
    p.run(3);
    assert_eq!(p.game.card(blade).now.power, 3, "{}", p.log());
    assert!(p.game.card(blade).renowned, "{}", p.log());
}

#[test]
fn an_ability_is_countered_unless_its_price_is_paid() {
    // nothing is left to pay with
    let mut p = Position::new();
    let mage = p.field(ME, &["Prodigal Sorcerer"])[0];
    let titan = p.field(YOU, &["Frost Titan"])[0];
    p.moves(ME, &["use Prodigal Sorcerer", "Frost Titan"]);
    p.run(1);
    assert_eq!(p.game.card(titan).damage, 0, "{}", p.log());
    assert!(p.log().contains("is countered"), "{}", p.log());
    assert_eq!(p.zone(mage), Zone::Battlefield);

    let mut p = Position::new();
    p.field(ME, &["Prodigal Sorcerer"]);
    p.field(YOU, &["Amulet of Safekeeping"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

// --- triggers ---

#[test]
fn simultaneous_deaths_see_each_other() {
    let mut p = with_lands();
    p.field(ME, &["Blood Artist", "Llanowar Elves"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(YOU, &["Pyroclasm"]);
    p.moves(YOU, &["cast Pyroclasm"]);
    p.moves(ME, &["you", "you", "you"]);
    p.run(2);
    // Blood Artist sees itself and both others die
    assert_eq!((p.life(ME), p.life(YOU)), (23, 17), "{}", p.log());
}

#[test]
fn thragtusk_enters_and_leaves() {
    let mut p = with_lands();
    p.hand(ME, &["Thragtusk"]);
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"]);
    p.moves(ME, &["cast Thragtusk"]);
    p.moves(YOU, &["main2", "cast Murder", "Thragtusk"]);
    p.run(1);
    assert_eq!(p.life(ME), 25);
    assert!(p.board(ME).contains(&"Beast Token"), "{}", p.log());
}

#[test]
fn a_flickered_creature_is_a_new_object() {
    let mut p = with_lands();
    let tusk = p.field(ME, &["Thragtusk"])[0];
    p.hand(ME, &["Giant Growth", "Cloudshift"]);
    p.moves(ME, &["cast Giant Growth", "Thragtusk", "cast Cloudshift", "Thragtusk"]);
    p.run(1);
    // Cloudshift resolves first; Giant Growth then has no target
    assert_eq!((p.life(ME), p.game.card(tusk).now.power), (25, 5));
    assert!(p.log().contains("Giant Growth has no legal target left"), "{}", p.log());
    assert!(p.board(ME).contains(&"Beast Token"));
}

#[test]
fn kicker_is_optional() {
    for (kick, life) in [("yes", 15), ("no", 18)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        p.hand(ME, &["Goblin Bushwhacker"]);
        p.moves(ME, &["cast Goblin Bushwhacker", kick, "attack Grizzly Bears"]);
        if kick == "yes" {
            p.moves(ME, &["attack Goblin Bushwhacker"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{kick}\n{}", p.log());
    }
}

#[test]
fn prowess_and_cast_triggers_resolve_before_the_spell() {
    let mut p = with_lands();
    p.field(ME, &["Monastery Swiftspear", "Young Pyromancer"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["attack Monastery Swiftspear", "cast Shock", "you"]);
    p.run(1);
    assert!(p.life(YOU) <= 17, "{}", p.log());
    assert!(p.board(ME).contains(&"Elemental Token"));
}

#[test]
fn life_gain_triggers_see_each_gain() {
    let mut p = with_lands();
    let mate = p.field(ME, &["Ajani's Pridemate"])[0];
    p.hand(ME, &["Thragtusk"]);
    p.moves(ME, &["cast Thragtusk"]);
    p.run(1);
    assert_eq!(p.game.card(mate).counters, [(CounterKind::P1P1, 1)]);
}

// --- costs, amounts and choices ---

#[test]
fn x_is_what_you_pay() {
    let mut p = with_lands();
    p.hand(ME, &["Blaze"]);
    p.moves(ME, &["cast Blaze", "5", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 15);
}

#[test]
fn divided_damage_is_split_as_chosen() {
    let mut p = with_lands();
    let (elf, bear) = (p.field(YOU, &["Llanowar Elves"])[0], p.field(YOU, &["Grizzly Bears"])[0]);
    p.hand(ME, &["Arc Lightning"]);
    p.moves(ME, &["cast Arc Lightning", "Llanowar Elves", "Grizzly Bears", "1"]);
    p.run(1);
    assert_eq!((p.zone(elf), p.zone(bear)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
}

#[test]
fn payment_keeps_the_right_colors() {
    // only the Island can pay for blue, and the two Forests for the Bears
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Rootbound Crag", "Island"]);
    p.hand(ME, &["Grizzly Bears", "Shock", "Preordain"]);
    p.moves(ME, &["cast Shock", "you", "cast Preordain", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn check_lands_look_at_other_lands() {
    for (others, tapped) in [(&["Forest"][..], false), (&["Island"][..], true)] {
        let mut p = Position::new();
        p.field(ME, others);
        let crag = p.hand(ME, &["Rootbound Crag"])[0];
        p.moves(ME, &["play Rootbound Crag"]);
        p.run(1);
        assert_eq!(p.game.card(crag).tapped, tapped);
    }
}

#[test]
fn a_fight_uses_both_powers() {
    let mut p = with_lands();
    let (wurm, bear) = (p.field(ME, &["Craw Wurm"])[0], p.field(YOU, &["Grizzly Bears"])[0]);
    p.hand(ME, &["Prey Upon"]);
    p.moves(ME, &["cast Prey Upon", "Craw Wurm", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.zone(bear)), (Zone::Battlefield, Zone::Graveyard));
    assert!(p.log().contains("Grizzly Bears deals 2 damage to Craw Wurm"));
}

#[test]
fn modes_are_chosen_on_casting() {
    let mut p = with_lands();
    p.hand(ME, &["Boros Charm"]);
    p.moves(ME, &["cast Boros Charm", "CARDNAME deals 4 damage to target player or planeswalker.", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn a_search_can_fail() {
    let mut p = with_lands();
    p.hand(ME, &["Wood Elves"]);
    p.moves(ME, &["cast Wood Elves", "nothing"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), LANDS.len() + 1, "found nothing by choice");

    let mut p = with_lands();
    p.hand(ME, &["Wood Elves"]);
    p.moves(ME, &["cast Wood Elves", "Forest"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), LANDS.len() + 2, "{}", p.log());
}

// --- the game itself ---

#[test]
fn drawing_from_an_empty_library_loses() {
    let mut p = Position::new();
    p.game.players[1].library.clear();
    p.game.cards.iter_mut().filter(|c| c.owner == YOU).for_each(|c| c.zone = Zone::Nowhere);
    assert_eq!(p.run(2), Outcome::Finished(Some(ME)));
}

#[test]
fn losing_together_is_a_draw() {
    let mut p = with_lands();
    (p.game.players[0].life, p.game.players[1].life) = (0, 0);
    assert_eq!(p.run(1), Outcome::Finished(None));
}

// --- zones ---

/// Puts cards on top of my library, the first on top.
fn on_top(p: &mut Position, names: &[&str]) -> Vec<CardId> {
    let ids = p.put(ME, Zone::Library, names);
    let library = &mut p.game.player_mut(ME).library;
    library.rotate_right(ids.len());
    ids
}

#[test]
fn what_was_exiled_comes_back_when_its_captor_leaves() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let priest = p.hand(ME, &["Banisher Priest", "Shock"])[0];
    p.moves(ME, &["cast Banisher Priest", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Exile, "{}", p.log());
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Banisher Priest"]);
    p.run(1);
    assert_eq!((p.zone(priest), p.zone(bear)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.game.card(bear).controller, YOU);
}

#[test]
fn nothing_is_exiled_if_the_captor_is_already_gone() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Banisher Priest"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Banisher Priest", "Grizzly Bears"]);
    // with the ability on the stack
    p.moves(YOU, &["respond", "respond", "cast Shock", "Banisher Priest"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Banisher Priest").count(), 0, "{}", p.log());
}

#[test]
fn surveil_then_draw_what_is_left() {
    let mut p = with_lands();
    let top = on_top(&mut p, &["Grizzly Bears", "Shock"]);
    p.hand(ME, &["Consider"]);
    p.moves(ME, &["cast Consider", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(top[0]), p.zone(top[1])), (Zone::Graveyard, Zone::Hand), "{}", p.log());
}

#[test]
fn impulse_puts_the_rest_on_the_bottom_in_the_chosen_order() {
    let mut p = with_lands();
    let top = on_top(&mut p, &["Grizzly Bears", "Shock", "Murder", "Rancor"]);
    p.hand(ME, &["Impulse"]);
    p.moves(ME, &["cast Impulse", "Murder", "Rancor", "Grizzly Bears", "Shock"]);
    p.run(1);
    assert_eq!(p.zone(top[2]), Zone::Hand);
    let library = &p.game.player(ME).library;
    assert_eq!(library[library.len() - 3..], [top[3], top[0], top[1]], "{}", p.log());
}

#[test]
fn protean_hulk_finds_no_more_than_six_mana_worth() {
    let mut p = with_lands();
    let hulk = p.field(YOU, &["Protean Hulk"])[0];
    // it is their library that is searched
    let found = p.put(YOU, Zone::Library, &["Craw Wurm", "Grizzly Bears", "Serra Angel"]);
    p.hand(ME, &["Murder"]);
    p.field(ME, &["Swamp"]);
    // once the Angel has used up five, nothing that costs two can be chosen any more
    p.moves(ME, &["cast Murder", "Protean Hulk"]);
    p.moves(YOU, &["Serra Angel"]);
    p.run(1);
    assert_eq!(p.zone(hulk), Zone::Graveyard);
    let zones: Vec<_> = found.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(zones, [Zone::Library, Zone::Library, Zone::Battlefield], "{}", p.log());
}

#[test]
fn you_choose_what_is_discarded() {
    let mut p = with_lands();
    let hand = p.hand(YOU, &["Grizzly Bears", "Shock", "Murder"]);
    p.hand(ME, &["Duress"]);
    p.moves(ME, &["cast Duress", "Murder"]);
    p.run(1);
    let zones: Vec<_> = hand.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(zones, [Zone::Hand, Zone::Hand, Zone::Graveyard], "{}", p.log());
}

#[test]
fn windfall_counts_what_each_player_discarded() {
    let mut p = with_lands();
    p.hand(YOU, &["Grizzly Bears", "Shock", "Murder"]);
    p.hand(ME, &["Windfall"]);
    p.moves(ME, &["cast Windfall"]);
    p.run(1);
    // the land for the turn was all I discarded
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(YOU).hand.len()), (3, 3), "{}", p.log());
}

#[test]
fn exploring_finds_a_land_or_grows() {
    let mut p = with_lands();
    let top = on_top(&mut p, &["Forest", "Shock"]);
    let scouts = p.hand(ME, &["Merfolk Branchwalker", "Merfolk Branchwalker"]);
    p.moves(ME, &["cast Merfolk Branchwalker", "cast Merfolk Branchwalker", "yes"]);
    p.run(1);
    assert_eq!((p.zone(top[0]), p.zone(top[1])), (Zone::Hand, Zone::Graveyard), "{}", p.log());
    let mut sizes: Vec<_> = scouts.iter().map(|id| p.game.card(*id).now.power).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [2, 3]);
}

#[test]
fn serra_avatar_is_shuffled_away_from_wherever_it_dies() {
    let mut p = with_lands();
    let avatar = p.hand(YOU, &["Serra Avatar"])[0];
    p.hand(ME, &["Windfall"]);
    p.moves(ME, &["cast Windfall"]);
    p.run(1);
    assert!(matches!(p.zone(avatar), Zone::Library | Zone::Hand), "{}", p.log());
    assert!(p.log().contains("Serra Avatar triggers"), "{}", p.log());
}

#[test]
fn narcomoeba_only_returns_from_the_library() {
    let mut p = with_lands();
    let top = on_top(&mut p, &["Narcomoeba"])[0];
    p.hand(ME, &["Consider"]);
    p.moves(ME, &["cast Consider", "Narcomoeba", "yes"]);
    p.run(1);
    assert_eq!(p.zone(top), Zone::Battlefield, "{}", p.log());

    let mut p = with_lands();
    let held = p.hand(YOU, &["Narcomoeba", "Shock"])[0];
    p.hand(ME, &["Mind Rot"]);
    p.moves(ME, &["cast Mind Rot", "you"]);
    p.moves(YOU, &["yes"]);
    p.run(1);
    assert_eq!(p.zone(held), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_condition_can_be_about_what_the_effect_targets() {
    for (mine, dies) in [("Isamaru, Hound of Konda", true), ("Grizzly Bears", false)] {
        let mut p = with_lands();
        p.field(ME, &[mine]);
        // one toughness more than either deals without a counter
        let beast = p.field(YOU, &["Beast Token"])[0];
        p.hand(ME, &["Ancient Animus"]);
        p.moves(ME, &["cast Ancient Animus", mine, "Beast Token"]);
        p.run(1);
        assert_eq!(p.zone(beast) != Zone::Battlefield, dies, "{}", p.log());
    }
}

#[test]
fn three_players_play_on_after_one_loses() {
    use forge_engine::Game;
    use forge_engine::agents::Simple;
    let deck = || {
        let mut d = vec![rules("Mountain"); 24];
        d.extend(vec![rules("Raging Goblin"); 18]);
        d.extend(vec![rules("Shock"); 18]);
        d
    };
    let decks = ["a", "b", "c"].map(|n| (n.to_owned(), deck())).to_vec();
    let mut game = Game::new(decks, 7, false);
    let mut agents: Vec<Box<dyn forge_engine::Agent>> = (0..3).map(|_| Box::new(Simple::default()) as _).collect();
    let outcome = game.play(&mut agents, 300).unwrap();
    assert!(matches!(outcome, Outcome::Finished(Some(PlayerId(_)))), "{outcome:?}");
    assert_eq!(game.players.iter().filter(|p| p.lost).count(), 2);
}

#[test]
fn recorded_answers_replay_the_same_game() {
    use forge_engine::agents::{Random, Recorder, Replay};
    use forge_engine::{Agent, Game};
    use std::{cell::RefCell, rc::Rc};
    let deck = || {
        let names = ["Mountain", "Forest", "Shock", "Grizzly Bears", "Arc Lightning", "Goblin Bushwhacker", "Rancor"];
        names.iter().flat_map(|n| vec![rules(n); 8]).collect::<Vec<_>>()
    };
    let game = || Game::new(vec![("a".to_owned(), deck()), ("b".to_owned(), deck())], 3, true);

    let answers = Rc::new(RefCell::new(Vec::new()));
    let mut first = game();
    let mut agents: Vec<Box<dyn Agent>> = (0..2)
        .map(|i| Box::new(Recorder { inner: Box::new(Random::new(i)), answers: Rc::clone(&answers) }) as _)
        .collect();
    let outcome = first.play(&mut agents, 40).unwrap();
    drop(agents);

    let answers = Rc::new(RefCell::new(answers.take().into_iter()));
    let mut second = game();
    let mut agents: Vec<Box<dyn Agent>> = (0..2).map(|_| Box::new(Replay(Rc::clone(&answers))) as _).collect();
    assert_eq!(second.play(&mut agents, 40).unwrap(), outcome);
    assert_eq!(first.log, second.log);
}

#[test]
fn unsupported_cards_are_refused_with_a_reason() {
    use forge_cards::{compile::compile, script::RawCard, types::TypeLists};
    let missing = |line: &str| {
        let script = format!("Name:Test\nManaCost:X R\nTypes:Sorcery\n{line}\nSVar:X:Count$xPaid\nOracle:\n");
        let (raw, _) = RawCard::parse(&script);
        let (card, _) = compile(&raw, &TypeLists::default(), |_| None);
        forge_engine::lower::lower(&card, &TypeLists::default(), &|_| Err("no tokens".to_owned())).err()
    };
    assert_eq!(missing("A:SP$ DealDamage | ValidTgts$ Any | NumDmg$ X"), None);
    // a parameter nobody reads must never be ignored
    let odd = missing("A:SP$ DealDamage | ValidTgts$ Any | NumDmg$ X | Backwards$ True");
    assert_eq!(odd, Some(vec!["param DealDamage Backwards".to_owned()]));
    assert_eq!(missing("A:SP$ RestartGame"), Some(vec!["effect RestartGame".to_owned()]));
}
