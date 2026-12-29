//! Small situations that must keep working. What is right is whatever Forge does: that is checked
//! by `tools/lockstep.sh`, and if one of these ever disagrees with it, this file is wrong.

mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{ME, Position, YOU, rules};
use rf_cards::CoreType;
use rf_engine::rules::{CounterKind, Face, Kw, Zone};
use rf_engine::state::{CardId, Target};
use rf_engine::{Agent, Choice, Decision, Game, Outcome, PlayerId, Question};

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

/// A 6/6 with trample meets these blockers, each of which gets as much as I say or what kills it.
fn trampled(others: &[&str], blockers: &[&str], shares: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, &["Colossal Dreadmaw"]);
    p.field(ME, others);
    p.field(YOU, blockers);
    let blocks: Vec<_> = blockers.iter().map(|b| format!("{b} blocks Colossal Dreadmaw")).collect();
    p.moves(ME, &[&["attack Colossal Dreadmaw"], shares].concat());
    p.moves(YOU, &blocks.iter().map(String::as_str).collect::<Vec<_>>());
    p.run(1);
    p
}

#[test]
fn what_is_lethal_does_not_depend_on_what_changes_the_damage() {
    // 2 and 3 are lethal even if 1 and 2 would do, and the 1 that is left counts twice. Java:
    // `Card.getLethalDamage`, which `VAssignCombatDamage` asks for a person
    let p = trampled(&["Furnace of Rath"], &["Grizzly Bears", "Hill Giant"], &[]);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    // 2 are lethal even if all of it is prevented
    let p = trampled(&[], &["Fog Bank"], &[]);
    assert_eq!((p.life(YOU), p.board(YOU)), (16, vec!["Fog Bank"]), "{}", p.log());
}

#[test]
fn nothing_tramples_past_a_blocker_that_gets_less_than_lethal_damage() {
    let p = trampled(&["Furnace of Rath"], &["Grizzly Bears", "Hill Giant"], &["then 1"]);
    // it dies because the damage is doubled, but all the rest has to go to the other one
    assert_eq!((p.life(YOU), p.board(YOU).len()), (20, 0), "{}", p.log());
    assert!(p.log().contains("deals 10 damage to Hill Giant"), "{}", p.log());
}

#[test]
fn one_damage_is_lethal_with_deathtouch_and_the_rest_tramples() {
    let mut p = with_lands();
    p.field(ME, &["Typhoid Rats"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Rancor"]);
    p.moves(ME, &["cast Rancor", "Typhoid Rats", "attack Typhoid Rats"]);
    p.moves(YOU, &["Craw Wurm blocks Typhoid Rats"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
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

/// Java: `MagicStack.adjustAuraHost` only looks for an Aura in the graveyard if its script says
/// `EnchantedBy`. With `AttachedBy` it counts what was on it.
#[test]
fn an_aura_remembers_its_counters_when_the_creature_dies() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let aura = p.hand(ME, &["Private Research"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Private Research", "Grizzly Bears"]);
    p.run(1);
    p.game.card_mut(aura).counters.push((CounterKind::Named("PAGE".into()), 2));
    let before = p.game.player(ME).hand.len();
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(aura), p.game.player(ME).hand.len()), (Zone::Graveyard, before + 2), "{}", p.log());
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

fn counters(p: &Position, id: rf_engine::state::CardId) -> Vec<(String, i32)> {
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
fn a_copy_can_keep_a_target_that_is_gone() {
    for (keeps, life) in [("yes", 20), ("no", 18)] {
        let mut p = with_lands();
        let bear = p.field(YOU, &["Grizzly Bears"])[0];
        p.field(ME, &["Mountain"]);
        p.field(YOU, &["Mountain"]);
        p.hand(ME, &["Shock", "Reverberate"]);
        p.hand(YOU, &["Lightning Bolt"]);
        p.moves(ME, &["cast Shock", "Grizzly Bears", "cast Reverberate", keeps]);
        p.moves(YOU, &["cast Lightning Bolt", "Grizzly Bears"]);
        if keeps == "no" {
            p.moves(ME, &["you"]);
        }
        p.run(1);
        assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, life), "{}", p.log());
    }
}

#[test]
fn what_the_first_of_several_players_sacrifices_does_not_notice_it() {
    // Java looks for what triggered after the last of them, and starts anew with each one
    let mut p = Position::new();
    let both = [p.field(ME, &["Jund Sojourners", "Possessed Portal"])[0], p.field(YOU, &["Jund Sojourners"])[0]];
    p.run(1);
    assert_eq!(both.map(|id| p.zone(id)), [Zone::Graveyard; 2], "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (19, 20), "{}", p.log());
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
        |list: &[rf_engine::state::CardId]| list.iter().map(|id| p.game.name(*id).to_owned()).collect::<Vec<_>>();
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
    assert_eq!((types, angel.now.kws), (vec!["Land"], rf_engine::rules::KwSet::EMPTY), "{}", p.log());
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

/// "Life lost this way" is what the opponent really lost, not what Exsanguinate asked for.
#[test]
fn exsanguinate_gains_only_the_life_that_was_lost() {
    let life_after = |mine: &[&str], theirs: &[&str]| {
        let mut p = with_lands();
        p.field(ME, &["Swamp", "Swamp"]);
        p.field(ME, mine);
        p.field(YOU, theirs);
        p.hand(ME, &["Exsanguinate"]);
        p.moves(ME, &["cast Exsanguinate", "2"]);
        p.run(1);
        (p.life(ME), p.life(YOU))
    };
    assert_eq!(life_after(&[], &[]), (22, 18));
    assert_eq!(life_after(&[], &["Platinum Emperion"]), (20, 20), "their life total can't change");
    assert_eq!(life_after(&["Bloodletter of Aclazotz"], &[]), (24, 16), "they lose twice as much");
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
    use rf_engine::Game;
    use rf_engine::agents::Simple;
    let deck = || {
        let mut d = vec![rules("Mountain"); 24];
        d.extend(vec![rules("Raging Goblin"); 18]);
        d.extend(vec![rules("Shock"); 18]);
        d
    };
    let decks = ["a", "b", "c"].map(|n| (n.to_owned(), deck())).to_vec();
    let mut game = Game::new(common::library(&[]), decks, 7, false);
    let mut agents: Vec<Box<dyn rf_engine::Agent>> = (0..3).map(|_| Box::new(Simple::default()) as _).collect();
    let outcome = game.play(&mut agents, 300).unwrap();
    assert!(matches!(outcome, Outcome::Finished(Some(PlayerId(_)))), "{outcome:?}");
    assert_eq!(game.players.iter().filter(|p| p.lost).count(), 2);
}

#[test]
fn recorded_answers_replay_the_same_game() {
    use rf_engine::agents::{Random, Recorder, Replay};
    use rf_engine::{Agent, Game};
    use std::{cell::RefCell, rc::Rc};
    let deck = || {
        let names = ["Mountain", "Forest", "Shock", "Grizzly Bears", "Arc Lightning", "Goblin Bushwhacker", "Rancor"];
        names.iter().flat_map(|n| vec![rules(n); 8]).collect::<Vec<_>>()
    };
    let game = || Game::new(common::library(&[]), vec![("a".to_owned(), deck()), ("b".to_owned(), deck())], 3, true);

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
    use rf_cards::{compile::compile, script::RawCard, types::TypeLists};
    let missing = |line: &str| {
        let script = format!("Name:Test\nManaCost:X R\nTypes:Sorcery\n{line}\nSVar:X:Count$xPaid\nOracle:\n");
        let (raw, _) = RawCard::parse(&script);
        let (card, _) = compile(&raw, &TypeLists::default(), |_| None);
        rf_engine::lower::lower(&card, &TypeLists::default(), &|_| Err("no tokens".to_owned())).err()
    };
    assert_eq!(missing("A:SP$ DealDamage | ValidTgts$ Any | NumDmg$ X"), None);
    // a parameter nobody reads must never be ignored
    let odd = missing("A:SP$ DealDamage | ValidTgts$ Any | NumDmg$ X | Backwards$ True");
    assert_eq!(odd, Some(vec!["param DealDamage Backwards".to_owned()]));
    assert_eq!(missing("A:SP$ Subgame"), Some(vec!["effect Subgame".to_owned()]));
}

// --- several faces ---

#[test]
fn an_adventure_comes_back_as_a_creature() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let knight = p.hand(ME, &["Rimrock Knight"])[0];
    p.moves(ME, &["cast Boulder Rush", "Grizzly Bears", "cast Rimrock Knight"]);
    p.run(1);
    assert_eq!(p.zone(knight), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(bear).now.power, 2);
}

#[test]
fn a_countered_adventure_is_over() {
    let mut p = with_lands();
    p.field(YOU, &["Island"]);
    p.field(ME, &["Grizzly Bears"]);
    let knight = p.hand(ME, &["Rimrock Knight"])[0];
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Boulder Rush", "Grizzly Bears"]);
    p.moves(YOU, &["respond", "cast Counterspell", "Boulder Rush"]);
    p.run(1);
    assert_eq!(p.zone(knight), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.name(knight), "Rimrock Knight");
}

#[test]
fn a_modal_card_can_be_a_land() {
    let mut p = Position::new();
    let card = p.hand(ME, &["Kazandu Mammoth"])[0];
    p.moves(ME, &["play Kazandu Valley"]);
    p.run(1);
    assert_eq!(p.board(ME), ["Kazandu Valley"]);
    assert!(p.game.card(card).tapped);
}

#[test]
fn a_fused_spell_does_both_halves() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Far"]);
    p.moves(ME, &["cast Far // Away with Fuse", "Craw Wurm", "you"]);
    p.run(1);
    assert_eq!((p.zone(bears[0]), p.zone(bears[1])), (Zone::Graveyard, Zone::Hand), "{}", p.log());
}

/// Java: what a split card with Fuse does when it is cast with flashback is both halves.
#[test]
fn a_split_card_with_fuse_does_both_halves_with_flashback() {
    let mut p = with_lands();
    p.field(ME, &["Graveyard Scribe"]);
    let bears = p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
    p.put(ME, Zone::Graveyard, &["Far"]);
    p.moves(ME, &["cast Far // Away with Flashback", "Craw Wurm", "you"]);
    p.run(1);
    assert_eq!((p.zone(bears[0]), p.zone(bears[1])), (Zone::Graveyard, Zone::Hand), "{}", p.log());
}

/// Java: `SpellAbility.getSATargetingPlayer` finds the nearest part that targets a player. But what
/// happens to `Targeted` happens to the targets of both halves (`getAllTargetChoices`), so you lose the
/// 2 life of Toil as well, which the card does not say. A recorded game did the same.
#[test]
fn half_a_fused_spell_counts_only_the_player_it_targets() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Toil"]);
    p.hand(YOU, &["Craw Wurm", "Craw Wurm", "Craw Wurm"]);
    p.moves(ME, &["cast Toil // Trouble with Fuse", "me", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 20 - 2 - 3), "{}", p.log());
}

#[test]
fn aftermath_works_once_from_the_graveyard() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains", "Plains"]);
    let bear = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    let card = p.put(ME, Zone::Graveyard, &["Dusk"])[0];
    p.moves(ME, &["cast Dawn"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(card)), (Zone::Hand, Zone::Exile), "{}", p.log());
}

#[test]
fn night_falls_when_nobody_casts_anything() {
    let mut p = Position::new();
    let wolf = p.field(ME, &["Tavern Ruffian"])[0];
    p.run(1);
    assert_eq!(p.game.night, Some(false));
    assert_eq!(p.game.name(wolf), "Tavern Ruffian");
    p.run(1);
    assert_eq!(p.game.night, Some(true));
    assert_eq!((p.game.name(wolf), p.game.card(wolf).now.power), ("Tavern Smasher", 6));
}

#[test]
fn a_disturbed_creature_never_returns_to_the_graveyard() {
    let mut p = with_lands();
    let angler = p.put(ME, Zone::Graveyard, &["Baithook Angler"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Baithook Angler with Disturb"]);
    p.moves(YOU, &["main2", "cast Shock", "Hook-Haunt Drifter"]);
    p.run(1);
    assert!(p.log().contains("Hook-Haunt Drifter resolves"), "{}", p.log());
    assert_eq!(p.zone(angler), Zone::Exile);
}

// --- other ways to cast ---

#[test]
fn a_bestowed_aura_becomes_a_creature() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let dryad = p.hand(ME, &["Leafcrown Dryad"])[0];
    p.hand(YOU, &["Murder"]);
    p.moves(ME, &["cast Leafcrown Dryad with Bestow", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.game.card(bear).now.power, p.game.card(dryad).attached_to), (4, Some(bear)), "{}", p.log());
    p.moves(YOU, &["cast Murder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(dryad)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
    assert_eq!((p.game.card(dryad).now.power, p.game.card(dryad).attached_to), (2, None));
}

#[test]
fn a_bestowed_aura_without_a_target_is_a_creature() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let dryad = p.hand(ME, &["Leafcrown Dryad"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Leafcrown Dryad with Bestow", "Grizzly Bears"]);
    p.moves(YOU, &["respond", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(dryad), p.game.card(dryad).now.power), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn a_morph_is_turned_up_without_the_stack() {
    let mut p = with_lands();
    p.field(ME, &["Mountain", "Mountain"]);
    let goat = p.hand(ME, &["Battering Craghorn"])[0];
    p.moves(ME, &["cast Battering Craghorn with FaceDown", "main2", "special TurnUp Battering Craghorn"]);
    p.run(1);
    assert!(p.log().contains("a face-down card resolves"), "{}", p.log());
    assert_eq!((p.game.name(goat), p.game.card(goat).now.power), ("Battering Craghorn", 3));
}

#[test]
fn a_foretold_card_waits_a_turn() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let card = p.hand(ME, &["Doomskar"])[0];
    p.moves(ME, &["special Foretell Doomskar"]);
    p.run(2);
    assert_eq!(p.zone(card), Zone::Exile, "{}", p.log());
    assert!(!p.game.card(card).rules.is(CoreType::Sorcery), "it is face down, so nothing can count it as a sorcery");
    p.moves(ME, &["cast Doomskar with Foretold"]);
    p.run(1);
    assert_eq!((p.zone(card), p.zone(bear)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
}

#[test]
fn madness_is_cast_or_lost() {
    for (answer, zone) in [("cast Basking Rootwalla", Zone::Battlefield), ("nothing", Zone::Graveyard)] {
        let mut p = with_lands();
        let lizard = p.hand(ME, &["Basking Rootwalla"])[0];
        p.hand(YOU, &["Mind Rot"]);
        p.run(1);
        p.moves(YOU, &["cast Mind Rot", "me"]);
        p.moves(ME, &[answer]);
        p.run(1);
        assert_eq!(p.zone(lizard), zone, "{}", p.log());
        assert!(p.log().contains("Play Madness"), "{}", p.log());
    }
}

#[test]
fn a_suspended_spell_is_free_later() {
    let mut p = with_lands();
    p.hand(ME, &["Rift Bolt"]);
    p.moves(ME, &["special Suspend Rift Bolt"]);
    p.run(2);
    assert_eq!(p.life(YOU), 20);
    p.moves(ME, &["cast Rift Bolt", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn overload_hits_everything() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Vulshok Morningstar"])[0];
    let yours = p.field(YOU, &["Vulshok Morningstar", "Vulshok Morningstar"]);
    p.hand(ME, &["Vandalblast"]);
    p.moves(ME, &["cast Vandalblast with Overload"]);
    p.run(1);
    assert_eq!(p.zone(mine), Zone::Battlefield);
    assert!(yours.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
}

#[test]
fn buyback_returns_the_spell() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let card = p.hand(ME, &["Capsize"])[0];
    p.moves(ME, &["cast Capsize with Buyback", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(card)), (Zone::Hand, Zone::Hand), "{}", p.log());
}

#[test]
fn rebound_casts_it_again() {
    let mut p = with_lands();
    let card = p.hand(ME, &["Staggershock"])[0];
    p.moves(ME, &["cast Staggershock", "you"]);
    p.run(2);
    assert_eq!((p.life(YOU), p.zone(card)), (18, Zone::Exile), "{}", p.log());
    p.moves(ME, &["yes", "cast Staggershock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(card)), (16, Zone::Graveyard), "{}", p.log());
}

#[test]
fn unearthed_creatures_are_exiled_whatever_happens() {
    let mut p = with_lands();
    let zombies = p.put(ME, Zone::Graveyard, &["Dregscape Zombie", "Dregscape Zombie"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Dregscape Zombie", "use Dregscape Zombie", "attack Dregscape Zombie"]);
    p.moves(YOU, &["main2", "cast Shock", "Dregscape Zombie"]);
    p.run(1);
    assert!(p.life(YOU) < 20, "{}", p.log());
    assert!(zombies.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
}

#[test]
fn a_dashing_creature_goes_home() {
    let mut p = with_lands();
    let scout = p.hand(ME, &["Mardu Scout"])[0];
    p.moves(ME, &["cast Mardu Scout with Dash", "attack Mardu Scout"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(scout)), (17, Zone::Hand), "{}", p.log());
}

#[test]
fn the_doors_of_a_room_open_one_by_one() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp"]);
    p.field(ME, &["Grizzly Bears"]);
    p.put(ME, Zone::Library, &["Island", "Island"]);
    let room = p.hand(ME, &["Derelict Attic"])[0];
    p.moves(ME, &["cast Widow's Walk", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!((p.life(YOU), p.life(ME)), (17, 20), "{}", p.log());
    p.moves(ME, &["special UnlockLeft Derelict Attic // Widow's Walk"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert_eq!(p.game.name(room), "Derelict Attic // Widow's Walk");
}

#[test]
fn an_embalmed_creature_is_a_white_zombie_token() {
    let mut p = with_lands();
    let cat = p.put(ME, Zone::Graveyard, &["Sacred Cat"])[0];
    p.moves(ME, &["use Sacred Cat"]);
    p.run(1);
    assert_eq!(p.zone(cat), Zone::Exile);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Sacred Cat");
    let token = p.game.card(token.unwrap_or_else(|| panic!("{}", p.log())));
    assert!(token.token && token.rules.types.has_subtype("Zombie") && token.rules.mana_cost.is_none());
}

#[test]
fn a_miracle_is_cast_when_drawn() {
    let mut p = with_lands();
    // the first turn has no draw step
    p.run(2);
    let card = p.game.place(rules("Thunderous Wrath"), ME, Zone::Nowhere);
    p.game.card_mut(card).zone = Zone::Library;
    p.game.player_mut(ME).library.insert(0, card);
    p.moves(ME, &["yes", "cast Thunderous Wrath", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(card)), (15, Zone::Graveyard), "{}", p.log());
}

#[test]
fn crafting_exiles_the_materials() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains"]);
    let landmark = p.field(ME, &["Oteclan Landmark"])[0];
    let material = p.put(ME, Zone::Graveyard, &["Vulshok Morningstar"])[0];
    p.moves(ME, &["use Oteclan Landmark"]);
    p.run(1);
    assert_eq!(p.zone(material), Zone::Exile, "{}", p.log());
    assert_eq!((p.zone(landmark), p.game.name(landmark)), (Zone::Battlefield, "Oteclan Levitator"));
}

#[test]
fn lands_can_be_played_from_the_graveyard_with_permission() {
    let mut p = Position::new();
    p.field(ME, &["Crucible of Worlds"]);
    let land = p.put(ME, Zone::Graveyard, &["Forest"])[0];
    p.moves(ME, &["play Forest"]);
    p.run(1);
    assert_eq!(p.zone(land), Zone::Battlefield);
}

#[test]
fn a_prepared_spell_is_a_copy_that_is_used_up() {
    let mut p = with_lands();
    let goblin = p.hand(ME, &["Goblin Assistant"])[0];
    p.moves(ME, &["cast Goblin Assistant", "cast Assistant's Spark", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
    assert!(p.game.card(goblin).prepared.is_none() && p.game.player(ME).graveyard.is_empty());
    assert_eq!(p.zone(goblin), Zone::Battlefield);
}

#[test]
fn a_ninja_takes_the_place_of_an_attacker() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let ninja = p.hand(ME, &["Ninja of the Deep Hours"])[0];
    p.moves(ME, &["attack Craw Wurm", "use Ninja of the Deep Hours"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.zone(ninja)), (Zone::Hand, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.life(YOU), 18);
    assert!(p.game.card(ninja).tapped);
}

#[test]
fn cascade_finds_a_cheaper_spell() {
    let mut p = with_lands();
    p.hand(ME, &["Bloodbraid Elf"]);
    let before = p.game.player(ME).library.len();
    for name in ["Shock", "Craw Wurm", "Forest"] {
        let card = p.game.place(rules(name), ME, Zone::Nowhere);
        p.game.card_mut(card).zone = Zone::Library;
        p.game.player_mut(ME).library.insert(0, card);
    }
    p.moves(ME, &["cast Bloodbraid Elf", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    // the Forest and the Wurm went to the bottom
    let library = &p.game.player(ME).library;
    assert_eq!(library.len(), before + 2);
    assert!(library[before..].iter().any(|id| p.game.name(*id) == "Craw Wurm"));
}

#[test]
fn an_adventure_that_would_be_exiled_anyway_goes_where_its_controller_wants() {
    let exiled = "If that card would be put into your graveyard this turn, exile it instead.";
    for (answer, again) in [(exiled, false), ("Adventure", true)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        let knight = p.put(ME, Zone::Graveyard, &["Rimrock Knight"])[0];
        p.hand(ME, &["Mist Lesson"]);
        p.moves(ME, &["cast Mist Lesson", "cast Boulder Rush", answer]);
        p.run(1);
        assert_eq!(p.zone(knight), Zone::Exile, "{}", p.log());
        // only its own text lets it be cast from there
        assert_eq!(p.game.card(knight).adventurer.is_some(), again, "{}", p.log());
    }
}

#[test]
fn a_sorcery_can_return_as_the_creature_on_its_back() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island"]);
    let card = p.put(ME, Zone::Graveyard, &["Startled Awake"])[0];
    p.moves(ME, &["use Startled Awake"]);
    p.run(1);
    assert_eq!((p.zone(card), p.game.name(card)), (Zone::Battlefield, "Persistent Nightmare"), "{}", p.log());
}

#[test]
fn cards_can_get_counters_in_exile() {
    let mut p = with_lands();
    let blade = p.hand(ME, &["Arc Blade"])[0];
    p.moves(ME, &["cast Arc Blade", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(blade)), (18, Zone::Exile), "{}", p.log());
    assert_eq!(p.game.card(blade).counters.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [3]);
}

#[test]
fn a_spell_goes_on_without_its_card() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island"]);
    // Forge puts the card that is cast into the graveyard with the others, while its spell is still there
    let spell = p.put(YOU, Zone::Library, &["Precognitive Perception"])[0];
    let library = p.game.player(YOU).library.clone();
    p.hand(ME, &["Talent of the Telepath"]);
    let hand = p.game.player(ME).hand.len();
    p.game.player_mut(YOU).library =
        std::iter::once(spell).chain(library.into_iter().filter(|c| *c != spell)).collect();
    p.moves(ME, &["main1", "cast Talent of the Telepath", "cast Precognitive Perception"]);
    p.run(1);
    assert_eq!(p.zone(spell), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), hand - 1 + 3, "{}", p.log());
}

#[test]
fn a_token_that_is_a_copy_has_both_sides() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island", "Island"]);
    let angler = p.field(ME, &["Baithook Angler"])[0];
    p.hand(ME, &["Moonrise", "Quick Double"]);
    p.moves(ME, &["cast Moonrise", "main2", "cast Quick Double"]);
    p.run(1);
    let copy = *p.game.battlefield.iter().find(|id| p.game.card(**id).token).unwrap_or_else(|| panic!("{}", p.log()));
    // CR 707.8a: with the same side up, and the other one still there
    for id in [angler, copy] {
        let card = p.game.card(id);
        assert_eq!((card.rules.name.as_str(), card.rules.face), ("Hook-Haunt Drifter", Face::Backside), "{}", p.log());
        assert_eq!(card.whole.name, "Baithook Angler");
    }
}

#[test]
fn what_becomes_a_copy_only_gets_the_side_that_is_up() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island", "Island"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let angler = p.field(YOU, &["Baithook Angler"])[0];
    p.hand(ME, &["Moonrise", "Poor Likeness"]);
    p.moves(ME, &["cast Moonrise", "Baithook Angler", "main2", "cast Poor Likeness", "Hook-Haunt Drifter"]);
    p.run(1);
    let (copy, original) = (&p.game.card(bear).rules, &p.game.card(angler).rules);
    assert_eq!(
        (copy.name.as_str(), original.name.as_str()),
        ("Hook-Haunt Drifter", "Hook-Haunt Drifter"),
        "{}",
        p.log()
    );
    assert_eq!((copy.face, original.face), (Face::Original, Face::Backside));
    // CR 202.3b: only the back itself has the mana value of its front
    assert_eq!((copy.mana_value, original.mana_value), (None, Some(2)));
}

#[test]
fn flashback_is_an_ability_that_can_be_lost() {
    let mut p = with_lands();
    let jailer = p.field(YOU, &["Yixlid Jailer"])[0];
    let bolt = p.put(ME, Zone::Graveyard, &["Firebolt"])[0];
    p.run(1);
    assert!(p.game.card(bolt).rules.ways.is_empty());
    // and it is back when the Jailer is gone
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Yixlid Jailer", "cast Firebolt with Flashback", "you"]);
    p.run(2);
    assert_eq!((p.zone(jailer), p.zone(bolt)), (Zone::Graveyard, Zone::Exile), "{}", p.log());
    assert_eq!(p.life(YOU), 18);
}

#[test]
fn two_sacrifices_take_two_permanents() {
    for bears in [1, 2] {
        let mut p = with_lands();
        p.field(ME, &["Swamp", "Into the Pit"]);
        // the enchantment can pay for itself, so one creature is enough
        p.field(ME, &vec!["Grizzly Bears"; bears]);
        let dispute = p.put(ME, Zone::Library, &["Deadly Dispute"])[0];
        let library = &mut p.game.player_mut(ME).library;
        library.retain(|c| *c != dispute);
        library.insert(0, dispute);
        p.moves(ME, &["cast Deadly Dispute", "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(dispute), Zone::Graveyard, "{}", p.log());
        let gone = p.game.player(ME).graveyard.iter().filter(|c| **c != dispute).count();
        assert_eq!(gone, 2, "{}", p.log());
    }
}

#[test]
fn a_copy_conjures_the_card_itself() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Forest", "Forest", "Gixian Recycler"]);
    p.hand(ME, &["Croaking Counterpart", "Shock"]);
    p.moves(ME, &["main2", "cast Croaking Counterpart", "cast Shock", "Gixian Recycler"]);
    p.run(1);
    let dead = &p.game.player(ME).graveyard;
    let cards: Vec<_> = dead.iter().filter(|c| p.game.name(**c) == "Gixian Recycler").collect();
    assert!(!cards.is_empty(), "{}", p.log());
    // not as small as the copy was
    assert!(cards.iter().all(|c| p.game.card(**c).whole.power == 3 && !p.game.card(**c).token));
}

#[test]
fn a_card_is_itself_wherever_it_went() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp", "Solemn Doomguide"]);
    p.put(ME, Zone::Graveyard, &["Archfiend's Vessel"]);
    p.moves(ME, &["use Archfiend's Vessel"]);
    p.run(1);
    assert_eq!(p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count(), 1, "{}", p.log());
}

#[test]
fn what_changes_a_spell_changes_the_permanent() {
    let mut p = with_lands();
    p.field(ME, &["Wickerwing Effigy"]);
    let bear = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.retain(|c| *c != bear);
    library.insert(0, bear);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    let now = &p.game.card(bear).now;
    assert_eq!((p.zone(bear), now.power, now.toughness), (Zone::Battlefield, 1, 1), "{}", p.log());
}

#[test]
fn half_a_split_card_has_its_own_colour() {
    let mut p = with_lands();
    p.field(ME, &["Island"]);
    // Far is blue, Away is black
    let knight = p.field(YOU, &["White Knight"])[0];
    p.hand(ME, &["Far"]);
    p.moves(ME, &["cast Far"]);
    p.run(1);
    assert_eq!(p.zone(knight), Zone::Hand, "{}", p.log());
}

#[test]
fn a_spell_countered_by_ward_is_still_exiled() {
    let mut p = Position::new();
    // enough for the flashback, not for the ward
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    let djinn = p.field(YOU, &["Waterfall Aerialist"])[0];
    let bolt = p.put(ME, Zone::Graveyard, &["Firebolt"])[0];
    p.moves(ME, &["cast Firebolt with Flashback", "Waterfall Aerialist"]);
    p.run(1);
    assert_eq!((p.zone(djinn), p.zone(bolt)), (Zone::Battlefield, Zone::Exile), "{}", p.log());
}

/// Java: `CounterEffect.removeFromStack`. An ability goes nowhere, and who had it is still known.
#[test]
fn an_ability_can_be_countered() {
    let mut p = with_lands();
    let sorcerer = p.field(ME, &["Prodigal Sorcerer"])[0];
    p.field(YOU, &["Island", "Island", "Island", "Island", "Island", "Island", "Forest"]);
    p.hand(YOU, &["Deny the Witch"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you"]);
    p.moves(YOU, &["respond", "cast Deny the Witch", "CARDNAME deals 1 damage to any target."]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (17, 20), "{}", p.log());
    assert_eq!(p.zone(sorcerer), Zone::Battlefield);
}

#[test]
fn an_ability_can_be_copied_with_another_target() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer", "Lithoform Engine"]);
    let ability = "CARDNAME deals 1 damage to any target.";
    p.moves(ME, &["use Prodigal Sorcerer", "you", "use Lithoform Engine", ability, "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (19, 19), "{}", p.log());
}

/// CR 608.2b: with its only target gone it does nothing.
#[test]
fn countering_an_ability_that_is_gone_does_nothing() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer"]);
    let ability = "Prodigal Sorcerer deals 1 damage to any target.";
    p.field(YOU, &["Island", "Island", "Island", "Island", "Island", "Island", "Forest"]);
    p.hand(YOU, &["Deny the Witch", "Voidslime"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you"]);
    p.moves(YOU, &["respond", "cast Deny the Witch", "cast Voidslime", ability]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 20), "{}", p.log());
}

// --- more ways to cast ---

#[test]
fn awaken_also_wakes_a_land() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Rush of Ice"]);
    p.moves(ME, &["cast Rush of Ice with Awaken", "Forest"]);
    p.run(1);
    assert!(p.game.card(bear).tapped, "{}", p.log());
    let awake: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.card(**id).now.power == 3).collect();
    assert_eq!(awake.len(), 1, "{}", p.log());
}

#[test]
fn prowl_needs_damage_from_a_creature_of_the_same_type() {
    let mut p = with_lands();
    p.field(ME, &["Latchkey Faerie"]);
    p.hand(ME, &["Latchkey Faerie"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["attack Latchkey Faerie", "cast Latchkey Faerie with Prowl"]);
    p.run(1);
    assert_eq!(before - p.game.player(ME).library.len(), 1, "{}", p.log());
}

#[test]
fn a_disguised_creature_has_ward() {
    let mut p = with_lands();
    let ogre = p.hand(ME, &["Shady Informant"])[0];
    // one Mountain is enough for Shock, but not for ward as well
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Shady Informant with FaceDown"]);
    p.moves(YOU, &["main2", "cast Shock", "a face-down card"]);
    for id in p.game.battlefield.clone() {
        let land = p.game.card(id).controller == YOU && p.game.name(id) != "Mountain";
        p.game.card_mut(id).tapped |= land;
    }
    p.run(1);
    assert_eq!((p.zone(ogre), p.game.card(ogre).now.power), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn flash_for_a_sacrifice_only_lasts_the_turn() {
    for (moves, stays) in [(["main1", "cast Armor of Thorns"], true), (["respond", "cast Armor of Thorns"], false)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        let armor = p.hand(ME, &["Armor of Thorns"])[0];
        p.hand(YOU, &["Shock"]);
        if !stays {
            p.moves(YOU, &["cast Shock", "you"]);
        }
        p.moves(ME, &moves);
        p.run(1);
        let end = if stays { Zone::Battlefield } else { Zone::Graveyard };
        assert_eq!(p.zone(armor), end, "{}", p.log());
    }
}

#[test]
fn haste_from_suspend_ends_with_control() {
    let mut p = with_lands();
    let warrior = p.put(ME, Zone::Exile, &["Keldon Halberdier"])[0];
    p.game.card_mut(warrior).counters.push((CounterKind::Named("TIME".into()), 1));
    p.moves(ME, &["cast Keldon Halberdier"]);
    p.run(1);
    let hasty = |p: &Position| p.game.card(warrior).now.kws.has(Kw::Haste);
    assert!(p.zone(warrior) == Zone::Battlefield && hasty(&p), "{}", p.log());
    p.field(YOU, &["Island", "Island", "Island"]);
    p.hand(YOU, &["Control Magic"]);
    p.moves(YOU, &["cast Control Magic"]);
    p.run(1);
    assert_eq!(p.game.card(warrior).controller, YOU, "{}", p.log());
    assert!(!hasty(&p));
}

#[test]
fn a_mutated_creature_is_the_top_one_with_all_abilities() {
    for (top, size) in [("Dreamtail Heron", 3), ("Craw Wurm", 6)] {
        let mut p = with_lands();
        let wurm = p.field(ME, &["Craw Wurm"])[0];
        let heron = p.hand(ME, &["Dreamtail Heron"])[0];
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Dreamtail Heron with Mutate", top]);
        p.run(1);
        let card = p.game.card(wurm);
        assert_eq!((p.game.name(wurm), card.now.power), (top, size), "{}", p.log());
        assert!(card.now.kws.has(Kw::Flying));
        // the trigger of the card that is in there
        assert_eq!(before - p.game.player(ME).library.len(), 1);
        assert_eq!(p.zone(heron), Zone::Nowhere);
    }
}

#[test]
fn every_card_of_a_mutated_creature_dies() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let heron = p.hand(ME, &["Dreamtail Heron"])[0];
    p.moves(ME, &["cast Dreamtail Heron with Mutate", "Grizzly Bears"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(heron)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    assert_eq!((p.game.name(heron), p.game.card(bear).rules.triggers.len()), ("Dreamtail Heron", 0));
}

#[test]
fn melded_cards_leave_together() {
    let mut p = with_lands();
    let rats = p.field(ME, &["Graf Rats"])[0];
    let other = p.field(ME, &["Midnight Scavengers"])[0];
    p.moves(ME, &["use Graf Rats"]);
    p.run(1);
    assert_eq!((p.game.name(rats), p.zone(other)), ("Chittering Host", Zone::Nowhere), "{}", p.log());
    // CR 712.8g: two and five
    assert_eq!(p.game.card(rats).rules.mana_value, Some(7));
    p.field(YOU, &["Island"]);
    p.hand(YOU, &["Far"]);
    p.moves(YOU, &["cast Far", "Chittering Host"]);
    p.run(1);
    assert_eq!((p.zone(rats), p.zone(other)), (Zone::Hand, Zone::Hand), "{}", p.log());
    assert_eq!(p.game.name(rats), "Graf Rats");
}

#[test]
fn amplify_counts_what_is_shown() {
    let mut p = with_lands();
    p.field(ME, &["Forest", "Forest"]);
    let rogon = p.hand(ME, &["Glowering Rogon", "Glowering Rogon", "Craw Wurm"])[0];
    p.moves(ME, &["cast Glowering Rogon", "Glowering Rogon"]);
    p.run(1);
    let big = p.game.battlefield.iter().filter(|id| p.game.card(**id).now.power == 5).count();
    assert_eq!(big, 1, "{}", p.log());
    let _ = rogon;
}

#[test]
fn ripple_casts_cards_of_the_same_name() {
    let mut p = with_lands();
    p.hand(ME, &["Surging Flame"]);
    let more = p.put(ME, Zone::Library, &["Surging Flame"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.retain(|c| *c != more);
    library.insert(0, more);
    p.moves(ME, &["cast Surging Flame", "you", "yes", "cast Surging Flame", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn x_is_known_when_it_is_turned_face_up() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp"]);
    let bane = p.hand(ME, &["Bane of the Living"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Bane of the Living with FaceDown"]);
    p.run(2);
    p.moves(ME, &["special TurnUp Bane of the Living", "2"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(bane)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

#[test]
fn aluren_lets_everyone_cast_small_creatures_at_any_time() {
    let mut p = with_lands();
    p.field(ME, &["Aluren"]);
    let bear = p.hand(YOU, &["Grizzly Bears"])[0];
    // the lands stay untapped, as it is free
    p.moves(YOU, &["main2", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Battlefield, "{}", p.log());
    assert!(p.game.battlefield.iter().all(|id| !p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn a_card_without_plot_can_become_plotted() {
    let mut p = with_lands();
    let wurm = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.retain(|c| *c != wurm);
    library.insert(0, wurm);
    p.hand(ME, &["Make Your Own Luck"]);
    p.moves(ME, &["cast Make Your Own Luck", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    p.moves(ME, &["cast Craw Wurm with Plotted"]);
    p.run(2);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
}

#[test]
fn beaming_up_returns_a_creature_and_exiles_the_spell() {
    let mut p = with_lands();
    p.field(ME, &["Mountain", "Mountain"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let spell = p.put(ME, Zone::Graveyard, &["Transporter Malfunction"])[0];
    p.moves(ME, &["cast Transporter Malfunction with BeamMeUp", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bear), p.zone(spell)), (17, Zone::Hand, Zone::Exile), "{}", p.log());
}

#[test]
fn a_card_exiled_face_down_can_be_played_by_who_may_look() {
    let mut p = with_lands();
    p.field(ME, &["Kheru Mind-Eater"]);
    let bolt = p.hand(YOU, &["Shock"])[0];
    p.moves(ME, &["attack Kheru Mind-Eater"]);
    p.run(1);
    assert_eq!((p.zone(bolt), p.game.card(bolt).face), (Zone::Exile, Face::FaceDown), "{}", p.log());
    assert_eq!((p.game.shown_to(ME), p.game.shown_to(YOU)), (vec![bolt], vec![]));
    let before = p.life(YOU);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(2);
    assert_eq!((before - p.life(YOU), p.zone(bolt)), (2, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_card_can_be_given_embalm() {
    let mut p = with_lands();
    p.field(ME, &["Cursecloth Wrappings"]);
    let bear = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Cursecloth Wrappings", "Grizzly Bears", "use Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Exile, "{}", p.log());
    let token = p.game.battlefield.iter().find(|id| p.game.card(**id).token);
    let token = p.game.card(*token.expect("no token"));
    assert!(token.rules.types.has_subtype("Zombie") && token.rules.mana_cost.is_none());
}

#[test]
fn spells_can_be_given_ripple() {
    let mut p = with_lands();
    p.field(ME, &["Thrumming Stone"]);
    p.hand(ME, &["Shock"]);
    let more = p.put(ME, Zone::Library, &["Shock"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.retain(|c| *c != more);
    library.insert(0, more);
    p.moves(ME, &["cast Shock", "you", "yes", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn cards_in_exile_are_turned_face_up() {
    let mut p = Position::new();
    let pyxis = p.field(ME, &["Pyxis of Pandemonium"])[0];
    let mut top = |player, name: &str| {
        let card = p.put(player, Zone::Library, &[name])[0];
        let library = &mut p.game.player_mut(player).library;
        library.retain(|c| *c != card);
        library.insert(0, card);
        card
    };
    let (wurm, shock) = (top(ME, "Craw Wurm"), top(YOU, "Shock"));
    p.moves(ME, &["use Pyxis of Pandemonium"]);
    p.run(1);
    assert_eq!((p.game.card(wurm).face, p.game.card(shock).face), (Face::FaceDown, Face::FaceDown), "{}", p.log());
    p.field(ME, LANDS);
    p.moves(ME, &["use Pyxis of Pandemonium"]);
    p.run(2);
    assert_eq!(p.zone(pyxis), Zone::Graveyard, "{}", p.log());
    assert_eq!((p.zone(wurm), p.game.card(wurm).now.power), (Zone::Battlefield, 6), "{}", p.log());
    // a sorcery or instant is no permanent once it can be seen
    assert_eq!((p.zone(shock), p.game.card(shock).face), (Zone::Exile, Face::Original));
}

#[test]
fn a_card_can_be_given_suspend() {
    let mut p = with_lands();
    let construct = p.field(ME, &["Epochrasite"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Epochrasite"]);
    p.run(1);
    let card = p.game.card(construct);
    assert!(
        card.zone == Zone::Exile && card.rules.has_suspend && !card.counters.is_empty(),
        "{:?} {}",
        card.changes,
        p.log()
    );
    p.moves(ME, &["cast Epochrasite"]);
    p.run(6);
    assert_eq!(p.zone(construct), Zone::Battlefield, "{}", p.log());
}

#[test]
fn retrace_goes_with_another_cost() {
    let mut p = with_lands();
    p.field(ME, &["Six"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let heron = p.put(ME, Zone::Graveyard, &["Dreamtail Heron"])[0];
    let forest = p.hand(ME, &["Forest"])[0];
    p.moves(ME, &["cast Dreamtail Heron with Mutate", "Craw Wurm", "Dreamtail Heron"]);
    p.run(1);
    assert_eq!((p.zone(heron), p.zone(forest)), (Zone::Nowhere, Zone::Graveyard), "{}", p.log());
    assert!(p.game.card(wurm).now.kws.has(Kw::Flying));
}

#[test]
fn spells_can_be_given_another_cost() {
    let mut p = with_lands();
    p.field(ME, &["Hunting Velociraptor"]);
    let raptors = p.hand(ME, &["Thrash of Raptors"])[0];
    p.moves(ME, &["attack Hunting Velociraptor", "cast Thrash of Raptors with Prowl"]);
    p.run(1);
    assert_eq!(p.zone(raptors), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_trigger_finds_every_card_of_a_mutated_creature() {
    let mut p = with_lands();
    let construct = p.field(ME, &["Epochrasite"])[0];
    let heron = p.hand(ME, &["Dreamtail Heron"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Dreamtail Heron with Mutate", "Epochrasite"]);
    p.moves(YOU, &["main2", "cast Shock", "Epochrasite"]);
    p.run(1);
    // both are exiled, and both are suspended
    for card in [construct, heron] {
        let card = p.game.card(card);
        assert!(card.zone == Zone::Exile && card.rules.has_suspend && !card.counters.is_empty(), "{}", p.log());
    }
}

#[test]
fn every_card_of_a_mutated_creature_goes_into_the_library() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let heron = p.hand(YOU, &["Dreamtail Heron"])[0];
    p.moves(YOU, &["cast Dreamtail Heron with Mutate", "Dreamtail Heron"]);
    p.run(2);
    p.hand(ME, &["Roil Spout"]);
    p.moves(ME, &["cast Roil Spout", "Dreamtail Heron"]);
    p.run(1);
    let mut top = p.game.player(YOU).library[..2].to_vec();
    top.sort_unstable();
    assert_eq!(top, [bear, heron], "{}", p.log());
}

#[test]
fn a_card_remembers_wherever_it_goes() {
    let mut p = with_lands();
    let bear = p.hand(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(bear).remembered.push(Target::Player(YOU));
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.game.card(bear).remembered.len()), (Zone::Battlefield, 1), "{}", p.log());
}

/// What Java does, and surely not what it should do. See `Trigger::mixed_up`.
#[test]
fn effects_of_a_mutated_creature_with_the_same_name_are_mixed_up() {
    let mut p = with_lands();
    p.field(ME, &["Plains"]);
    let nightwatch = p.field(ME, &["Museum Nightwatch"])[0];
    p.hand(ME, &["Cubwarden"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Cubwarden with Mutate", "Cubwarden"]);
    p.run(1);
    let count = |p: &Position, name: &str| p.game.battlefield.iter().filter(|id| p.game.name(**id) == name).count();
    // the trigger for mutating is fine
    assert_eq!((count(&p, "Cat Token"), p.zone(nightwatch)), (2, Zone::Battlefield), "{}", p.log());
    p.game.card_mut(nightwatch).damage = 3;
    p.moves(YOU, &["cast Shock", "Cubwarden"]);
    p.run(1);
    assert_eq!((count(&p, "Cat Token"), count(&p, "Detective Token")), (4, 0), "{}", p.log());
}

// --- paying with help ---

#[test]
fn emerge_costs_less_by_what_is_sacrificed() {
    let mut p = with_lands();
    // {5}{U} with eight lands, so only the Craw Wurm leaves enough for a Shock
    let wurm = p.field(ME, &["Craw Wurm", "Goblin Token"])[0];
    let gryff = p.hand(ME, &["Wretched Gryff", "Shock"])[0];
    p.moves(ME, &["cast Wretched Gryff with Emerge", "Craw Wurm", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.zone(gryff), p.zone(wurm)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    assert_eq!(p.life(YOU), 18);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 2, "{}", p.log());
}

#[test]
fn harmonize_taps_a_creature_to_pay() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let whisper = p.put(ME, Zone::Graveyard, &["Unending Whisper"])[0];
    p.moves(ME, &["cast Unending Whisper with Harmonize", "Craw Wurm"]);
    p.run(1);
    assert!(p.game.card(wurm).tapped && p.zone(whisper) == Zone::Exile, "{}", p.log());
    // six power is more than the five generic mana
    let lands = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(lands, 2, "{}", p.log());
}

#[test]
fn a_creature_haunts_another_one_from_exile() {
    let mut p = with_lands();
    let spirit = p.field(ME, &["Belfry Spirit"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "Belfry Spirit", "Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(spirit), p.zone(bear)), (Zone::Exile, Zone::Graveyard), "{}", p.log());
    // it was not cast, so only the creature that it haunted made Bats
    let bats = p.board(ME).into_iter().filter(|n| *n == "Bat Token").count();
    assert_eq!(bats, 2, "{}", p.log());
}

#[test]
fn recover_pays_or_exiles() {
    for (answer, zone) in [("yes", Zone::Hand), ("no", Zone::Exile)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        let resize = p.put(ME, Zone::Graveyard, &["Resize"])[0];
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", "Grizzly Bears", answer]);
        p.run(1);
        assert_eq!(p.zone(resize), zone, "{}", p.log());
    }
}

#[test]
fn mana_can_be_spent_as_though_it_had_another_color() {
    for (orrery, cast) in [(true, true), (false, false)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        if orrery {
            p.field(ME, &["Chromatic Orrery"]);
            p.hand(ME, &["Shock"]);
            p.moves(ME, &["cast Shock", "you"]);
        } else {
            p.hand(ME, &["Shock"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU) == 18, cast, "{}", p.log());
    }
}

#[test]
fn a_spell_can_be_convoked_if_it_will_have_convoke() {
    let mut p = Position::new();
    let helpers = p.field(ME, &["Chief Engineer", "Grizzly Bears"]);
    let star = p.hand(ME, &["Vulshok Morningstar"])[0];
    p.moves(ME, &["cast Vulshok Morningstar"]);
    p.run(1);
    assert_eq!(p.zone(star), Zone::Battlefield, "{}", p.log());
    assert!(helpers.iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn face_down_creature_spells_can_cost_less() {
    let mut p = Position::new();
    p.field(ME, &["Dream Chisel", "Mountain", "Mountain"]);
    let craghorn = p.hand(ME, &["Battering Craghorn"])[0];
    p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
    p.run(1);
    assert_eq!((p.zone(craghorn), p.game.card(craghorn).face), (Zone::Battlefield, Face::FaceDown), "{}", p.log());
}

#[test]
fn a_card_sees_itself_become_plotted() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let aloe = p.hand(ME, &["Aloe Alchemist"])[0];
    p.moves(ME, &["special Plot Aloe Alchemist", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(aloe), p.life(YOU)), (Zone::Exile, 15), "{}", p.log());
}

#[test]
fn hideaway_keeps_a_card_for_later() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm", "Craw Wurm"]);
    let angel = p.put(ME, Zone::Library, &["Serra Angel"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.rotate_right(1);
    let bridge = p.hand(ME, &["Mosswort Bridge"])[0];
    p.moves(ME, &["play Mosswort Bridge", "Serra Angel"]);
    p.run(1);
    assert_eq!((p.zone(angel), p.game.card(angel).face), (Zone::Exile, Face::FaceDown), "{}", p.log());
    assert!(p.game.shown_to(ME).contains(&angel) && !p.game.shown_to(YOU).contains(&angel));
    p.moves(ME, &["use Mosswort Bridge", "cast Serra Angel"]);
    p.run(2);
    assert_eq!(p.zone(angel), Zone::Battlefield, "{}", p.log());
    assert!(p.game.card(bridge).tapped && !p.game.shown_to(ME).contains(&angel));
}

#[test]
fn a_spell_with_paradigm_comes_back_every_turn() {
    let mut p = with_lands();
    let card = p.hand(ME, &["Decorum Dissertation"])[0];
    p.moves(ME, &["cast Decorum Dissertation", "you"]);
    p.run(2);
    assert_eq!((p.zone(card), p.life(YOU), p.life(ME)), (Zone::Exile, 18, 20), "{}", p.log());
    p.moves(ME, &["yes", "cast Decorum Dissertation", "me"]);
    p.run(1);
    assert_eq!((p.zone(card), p.life(YOU), p.life(ME)), (Zone::Exile, 18, 18), "{}", p.log());
}

// --- other costs ---

#[test]
fn mana_of_any_color_pays_for_the_top_card_of_another_library() {
    let mut p = Position::new();
    p.field(ME, &["Xanathar, Guild Kingpin", "Island"]);
    let shock = p.put(YOU, Zone::Library, &["Shock"])[0];
    p.game.player_mut(YOU).library.rotate_right(1);
    p.moves(ME, &["main1", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.zone(shock), p.life(YOU)), (Zone::Graveyard, 18), "{}", p.log());
}

#[test]
fn an_aura_can_enchant_a_card_in_a_graveyard_and_bring_it_back() {
    let mut p = with_lands();
    let bear = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    let aura = p.hand(ME, &["Animate Dead"])[0];
    p.moves(ME, &["cast Animate Dead", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.zone(aura)), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
    assert!(p.game.card(bear).controller == ME && p.game.card(aura).attached_to == Some(bear), "{}", p.log());
}

#[test]
fn cleave_is_a_second_spell_without_the_words_in_brackets() {
    for (cast, dies) in [("cast Fierce Retribution", false), ("cast Fierce Retribution with Cleave", true)] {
        let mut p = with_lands();
        let bear = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Fierce Retribution"]);
        if dies {
            p.moves(ME, &[cast, "Grizzly Bears"]);
        }
        p.run(1);
        // nothing attacks, so the usual spell has no target
        assert_eq!(p.zone(bear) == Zone::Graveyard, dies, "{}", p.log());
    }
}

#[test]
fn a_spell_can_cost_life_equal_to_its_mana_value() {
    let mut p = Position::new();
    p.field(ME, &["Bolas's Citadel"]);
    let wurm = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["cast Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(ME)), (Zone::Battlefield, 14), "{}", p.log());
}

#[test]
fn x_is_the_mana_value_of_what_is_exiled_to_pay() {
    let mut p = Position::new();
    let [shoal, _, wurm] = p.hand(ME, &["Nourishing Shoal", "Grizzly Bears", "Craw Wurm"])[..] else { panic!() };
    p.moves(ME, &["cast Nourishing Shoal with AltCost", "6"]);
    p.run(1);
    assert_eq!((p.zone(shoal), p.zone(wurm), p.life(ME)), (Zone::Graveyard, Zone::Exile, 26), "{}", p.log());
}

#[test]
fn a_samurai_can_be_cast_for_generic_mana() {
    let mut p = Position::new();
    p.field(ME, &["Kentaro, the Smiling Cat", "Forest"]);
    let retainer = p.hand(ME, &["Devoted Retainer"])[0];
    p.moves(ME, &["cast Devoted Retainer"]);
    p.run(1);
    assert_eq!(p.zone(retainer), Zone::Battlefield, "{}", p.log());
}

#[test]
fn life_can_pay_for_one_colored_mana() {
    let mut p = Position::new();
    p.field(ME, &["Defiler of Vigor", "Mountain"]);
    let bear = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears", "yes"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(ME)), (Zone::Battlefield, 18), "{}", p.log());
}

#[test]
fn a_splice_cost_can_be_something_else_than_mana() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let [ray, stone] = p.hand(ME, &["Glacial Ray", "Torrent of Stone"])[..] else { panic!() };
    let mountains = p.board(ME).into_iter().filter(|n| *n == "Mountain").count();
    p.moves(ME, &["cast Glacial Ray", "Torrent of Stone", "you", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(ray), p.zone(stone), p.zone(bear)), (Zone::Graveyard, Zone::Hand, Zone::Graveyard));
    assert_eq!(p.board(ME).into_iter().filter(|n| *n == "Mountain").count(), mountains - 2, "{}", p.log());
}

#[test]
fn forecast_works_from_the_hand_once_in_the_upkeep() {
    let mut p = with_lands();
    p.field(ME, &["Plains"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let stance = p.hand(ME, &["Steeling Stance"])[0];
    p.moves(ME, &["use Steeling Stance", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(stance), p.zone(bear), p.life(YOU)), (Zone::Hand, Zone::Battlefield, 17), "{}", p.log());
}

#[test]
fn equipment_can_move_at_instant_speed() {
    for (shikari, life) in [(true, 18 - 4), (false, 18)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears", "Vulshok Morningstar"]);
        if shikari {
            p.field(ME, &["Leonin Shikari"]);
        }
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["attack Grizzly Bears", "cast Shock", "you"]);
        if shikari {
            p.moves(ME, &["use Vulshok Morningstar", "Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), if shikari { life } else { life - 2 }, "{}", p.log());
    }
}

#[test]
fn only_the_first_spell_costs_less() {
    let mut p = Position::new();
    // without one in the graveyard it would be 0/0
    p.put(ME, Zone::Graveyard, &["Shock"]);
    p.field(ME, &["Melek, Reforged Researcher", "Swamp", "Swamp"]);
    let rots = p.hand(ME, &["Mind Rot", "Mind Rot"]);
    p.moves(ME, &["cast Mind Rot", "you"]);
    p.run(1);
    assert_eq!((p.zone(rots[0]), p.zone(rots[1])), (Zone::Graveyard, Zone::Hand), "{}", p.log());
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 1, "{}", p.log());
}

#[test]
fn a_spell_can_do_more_in_a_main_phase() {
    for (moves, life) in [
        (["cast Might of Old Krosa", "Grizzly Bears", "attack Grizzly Bears"], 14),
        (["attack Grizzly Bears", "cast Might of Old Krosa", "Grizzly Bears"], 16),
    ] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        p.hand(ME, &["Might of Old Krosa"]);
        // in the second case it waits for combat
        p.moves(ME, if life == 14 { &["main1"] } else { &[] });
        p.moves(ME, &moves);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn offering_takes_the_mana_cost_of_what_is_sacrificed_off() {
    let mut p = with_lands();
    let goblin = p.field(ME, &["Raging Goblin"])[0];
    let patron = p.hand(ME, &["Patron of the Akki"])[0];
    // it can be cast at any time like this
    p.moves(ME, &["end", "cast Patron of the Akki with Offering", "Raging Goblin"]);
    p.run(1);
    assert_eq!((p.zone(patron), p.zone(goblin)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 5, "{}", p.log());
}

/// Whether Imperiosaur can be cast with three Forests and this.
fn casts_imperiosaur_with(more: &str) {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest", more]);
    let saur = p.hand(ME, &["Imperiosaur"])[0];
    p.moves(ME, &["cast Imperiosaur"]);
    p.run(1);
    assert_eq!(p.zone(saur), Zone::Battlefield, "{}", p.log());
}

#[test]
fn some_spells_take_mana_from_basic_lands() {
    casts_imperiosaur_with("Forest");
}

#[test]
#[should_panic(expected = "never happened")]
fn some_spells_take_no_other_mana() {
    casts_imperiosaur_with("Llanowar Elves");
}

#[test]
fn a_spell_that_takes_no_mana_can_be_convoked_and_delved() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears", "Llanowar Elves", "Forest", "Forest"]);
    p.put(ME, Zone::Graveyard, &["Shock", "Shock", "Shock", "Shock", "Shock"]);
    let hogaak = p.put(ME, Zone::Graveyard, &["Hogaak, Arisen Necropolis"])[0];
    p.moves(ME, &["cast Hogaak, Arisen Necropolis"]);
    p.run(1);
    assert_eq!(p.zone(hogaak), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Exile).len(), 5, "{}", p.log());
}

// --- copies that a spell makes of itself ---

#[test]
fn storm_copies_for_every_spell_before_it() {
    let mut p = with_lands();
    p.field(ME, &["Mountain", "Mountain"]);
    p.hand(ME, &["Shock", "Shock", "Grapeshot"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you", "cast Grapeshot", "you"]);
    p.run(1);
    // a copy keeps its target if nothing else is chosen
    assert_eq!(p.life(YOU) + p.life(ME), 40 - 4 - 3, "{}", p.log());
    assert_eq!(p.log().matches("copies Grapeshot").count(), 2, "{}", p.log());
}

#[test]
fn gravestorm_copies_for_every_permanent_that_died() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Shock", "Bitter Ordeal"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears", "cast Bitter Ordeal", "you"]);
    p.run(1);
    assert_eq!(p.log().matches("copies Bitter Ordeal").count(), 1, "{}", p.log());
}

#[test]
fn demonstrate_gives_an_opponent_a_copy_too() {
    let mut p = with_lands();
    let [shock, bear] = p.put(ME, Zone::Graveyard, &["Shock", "Grizzly Bears"])[..] else { panic!() };
    let wurm = p.put(YOU, Zone::Graveyard, &["Craw Wurm"])[0];
    p.hand(ME, &["Healing Technique"]);
    p.moves(ME, &["cast Healing Technique", "Shock", "yes", "Grizzly Bears"]);
    // a card of mine is no target for them
    p.moves(YOU, &["no", "Craw Wurm"]);
    p.run(1);
    assert_eq!([shock, bear, wurm].map(|c| p.zone(c)), [Zone::Hand; 3], "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (23, 26), "{}", p.log());
}

#[test]
fn a_ciphered_card_is_copied_whenever_its_creature_deals_damage() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let slice = p.hand(ME, &["Shadow Slice"])[0];
    p.moves(ME, &["cast Shadow Slice", "you", "yes", "Grizzly Bears", "attack Grizzly Bears", "yes", "you"]);
    p.run(1);
    assert_eq!((p.zone(slice), p.life(YOU)), (Zone::Exile, 20 - 3 - 2 - 3), "{}", p.log());
    p.moves(ME, &["attack Grizzly Bears", "yes", "you"]);
    p.run(2);
    assert_eq!((p.zone(slice), p.life(YOU)), (Zone::Exile, 12 - 2 - 3), "{}", p.log());
}

/// Java: `EncodeEffect` only leaves out tokens, and the copy of a spell is not one.
#[test]
fn the_copy_of_a_spell_with_cipher_may_be_encoded_too() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Island", "Island", "Island", "Island"]);
    let slice = p.hand(ME, &["Shadow Slice"])[0];
    p.hand(ME, &["Twincast"]);
    // the copy resolves first and is asked, then the spell is asked and says no
    p.moves(ME, &["cast Shadow Slice", "you", "respond", "cast Twincast", "yes", "no"]);
    p.run(1);
    assert_eq!((p.zone(slice), p.life(YOU)), (Zone::Graveyard, 20 - 3 - 3), "{}", p.log());
}

#[test]
fn an_ability_can_sacrifice_the_equipment_that_gives_it() {
    let mut p = with_lands();
    let hammer = p.field(ME, &["Grizzly Bears", "Deconstruction Hammer"])[1];
    let other = p.field(ME, &["Deconstruction Hammer"])[0];
    let star = p.field(YOU, &["Vulshok Morningstar"])[0];
    p.moves(ME, &["use Deconstruction Hammer", "Grizzly Bears", "use Grizzly Bears", "Vulshok Morningstar"]);
    p.run(1);
    let zones = [hammer, other, star].map(|c| p.zone(c));
    assert_eq!(zones, [Zone::Graveyard, Zone::Battlefield, Zone::Graveyard], "{}", p.log());
}

#[test]
fn a_spell_with_epic_is_copied_every_upkeep() {
    let mut p = with_lands();
    let hand = p.hand(ME, &["Neverending Torment", "Shock"]);
    let library = p.game.player(YOU).library.len();
    p.moves(ME, &["cast Neverending Torment", "you", "Forest"]);
    p.run(2);
    // one card in hand, so one card each time, and one was drawn
    assert_eq!(p.game.player(YOU).library.len(), library - 2, "{}", p.log());
    p.run(1);
    assert_eq!(p.log().matches("copies Neverending Torment").count(), 1, "{}", p.log());
    assert_eq!(p.zone(hand[1]), Zone::Hand, "no spell can be cast any more: {}", p.log());
}

#[test]
fn a_copy_of_a_legend_can_stay_next_to_it() {
    let mut p = with_lands();
    p.hand(ME, &["Isamaru, Hound of Konda", "Double Major"]);
    p.moves(ME, &["cast Isamaru, Hound of Konda", "cast Double Major", "Isamaru, Hound of Konda"]);
    p.run(1);
    let hounds = p.board(ME).into_iter().filter(|n| *n == "Isamaru, Hound of Konda").count();
    assert_eq!(hounds, 2, "{}", p.log());
}

#[test]
fn an_ability_can_take_off_the_equipment_that_gives_it() {
    let mut p = with_lands();
    let [bear, seeker] = p.field(ME, &["Grizzly Bears", "Heartseeker"])[..] else { panic!() };
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.moves(ME, &["use Heartseeker", "Grizzly Bears", "use Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.card(seeker).attached_to), (Zone::Graveyard, None), "{}", p.log());
    assert!(p.game.card(bear).tapped && p.zone(seeker) == Zone::Battlefield, "{}", p.log());
}

#[test]
fn suspend_can_cost_x_and_give_as_many_counters() {
    let mut p = with_lands();
    let fungus = p.hand(ME, &["Fungal Behemoth"])[0];
    p.moves(ME, &["special Suspend Fungal Behemoth", "3"]);
    p.run(1);
    let time = CounterKind::Named("TIME".into());
    let counters = p.game.card(fungus).counters.iter().find(|(k, _)| *k == time).map(|(_, n)| *n);
    assert_eq!((p.zone(fungus), counters), (Zone::Exile, Some(3)), "{}", p.log());
}

#[test]
fn a_spell_can_be_given_replicate_for_its_own_mana_cost() {
    let mut p = Position::new();
    p.field(ME, &["Djinn Illuminatus", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "2", "you"]);
    p.run(1);
    assert_eq!(p.log().matches("copies Shock").count(), 2, "{}", p.log());
    assert_eq!(p.life(YOU) + p.life(ME), 40 - 6, "{}", p.log());
}

#[test]
fn a_spell_can_be_given_casualty() {
    let mut p = Position::new();
    let token = p.field(ME, &["Silverquill, the Disputant", "Mountain", "Goblin Token"])[2];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "yes", "you", "Goblin Token"]);
    p.run(1);
    assert!(p.zone(token) != Zone::Battlefield, "{}", p.log());
    assert_eq!(p.log().matches("copies Shock").count(), 1, "{}", p.log());
}

#[test]
fn a_copy_of_a_card_with_a_chosen_name_can_be_cast() {
    let mut p = with_lands();
    p.hand(ME, &["The Duke of Midrange"]);
    p.moves(ME, &["cast The Duke of Midrange", "Lightning Bolt", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_copy_of_a_suspended_creature_has_no_haste() {
    let mut p = with_lands();
    p.field(ME, &["Forest", "Island"]);
    let warrior = p.put(ME, Zone::Exile, &["Keldon Halberdier"])[0];
    p.game.card_mut(warrior).counters.push((CounterKind::Named("TIME".into()), 1));
    p.hand(ME, &["Double Major"]);
    p.moves(ME, &["cast Keldon Halberdier", "cast Double Major", "Keldon Halberdier"]);
    p.run(1);
    let both = p.game.battlefield.iter().copied().filter(|id| p.game.name(*id) == "Keldon Halberdier");
    let hasty: Vec<_> = both.map(|id| (id == warrior, p.game.card(id).now.kws.has(Kw::Haste))).collect();
    assert!(hasty.len() == 2 && hasty.iter().all(|(original, haste)| original == haste), "{hasty:?} {}", p.log());
}

#[test]
fn a_copy_of_a_spell_knows_for_which_cost_the_original_was_cast() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp", "Forest", "Island"]);
    let overlord = p.hand(ME, &["Overlord of the Balemurk", "Double Major"])[0];
    let name = "Overlord of the Balemurk";
    p.moves(ME, &["cast Overlord of the Balemurk with Impending", "cast Double Major", name]);
    p.run(1);
    let both: Vec<_> = p.game.battlefield.iter().copied().filter(|id| p.game.name(*id) == name).collect();
    assert!(both.len() == 2 && both.contains(&overlord), "{}", p.log());
    assert!(both.iter().all(|id| !p.game.card(*id).rules.is(CoreType::Creature)), "{}", p.log());
}

#[test]
fn what_a_permanent_lets_you_play_is_told_from_the_rest() {
    let mut p = with_lands();
    p.field(ME, &["Serra Paragon"]);
    let land = p.put(ME, Zone::Graveyard, &["Forest"])[0];
    p.hand(ME, &["Plains"]);
    let abilities = |p: &Position, id| p.game.card(id).rules.triggers.len();
    p.moves(ME, &["play Forest"]);
    p.run(1);
    assert_eq!((p.zone(land), abilities(&p, land)), (Zone::Battlefield, 1), "{}", p.log());

    let mut p = with_lands();
    p.field(ME, &["Serra Paragon"]);
    let ids = [p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0], p.hand(ME, &["Ornithopter"])[0]];
    p.moves(ME, &["cast Grizzly Bears", "cast Ornithopter"]);
    p.run(1);
    assert_eq!(ids.map(|id| (p.zone(id), abilities(&p, id))), [(Zone::Battlefield, 1), (Zone::Battlefield, 0)]);
}

#[test]
fn a_card_that_was_not_cast_for_free_can_be_cast_later() {
    for free in [true, false] {
        let mut p = with_lands();
        p.field(ME, &["Rashmi and Ragavan", "Ornithopter", "Sol Ring", "Forest", "Forest"]);
        let top = p.put(YOU, Zone::Library, &["Grizzly Bears"])[0];
        p.game.player_mut(YOU).library.rotate_right(1);
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", "you", if free { "cast Grizzly Bears" } else { "nothing" }]);
        if !free {
            p.moves(ME, &["main2", "cast Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!((p.zone(top), p.game.card(top).controller), (Zone::Battlefield, ME), "{}", p.log());
    }
}

#[test]
fn a_door_can_be_unlocked_and_locked_again() {
    let mut p = with_lands();
    p.field(ME, &["Marina Vendrell"]);
    let room = p.hand(ME, &["Derelict Attic"])[0];
    let mut face = |door: &str, cast: bool| {
        if cast {
            p.moves(ME, &["cast Derelict Attic"]);
        }
        p.moves(ME, &["use Marina Vendrell", door]);
        p.run(1);
        let left = p.game.player(ME).library.len();
        p.run(1);
        (p.game.card(room).face, left)
    };
    // its first door draws two cards when it is opened, whoever or whatever opens it
    assert_eq!(face("Widow's Walk", true), (Face::Original, 8));
    assert_eq!(face("Derelict Attic", false).0, Face::RightSplit);
    assert_eq!(face("Widow's Walk", false).0, Face::EmptyRoom);
    let before = face("Widow's Walk", false);
    let after = face("Derelict Attic", false);
    assert_eq!((before.0, after.0, before.1 - after.1), (Face::RightSplit, Face::Original, 3));
}

#[test]
fn equipment_can_be_taken_off_as_a_cost() {
    let mut p = with_lands();
    let [bear, hammer] = p.field(ME, &["Grizzly Bears", "Sunforger"])[..] else { panic!() };
    p.game.card_mut(hammer).attached_to = Some(bear);
    p.put(ME, Zone::Library, &["Shock"]);
    // it can be used only once, because it is attached to nothing after that
    p.moves(ME, &["use Sunforger", "Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(hammer).attached_to), (18, None), "{}", p.log());
}

#[test]
fn an_effect_can_say_what_a_card_is_when_it_is_face_down() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.field(ME, &["Island", "Island", "Island"]);
    p.hand(ME, &["Cyber Conversion"]);
    p.moves(ME, &["cast Cyber Conversion", "Craw Wurm"]);
    p.run(1);
    let card = p.game.card(wurm);
    assert!(card.rules.is(CoreType::Artifact) && card.rules.types.has_subtype("Cyberman"), "{}", p.log());
    assert_eq!((card.now.power, card.now.toughness), (2, 2), "{}", p.log());

    let mut p = with_lands();
    p.field(ME, &["Yedora, Grave Gardener"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears", "yes"]);
    p.run(1);
    let card = p.game.card(bear);
    let forest = card.rules.types.has_subtype("Forest") && !card.rules.is(CoreType::Creature);
    assert!(card.zone == Zone::Battlefield && forest && card.rules.activated.len() == 1, "{}", p.log());
    // face up again it is the usual card
    p.hand(ME, &["Boomerang"]);
    p.field(ME, &["Island", "Island"]);
    let name = p.game.name(bear).to_owned();
    p.moves(ME, &["cast Boomerang", &name, "cast Grizzly Bears"]);
    p.run(2);
    assert_eq!((p.zone(bear), p.game.card(bear).now.power), (Zone::Battlefield, 2), "{}", p.log());
    assert!(p.game.card(bear).whole.faces.is_empty());
}

#[test]
fn trample_over_planeswalkers_reaches_the_player() {
    let mut p = with_lands();
    p.field(ME, &["Island"]);
    p.hand(ME, &["Jace Beleren"]);
    p.field(YOU, &["Thrasta, Tempest's Roar"]);
    p.moves(ME, &["cast Jace Beleren", "use Jace Beleren"]);
    p.moves(YOU, &["attack Thrasta, Tempest's Roar at Jace Beleren"]);
    p.run(2);
    assert_eq!((p.board(ME).contains(&"Jace Beleren"), p.life(ME)), (false, 18), "7 for 5\n{}", p.log());
}

#[test]
fn a_permission_can_be_for_one_way_to_cast_a_card() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp"]);
    let dog = p.put(ME, Zone::Graveyard, &["Tenacious Underdog"])[0];
    p.moves(ME, &["cast Tenacious Underdog with Blitz"]);
    p.run(1);
    assert_eq!((p.life(ME), p.zone(dog)), (18, Zone::Graveyard), "it was sacrificed at the end\n{}", p.log());

    let mut p = with_lands();
    let culler = p.put(ME, Zone::Graveyard, &["Timeline Culler"])[0];
    p.field(ME, &["Swamp"]);
    p.moves(ME, &["cast Timeline Culler with Warp"]);
    p.run(1);
    assert_eq!((p.life(ME), p.zone(culler)), (18, Zone::Exile), "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened")]
fn it_is_not_for_the_other_ways() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp"]);
    p.put(ME, Zone::Graveyard, &["Tenacious Underdog"]);
    p.moves(ME, &["cast Tenacious Underdog"]);
    p.run(1);
}

#[test]
fn a_spell_can_be_exiled_to_pay() {
    let mut p = with_lands();
    p.field(ME, &["Nivmagus Elemental"]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.moves(ME, &["cast Shock", "you", "use Nivmagus Elemental"]);
    p.run(1);
    assert_eq!((p.zone(shock), p.life(YOU)), (Zone::Exile, 20), "{}", p.log());

    let mut p = with_lands();
    let name = "Dragon's Approach";
    let mut all = p.put(ME, Zone::Graveyard, &[name; 4]);
    all.extend(p.hand(ME, &[name]));
    p.moves(ME, &["cast Dragon's Approach", "yes"]);
    p.run(1);
    assert!(all.iter().all(|id| p.zone(*id) == Zone::Exile) && p.life(YOU) == 17, "{}", p.log());
}

#[test]
fn cards_can_be_exiled_from_hand_instead_of_paying_mana() {
    let mut p = with_lands();
    let [rider, bear, wurm] = p.hand(ME, &["Allosaurus Rider", "Grizzly Bears", "Craw Wurm"])[..] else { panic!() };
    p.moves(ME, &["cast Allosaurus Rider with AltCost"]);
    p.run(1);
    assert_eq!([rider, bear, wurm].map(|c| p.zone(c)), [Zone::Battlefield, Zone::Exile, Zone::Exile], "{}", p.log());

    let mut p = with_lands();
    let [cave, shock] = p.hand(ME, &["Cave-In", "Shock"])[..] else { panic!() };
    p.moves(ME, &["cast Cave-In with AltCost"]);
    p.run(1);
    assert_eq!([cave, shock].map(|c| p.zone(c)), [Zone::Graveyard, Zone::Exile], "{}", p.log());

    // this one only in somebody else's turn
    let mut p = with_lands();
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    let [force, major] = p.hand(ME, &["Force of Negation", "Double Major"])[..] else { panic!() };
    p.run(1);
    p.moves(YOU, &["cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Force of Negation with AltCost", "Shock"]);
    p.run(1);
    assert_eq!([force, major].map(|c| p.zone(c)), [Zone::Graveyard, Zone::Exile], "{}", p.log());
    assert_eq!(p.life(ME), 20);
}

#[test]
fn teamwork_taps_creatures_with_enough_power() {
    for (team, life) in [("Grizzly Bears", 18), ("no", 20)] {
        let mut p = with_lands();
        let bear = p.field(ME, &["Grizzly Bears"])[0];
        let wurm = p.field(YOU, &["Craw Wurm"])[0];
        p.hand(ME, &["Repulsor Blast"]);
        let answers: &[&str] = if life == 18 { &["yes", "Craw Wurm", team] } else { &[team, "Craw Wurm"] };
        p.moves(ME, &["cast Repulsor Blast"]);
        p.moves(ME, answers);
        p.run(1);
        assert_eq!((p.life(YOU), p.game.card(bear).tapped), (life, life == 18), "{}", p.log());
        assert_eq!(p.game.card(wurm).damage, 0, "it is over at the end of turn");
        assert!(p.log().contains("deals 5 damage to Craw Wurm"), "{}", p.log());
    }
}

/// Found by comparing what could have been done: only Java knew that these had no targets.
#[test]
fn a_spell_is_only_offered_with_targets_for_all_of_it() {
    let can = |p: &Position, id| {
        let of = |c: &Choice| matches!(c, Choice::Cast(c) | Choice::CastAs(c, _) if *c == id);
        p.game.allowed(ME).iter().any(of)
    };
    for (bears, able) in [(1, false), (2, true)] {
        let mut p = with_lands();
        p.field(YOU, &vec!["Grizzly Bears"; bears]);
        let withdraw = p.hand(ME, &["Withdraw"])[0];
        p.run(0);
        assert_eq!(can(&p, withdraw), able, "it needs another creature for its second part");
    }
    for (others, able) in [(0, false), (1, true)] {
        let mut p = with_lands();
        p.put(YOU, Zone::Graveyard, &vec!["Shock"; others]);
        let purge = p.put(ME, Zone::Graveyard, &["Coffin Purge"])[0];
        p.run(0);
        assert_eq!(can(&p, purge), able, "it leaves the graveyard before it has a target");
    }
}

/// Somebody sacrifices what an opponent owns. In that player's graveyard it is theirs again, and they come after: they
/// can't sacrifice it a second time.
#[test]
fn nobody_sacrifices_what_an_earlier_player_sacrificed() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 4]);
    p.field(ME, &["Rankle, Master of Pranks", "Mikaeus, the Unhallowed", "Tergrid, God of Fright"]);
    let mummy = p.field(YOU, &["Disposal Mummy"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Disposal Mummy", "attack Rankle, Master of Pranks"]);
    p.moves(ME, &["Each player sacrifices a creature.", "Disposal Mummy", "yes"]);
    p.run(1);
    let log = p.log();
    assert_eq!(log.matches("sacrifices Disposal Mummy").count(), 1, "{log}");
    assert_eq!(log.matches("sacrifices Grizzly Bears").count(), 1, "{log}");
    // undying returns it to its owner, and Tergrid takes what the opponent sacrificed
    let has = |id| (p.zone(id), p.game.card(id).controller, p.game.card(id).counters(&CounterKind::P1P1));
    assert_eq!(has(mummy), (Zone::Battlefield, YOU, 1), "{log}");
    assert_eq!(has(bear), (Zone::Battlefield, ME, 0), "{log}");
}

/// Everybody has chosen before anything is sacrificed, and then all of it goes at once: each Blood Artist sees the other
/// one die, whoever comes first. In Java the first one is gone by the time the second one dies.
#[test]
fn what_each_player_sacrifices_goes_at_the_same_time() {
    let mut p = Position::new();
    p.field(ME, &["Rankle, Master of Pranks", "Blood Artist"]);
    p.field(YOU, &["Blood Artist"]);
    p.moves(
        ME,
        &["attack Rankle, Master of Pranks", "Each player sacrifices a creature.", "Blood Artist", "you", "you"],
    );
    p.moves(YOU, &["me", "me"]);
    p.run(1);
    let log = p.log();
    assert_eq!(log.matches("Blood Artist triggers").count(), 4, "{log}");
    // three from Rankle, two from my Blood Artist, and each player got two life
    assert_eq!((p.life(ME), p.life(YOU)), (20, 17), "{log}");
    assert!(p.game.java_bug.get().is_some_and(|what| what.contains("one player after the other")), "{log}");
}

/// Casts a spell at the other player, and writes down what each "may" question is about.
struct Curious(Rc<RefCell<Vec<[String; 2]>>>);

impl Agent for Curious {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        if matches!(d.question, Question::May(_)) {
            let item = g.asking_item.as_ref().expect("the ability that asks");
            let about = item.subject().map_or("nothing", |id| g.name(id));
            self.0.borrow_mut().push([item.ctx.source.rules.name.clone(), about.to_owned()]);
        }
        let wanted = |c: &Choice| matches!(c, Choice::Cast(_) | Choice::Player(YOU));
        d.choices.iter().position(wanted).map_or_else(|| (0..d.min).collect(), |i| vec![i])
    }
}

/// While somebody is asked whether to use a triggered ability, it is known which one it is and what card it is about, to
/// be shown.
#[test]
fn an_optional_trigger_is_known_while_it_is_asked_about() {
    let mut p = Position::new();
    p.field(ME, &["Tergrid, God of Fright", "Swamp", "Swamp"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Diabolic Edict"]);
    let asked = Rc::default();
    let agent = || Box::new(Curious(Rc::clone(&asked))) as Box<dyn Agent>;
    p.game.resume(&mut [agent(), agent()], 1).expect("the turn ends");
    assert_eq!(*asked.borrow(), [["Tergrid, God of Fright", "Grizzly Bears"]], "{}", p.log());
    assert_eq!(p.game.card(bear).controller, ME, "{}", p.log());
    assert!(p.game.asking_item.is_none());
}
