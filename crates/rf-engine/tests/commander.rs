//! Commanders, and games with more than two players. What is right is whatever Forge does.

mod common;

use common::{ME, Position, THIRD, YOU, rules};
use rf_engine::Outcome;
use rf_engine::rules::{Kw, Zone};
use rf_engine::state::CardId;

const PLAINS: &[&str] = &["Plains"; 8];

#[test]
fn a_commander_costs_more_each_time() {
    let mut p = Position::new();
    p.field(ME, &PLAINS[..4]);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    assert_eq!(p.life(ME), 40);
    // it costs {W}, then {2}{W}; with 4 lands that is all
    p.moves(ME, &["cast Isamaru, Hound of Konda", "yes", "cast Isamaru, Hound of Konda"]);
    p.moves(YOU, &["main1", "cast Murder", "Isamaru, Hound of Konda"]);
    p.run(1);
    assert_eq!((p.zone(dog), p.game.card(dog).commander_casts), (Zone::Battlefield, 2), "{}", p.log());
    let lands = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Plains");
    assert!(lands.into_iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn a_commander_can_stay_in_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    p.moves(ME, &["cast Isamaru, Hound of Konda", "no"]);
    p.moves(YOU, &["main2", "cast Murder", "Isamaru, Hound of Konda"]);
    p.run(3);
    // nobody asks again
    assert_eq!(p.zone(dog), Zone::Graveyard, "{}", p.log());
}

#[test]
fn damage_by_one_commander_adds_up() {
    let mut p = Position::new();
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    p.game.add_commanders(YOU, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.field(ME, PLAINS);
    p.game.player_mut(YOU).commander_damage.push((dog, 19));
    p.moves(ME, &["cast Isamaru, Hound of Konda", "attack Isamaru, Hound of Konda"]);
    assert_eq!(p.run(3), Outcome::Finished(Some(ME)), "{}", p.log());
    assert_eq!(p.life(YOU), 38);
}

#[test]
fn lieutenants_look_for_your_commander() {
    let mut p = Position::new();
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let angel = p.field(ME, &["Angelic Field Marshal"])[0];
    let size = |p: &Position| (p.game.card(angel).now.power, p.game.has(angel, Kw::Vigilance));
    assert_eq!(size(&p), (3, false));
    p.moves(ME, &["cast Isamaru, Hound of Konda"]);
    p.run(1);
    assert_eq!(size(&p), (5, true), "{}", p.log());
}

#[test]
fn myriad_attacks_everybody_else() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    p.field(ME, &["Blade of Selves", "Craw Wurm"]);
    p.moves(ME, &["use Blade of Selves", "Craw Wurm", "attack Craw Wurm", "yes"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(THIRD)), (14, 14), "{}", p.log());
    // the copy is gone after combat
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Craw Wurm").count(), 1, "{}", p.log());
}

#[test]
fn a_goaded_creature_attacks_somebody_else() {
    let mut p = Position::with_players(3);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Island", "Island", "Island"]);
    p.hand(ME, &["Psychic Impetus"]);
    p.moves(ME, &["cast Psychic Impetus", "Grizzly Bears"]);
    p.run(2);
    assert_eq!((p.life(ME), p.life(THIRD)), (20, 16), "{}", p.log());
    assert!(p.game.card(bear).tapped);
}

#[test]
fn what_a_player_owns_leaves_with_them() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Island", "Island", "Island", "Island"]);
    let angel = p.field(THIRD, &["Serra Angel"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.game.card(angel).controller, ME, "{}", p.log());
    p.game.player_mut(THIRD).life = 0;
    p.run(1);
    assert_eq!(p.zone(angel), Zone::Nowhere, "{}", p.log());
    assert!(!p.game.player(ME).lost && !p.game.player(YOU).lost);
}

#[test]
fn what_others_own_comes_back_when_a_player_leaves() {
    let mut p = Position::with_players(3);
    p.field(THIRD, &["Island", "Island", "Island", "Island"]);
    p.field(THIRD, &["Plains", "Plains", "Plains"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(THIRD, &["Control Magic", "Banisher Priest"]);
    p.moves(THIRD, &["cast Control Magic", "Craw Wurm", "cast Banisher Priest", "Grizzly Bears"]);
    p.run(3);
    assert_eq!((p.game.card(wurm).controller, p.zone(bear)), (THIRD, Zone::Exile), "{}", p.log());
    p.game.player_mut(THIRD).life = 0;
    p.run(1);
    assert_eq!((p.game.card(wurm).controller, p.zone(wurm)), (YOU, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.zone(bear), Zone::Battlefield, "{}", p.log());
}

#[test]
fn going_to_the_command_zone_is_not_noticed_by_the_commander() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    p.game.add_commanders(ME, vec![rules("Splinter, the Mentor")]);
    let rat = p.game.player(ME).command[0];
    p.field(YOU, &["Island"; 3]);
    p.hand(YOU, &["Leadership Vacuum"]);
    p.moves(ME, &["cast Splinter, the Mentor"]);
    p.moves(YOU, &["main2", "cast Leadership Vacuum", "me"]);
    p.run(2);
    assert_eq!(p.zone(rat), Zone::Command, "{}", p.log());
    assert_eq!(p.game.player(ME).command[0], rat);
    assert_eq!(p.board(ME), ["Swamp"; 4], "{}", p.log());
}

#[test]
fn radiance_reaches_everything_of_the_same_colour() {
    let mut p = Position::new();
    p.field(ME, PLAINS);
    p.field(ME, &["Serra Angel"]);
    p.field(ME, &["Banisher Priest", "Grizzly Bears"]);
    p.hand(ME, &["Wojek Siren"]);
    let all =
        ["cast Wojek Siren", "Serra Angel", "attack Serra Angel", "attack Banisher Priest", "attack Grizzly Bears"];
    p.moves(ME, &all);
    p.run(1);
    // 5 and 3 and 2
    assert_eq!(p.life(YOU), 10, "{}", p.log());
}

#[test]
fn odric_shares_what_one_of_them_has() {
    let mut p = Position::new();
    p.field(ME, &["Odric, Lunarch Marshal", "Serra Angel"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    // it did not tap to attack
    assert!(!p.game.card(bear).tapped, "{}", p.log());
    assert_eq!(p.life(YOU), 18);
}

#[test]
fn an_attacker_that_is_not_paid_for_can_pay_for_another() {
    let mut p = Position::new();
    p.field(YOU, &["Propaganda"]);
    p.field(ME, &["Plains", "Plains"]);
    let land = p.field(ME, &["Mutavault"])[0];
    p.field(ME, &["Grizzly Bears"]);
    // one Plains makes it a creature; the other one and Mutavault itself pay for the Bears
    p.moves(ME, &["use Mutavault", "attack Mutavault", "attack Grizzly Bears", "yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(p.game.card(land).tapped, "{}", p.log());
}

#[test]
fn a_lone_blocker_stays_if_the_other_was_not_paid_for() {
    let mut p = Position::new();
    p.field(ME, &["Boggart Brute"]);
    p.field(YOU, &["Hipparion", "Grizzly Bears"]);
    p.moves(ME, &["attack Boggart Brute"]);
    p.moves(YOU, &["Hipparion blocks Boggart Brute", "Grizzly Bears blocks Boggart Brute"]);
    p.run(1);
    // nothing pays for Hipparion
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn a_dead_copy_is_copied_as_what_it_was() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Mirage Mirror"]);
    let wurm = p.field(YOU, &["Permeating Mass", "Craw Wurm"])[1];
    p.moves(ME, &["end", "main1", "use Mirage Mirror", "Permeating Mass", "Permeating Mass blocks Craw Wurm"]);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(2);
    assert_eq!(p.board(ME), ["Island"; 2], "{}", p.log());
    assert_eq!(p.game.name(wurm), "Permeating Mass", "{}", p.log());
}

#[test]
fn a_commander_need_not_go_to_a_hand() {
    for (answer, zone) in [("yes", Zone::Command), ("no", Zone::Hand)] {
        let mut p = Position::new();
        p.field(ME, PLAINS);
        p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
        let dog = p.game.player(ME).command[0];
        p.field(YOU, &["Island"]);
        p.hand(YOU, &["Unsummon"]);
        p.moves(ME, &["cast Isamaru, Hound of Konda", answer]);
        p.moves(YOU, &["main2", "cast Unsummon", "Isamaru, Hound of Konda"]);
        p.run(2);
        assert_eq!(p.zone(dog), zone, "{}", p.log());
    }
}

#[test]
fn a_commander_that_waits_does_nothing() {
    let mut p = Position::new();
    p.game.add_commanders(YOU, vec![rules("Baird, Steward of Argive")]);
    p.field(ME, &["Grizzly Bears"]);
    // nothing has to be paid for attacking
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 38, "{}", p.log());
}

#[test]
fn what_enters_is_judged_by_what_it_will_be() {
    let mut p = Position::new();
    p.field(YOU, &["Kismet"]);
    p.field(ME, &["Island"; 7]);
    p.hand(ME, &["Thassa, God of the Sea", "Coral Merfolk"]);
    p.moves(ME, &["cast Thassa, God of the Sea", "cast Coral Merfolk"]);
    p.run(1);
    let tapped = |name| p.game.battlefield.iter().any(|id| p.game.name(*id) == name && p.game.card(*id).tapped);
    // one is no creature as long as there is little devotion
    assert_eq!((tapped("Thassa, God of the Sea"), tapped("Coral Merfolk")), (false, true), "{}", p.log());
}

#[test]
fn what_dies_is_judged_by_what_it_is_there() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Profane Memento"]);
    p.hand(ME, &["Murder"]);
    p.field(YOU, &["Island"]);
    let land = p.field(YOU, &["Mutavault"])[0];
    p.moves(YOU, &["main1", "use Mutavault"]);
    p.moves(ME, &["cast Murder", "Mutavault"]);
    p.run(2);
    assert_eq!(p.zone(land), Zone::Graveyard, "{}", p.log());
    // it was a creature, but no creature card
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn a_creature_given_up_for_a_trigger_is_remembered() {
    let mut p = Position::new();
    p.field(ME, &["Industrial Advancement", "Grizzly Bears"]);
    let wurm = p.game.player(ME).library.len();
    p.put(ME, Zone::Library, &["Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_left(wurm);
    p.moves(ME, &["attack Grizzly Bears", "yes", "Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
}

#[test]
fn a_ninja_commander_comes_out_of_the_command_zone() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let yuriko = p.put(ME, Zone::Command, &["Yuriko, the Tiger's Shadow"])[0];
    p.game.make_commander(yuriko);
    p.moves(ME, &["attack Grizzly Bears", "use Yuriko, the Tiger's Shadow"]);
    p.run(1);
    assert_eq!((p.zone(yuriko), p.zone(bears)), (Zone::Battlefield, Zone::Hand), "{}", p.log());
    // she attacked in its place, and that is no casting, which would make her cost more
    assert!(p.log().contains("Yuriko, the Tiger's Shadow deals 1 damage"), "{}", p.log());
}

#[test]
fn a_commander_can_be_cast_converted() {
    let mut p = Position::new();
    p.field(ME, &PLAINS[..6]);
    p.game.add_commanders(ME, vec![rules("Ratchet, Field Medic")]);
    let ratchet = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    // it costs {1}{W}, then {2} more, which is what six lands pay for
    let cast = "cast Ratchet, Field Medic with MTMtE";
    p.moves(ME, &[cast, "yes", cast]);
    p.moves(YOU, &["main1", "cast Murder", "Ratchet, Rescue Racer"]);
    p.run(1);
    assert_eq!((p.zone(ratchet), p.game.card(ratchet).commander_casts), (Zone::Battlefield, 2), "{}", p.log());
    assert_eq!(p.game.name(ratchet), "Ratchet, Rescue Racer");
    let lands = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Plains");
    assert!(lands.into_iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn a_ninja_attacks_already_when_it_is_noticed() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island"]);
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["A-Thousand-Faced Shadow"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Craw Wurm", "use A-Thousand-Faced Shadow", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Craw Wurm").count(), 2, "{}", p.log());
}

#[test]
fn what_a_loser_had_exiled_comes_back_at_once() {
    let mut p = Position::with_players(3);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Plains", "Plains", "Plains"]);
    p.hand(YOU, &["Banisher Priest"]);
    p.moves(YOU, &["cast Banisher Priest", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    p.game.monarch = Some(YOU);
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    assert!(p.game.player(YOU).lost, "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    // even before there is another monarch
    let log = p.log();
    let (back, monarch) = (log.find("Grizzly Bears enters the battlefield"), log.find("becomes the monarch"));
    assert!(back.is_some() && back < monarch, "{log}");
}

/// I cast a spell that has everybody vote, with Grudge Keeper watching.
fn council(mine: &[&str], yours: &[&str], thirds: &[&str]) -> Position {
    let mut p = Position::with_players(3);
    p.field(ME, &["Island", "Swamp", "Swamp", "Swamp", "Swamp", "Grudge Keeper"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Illusion of Choice", "Bite of the Black Rose"]);
    p.moves(ME, mine);
    p.moves(YOU, yours);
    p.moves(THIRD, thirds);
    p.run(1);
    p
}

#[test]
fn who_votes_for_something_else_is_noticed() {
    let p = council(&["cast Bite of the Black Rose", "Sickness"], &["Psychosis"], &["Sickness"]);
    assert_eq!((p.life(ME), p.life(YOU), p.life(THIRD)), (20, 18, 20), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn one_player_can_vote_for_everybody() {
    let votes = ["cast Illusion of Choice", "cast Bite of the Black Rose", "Sickness", "Psychosis", "Sickness"];
    let p = council(&votes, &[], &[]);
    assert_eq!((p.life(ME), p.life(YOU), p.life(THIRD)), (20, 18, 20), "{}", p.log());
}

#[test]
fn a_curse_pays_whoever_attacks_the_cursed() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Mountain"]);
    p.hand(ME, &["Curse of Opulence"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Curse of Opulence", "third"]);
    p.moves(YOU, &["attack Craw Wurm at third"]);
    p.run(2);
    let gold = |who| p.board(who).iter().filter(|n| **n == "Gold Token").count();
    assert_eq!((gold(ME), gold(YOU), gold(THIRD)), (1, 1, 0), "{}", p.log());
}

#[test]
fn the_attacker_can_choose_the_blocks() {
    let mut p = Position::new();
    p.field(ME, &["Craw Wurm", "Hill Giant", "Invasion Plans"]);
    p.field(YOU, &["Grizzly Bears"]);
    // it has to block, and I say which of them
    p.moves(ME, &["attack Craw Wurm", "attack Hill Giant", "Grizzly Bears blocks Hill Giant"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

/// Java: `PhaseHandler.declareBlockersFor` asks the controller of the one who declares, and `InputBlock.onOk` tells
/// the same one what is wrong.
#[test]
fn who_declares_for_another_is_told_what_is_not_allowed() {
    let mut p = Position::new();
    p.field(ME, &["Taunting Elf", "Craw Wurm", "Invasion Plans"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.told = Some(Default::default());
    p.moves(ME, &["attack Taunting Elf", "attack Craw Wurm"]);
    p.moves(ME, &["Grizzly Bears blocks Craw Wurm", "Grizzly Bears blocks Taunting Elf"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    let why = "Grizzly Bears has to block Taunting Elf".to_owned();
    assert_eq!(*p.told.iter().next().unwrap().borrow(), [(ME, why)]);
}

#[test]
fn a_trigger_knows_the_defending_player() {
    let mut p = Position::new();
    p.field(ME, &["Electryte", "Craw Wurm"]);
    let blocker = p.field(YOU, &["Hill Giant"])[0];
    p.moves(ME, &["attack Electryte", "attack Craw Wurm"]);
    p.moves(YOU, &["Hill Giant blocks Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(blocker)), (17, Zone::Graveyard), "{}", p.log());
    assert!(p.log().contains("Electryte triggers"), "{}", p.log());
}

#[test]
fn another_creature_can_take_command() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.game.make_commander(wurm);
    p.hand(ME, &["You're in Command"]);
    p.moves(ME, &["cast You're in Command", "Grizzly Bears"]);
    p.run(1);
    assert!(p.game.card(bears).commander && !p.game.card(wurm).commander, "{}", p.log());
    assert_eq!(p.game.player(ME).commanders, [bears], "{}", p.log());
}

/// I goad their bears while the third player asks for mana to be attacked, or not.
fn goaded(thirds: &[&str]) -> Position {
    let mut p = Position::with_players(3);
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Disrupt Decorum"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.field(THIRD, thirds);
    p.moves(ME, &["cast Disrupt Decorum"]);
    p.run(2);
    p
}

#[test]
fn the_goaded_attack_whoever_goaded_them_if_the_others_cost_mana() {
    let p = goaded(&[]);
    assert_eq!((p.life(ME), p.life(THIRD)), (20, 18), "{}", p.log());
    let p = goaded(&["Propaganda"]);
    assert_eq!((p.life(ME), p.life(THIRD)), (18, 20), "{}", p.log());
}

#[test]
fn an_effect_goes_on_after_its_owner_but_only_once() {
    let mut p = Position::with_players(4);
    p.field(ME, &["Plains", "Plains", "Plains", "Plains", "Plains", "Grizzly Bears"]);
    p.hand(ME, &["Promise of Loyalty"]);
    p.moves(ME, &["cast Promise of Loyalty"]);
    p.run(1);
    let effects = |p: &Position, who| p.game.player(who).command.len();
    assert_eq!(effects(&p, ME), 1, "{}", p.log());
    // it remembers nothing any more, and stays
    p.game.player_mut(ME).life = 0;
    p.run(1);
    assert_eq!((effects(&p, ME), effects(&p, YOU)), (0, 1), "{}", p.log());
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    assert_eq!((effects(&p, YOU), effects(&p, THIRD)), (0, 0), "{}", p.log());
}

#[test]
fn attacks_trigger_in_the_order_of_the_players() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Ellie, Brick Master", "Craw Wurm", "Hill Giant"]);
    // declared the other way round
    p.moves(ME, &["attack Craw Wurm at third", "attack Hill Giant"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(THIRD)), (16, 13), "{}", p.log());
    // what triggered last is first on the stack, and makes the first token
    let log = p.log();
    let hit = |who: &str| log.find(&format!("Cordyceps Infected deals 1 damage to {who}"));
    assert!(hit("third").is_some() && hit("third") < hit("you"), "{log}");
}

#[test]
fn a_planeswalker_that_is_a_creature_there_can_be_a_ninja() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp", "Swamp", "Grizzly Bears"]);
    let kaito = p.hand(ME, &["Kaito, Bane of Nightmares"])[0];
    p.moves(ME, &["attack Grizzly Bears", "use Kaito, Bane of Nightmares"]);
    p.run(1);
    assert_eq!(p.zone(kaito), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

/// Ilharg brings a god along, and only with enough devotion it is a creature.
fn raze_boar(others: &[&str], moves: &[&str]) -> Position {
    let mut p = Position::with_players(3);
    p.field(ME, &["Ilharg, the Raze-Boar"]);
    p.field(ME, others);
    p.hand(ME, &["Purphoros, God of the Forge"]);
    p.moves(ME, &["attack Ilharg, the Raze-Boar", "yes", "Purphoros, God of the Forge"]);
    p.moves(ME, moves);
    p.run(1);
    p
}

#[test]
fn a_god_that_is_a_creature_chooses_whom_it_attacks() {
    let devoted = ["Raging Goblin", "Raging Goblin"];
    let p = raze_boar(&devoted, &["then third"]);
    assert_eq!((p.life(YOU), p.life(THIRD)), (14, 14), "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"then third\"]")]
fn nobody_is_asked_whom_a_god_attacks_that_is_no_creature() {
    raze_boar(&[], &["then third"]);
}

#[test]
fn an_attacker_that_phases_out_stops_attacking() {
    let mut p = Position::new();
    p.field(ME, &["Craw Wurm", "Hill Giant"]);
    p.field(YOU, &["Island"]);
    p.hand(YOU, &["Slip Out the Back"]);
    p.moves(ME, &["attack Craw Wurm", "attack Hill Giant"]);
    p.moves(YOU, &["declareattackers", "cast Slip Out the Back", "Craw Wurm"]);
    p.run(1);
    let fights = p.fights.borrow();
    assert_eq!(fights[0], "DeclareAttackers: Craw Wurm []; Hill Giant []", "{fights:?}");
    assert_eq!(fights[1], "DeclareAttackers: Hill Giant []", "{fights:?}");
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn what_a_creature_blocked_that_phases_out_stays_blocked() {
    let mut p = Position::new();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.field(YOU, &["Island", "Hill Giant"]);
    p.hand(YOU, &["Slip Out the Back"]);
    p.moves(ME, &["attack Craw Wurm"]);
    p.moves(YOU, &["Hill Giant blocks Craw Wurm", "declareblockers", "cast Slip Out the Back", "Hill Giant"]);
    p.run(1);
    let fights = p.fights.borrow();
    assert!(fights.iter().any(|f| f == "DeclareBlockers: Craw Wurm blocked []"), "{fights:?}");
    assert_eq!((p.life(YOU), p.game.card(wurm).damage), (20, 0), "{}", p.log());
}

/// Skullbriar hits twice and gets two counters. Then something is cast on it.
fn skullbriar(spells: &[&str], moves: &[&str]) -> (Position, CardId) {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Island"]);
    let card = p.field(ME, &["Skullbriar, the Walking Grave"])[0];
    for _ in 0..2 {
        p.moves(ME, &["attack Skullbriar, the Walking Grave"]);
        p.run(2);
    }
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    p.hand(ME, spells);
    p.moves(ME, moves);
    p.run(1);
    (p, card)
}

fn counters(p: &Position, id: CardId) -> i32 {
    p.game.card(id).counters.iter().map(|(_, n)| n).sum()
}

#[test]
fn counters_remain_on_skullbriar_as_it_dies_and_comes_back() {
    let murder = ["cast Murder", "Skullbriar, the Walking Grave"];
    let (p, card) = skullbriar(&["Murder"], &murder);
    assert_eq!((p.zone(card), counters(&p, card)), (Zone::Graveyard, 2), "{}", p.log());
    assert_eq!(p.game.card(card).now.power, 3, "they count there as well");
    let back = [&murder[..], &["cast Zombify", "Skullbriar, the Walking Grave"]].concat();
    let (p, card) = skullbriar(&["Murder", "Zombify"], &back);
    assert_eq!((p.zone(card), counters(&p, card)), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn skullbriar_loses_its_counters_in_a_hand() {
    let (p, card) = skullbriar(&["Unsummon"], &["cast Unsummon", "Skullbriar, the Walking Grave"]);
    assert_eq!((p.zone(card), counters(&p, card)), (Zone::Hand, 0), "{}", p.log());
    assert_eq!(p.game.card(card).now.power, 1);
}

/// Everything returns to its owner's hand, with a Background that gives my commander an ability.
fn upheaval(to_command: bool) -> Position {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Island", "Island", "Candlekeep Sage"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.game.make_commander(wurm);
    p.hand(ME, &["Upheaval"]);
    p.moves(ME, &["cast Upheaval", if to_command { "yes" } else { "no" }]);
    p.run(1);
    assert_eq!(p.zone(wurm), if to_command { Zone::Command } else { Zone::Hand }, "{}", p.log());
    p
}

#[test]
fn a_commander_still_has_what_leaves_together_with_it() {
    for to_command in [false, true] {
        let p = upheaval(to_command);
        assert!(p.log().contains("Craw Wurm triggers"), "to the command zone {to_command}: {}", p.log());
    }
}

#[test]
fn what_would_happen_to_a_creature_happens_to_the_back_of_a_saga() {
    let mut p = Position::new();
    let saga = p.field(ME, &["The Dragon-Kami Reborn"])[0];
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.field(YOU, &["The Darkness Crystal", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    // its third chapter turns it into an Egg
    p.run(5);
    assert!(p.board(ME).contains(&"Dragon-Kami's Egg"), "{}", p.log());
    p.hand(YOU, &["Murder", "Murder"]);
    p.moves(YOU, &["cast Murder", "Dragon-Kami's Egg", "cast Murder", "Craw Wurm"]);
    p.run(1);
    // the Egg is a creature when the Crystal looks at it (Java turns it to its front first, which is no creature)
    assert_eq!((p.zone(saga), p.zone(wurm)), (Zone::Exile, Zone::Exile), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("turned to its front")), "{}", p.log());
}

#[test]
fn what_is_discovered_and_must_not_be_cast_is_offered_anyway_and_goes_into_the_hand() {
    // Java asks whether to cast it, and then cannot; here that is asking which way to cast it, and picking one. What was
    // not cast goes into the hand
    for answer in ["then cast Grizzly Bears", "nothing"] {
        let mut p = Position::new();
        p.field(ME, &["Forest", "Forest", "Forest", "Forest", "Forest"]);
        // I can only cast spells from my hand
        p.field(YOU, &["Drannith Magistrate"]);
        let found = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
        p.hand(ME, &["Walk with the Ancestors"]);
        p.moves(ME, &["cast Walk with the Ancestors", answer]);
        p.run(1);
        assert_eq!(p.zone(found), Zone::Hand, "{answer}: {}", p.log());
        assert!(p.game.java_bug.get().is_none(), "{answer}: {}", p.log());
    }
}

/// Java: `PlayEffect` turns a face-down card up to look at what can be cast, and turns it down again if it is
/// declined. If it is wanted but then not cast, nothing turns it down.
fn hatching(answers: &[&str]) -> (Position, CardId, CardId) {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp"]);
    let keeper = p.field(ME, &["Hatchery Keeper"])[0];
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.hand(ME, &["Hatching Spell", "Murder"]);
    let moves = ["cast Murder", "Hatchery Keeper", "respond", "cast Hatching Spell"];
    p.moves(ME, &[&moves[..], answers].concat());
    p.run(1);
    (p, keeper, bears)
}

#[test]
fn a_face_down_card_stays_down_if_nobody_wants_to_cast_it() {
    let (p, keeper, bears) = hatching(&["no"]);
    assert_eq!((p.zone(keeper), p.game.card(bears).face.is_down()), (Zone::Graveyard, true), "{}", p.log());
}

// --- the games with commanders other than Commander. Java: `RegisteredPlayer.forVariants` and the rest ---

use rf_engine::commander::Variant;

#[test]
fn each_variant_starts_with_its_own_life() {
    for (variant, players, life) in [
        (Variant::Commander, 2, 40),
        (Variant::TinyLeaders, 2, 25),
        (Variant::DuelCommander, 2, 20),
        (Variant::Oathbreaker, 2, 20),
        (Variant::Brawl, 2, 25),
        (Variant::Brawl, 4, 30),
    ] {
        let mut p = Position::with_players(players);
        p.game.variant = variant;
        p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
        assert_eq!((p.life(ME), p.game.player(ME).starting_life), (life, life), "{variant:?} with {players}");
    }
}

#[test]
fn only_commander_has_commander_damage() {
    for (variant, lost) in [(Variant::Commander, true), (Variant::Brawl, false), (Variant::TinyLeaders, false)] {
        let mut p = Position::new();
        p.game.variant = variant;
        p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
        p.game.add_commanders(YOU, vec![rules("Isamaru, Hound of Konda")]);
        let dog = p.game.player(ME).command[0];
        p.field(ME, PLAINS);
        p.game.player_mut(YOU).commander_damage.push((dog, 19));
        p.moves(ME, &["cast Isamaru, Hound of Konda", "attack Isamaru, Hound of Konda"]);
        let outcome = p.run(3);
        assert_eq!(outcome == Outcome::Finished(Some(ME)), lost, "{variant:?}\n{}", p.log());
        // the damage is not even counted
        if !lost {
            assert_eq!(p.game.player(YOU).commander_damage, vec![(dog, 19)], "{variant:?}");
        }
    }
}

#[test]
fn in_tiny_leaders_the_graveyard_is_replaced() {
    let mut p = Position::new();
    p.game.variant = Variant::TinyLeaders;
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    // the replacement asks, and nothing asks about a state-based action afterwards
    p.moves(ME, &["cast Isamaru, Hound of Konda"]);
    p.moves(YOU, &["main2", "cast Murder", "Isamaru, Hound of Konda"]);
    p.moves(ME, &["yes"]);
    p.run(3);
    assert_eq!(p.zone(dog), Zone::Command, "{}", p.log());
    assert!(p.game.player(ME).graveyard.is_empty());
}

#[test]
fn in_tiny_leaders_it_can_stay_where_it_went() {
    let mut p = Position::new();
    p.game.variant = Variant::TinyLeaders;
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda")]);
    let dog = p.game.player(ME).command[0];
    p.hand(YOU, &["Murder"]);
    p.field(YOU, &["Swamp"; 3]);
    p.moves(ME, &["cast Isamaru, Hound of Konda"]);
    p.moves(YOU, &["main2", "cast Murder", "Isamaru, Hound of Konda"]);
    p.moves(ME, &["no"]);
    p.run(3);
    assert_eq!(p.zone(dog), Zone::Graveyard, "{}", p.log());
}

#[test]
fn in_duel_commander_one_cast_locks_the_others() {
    let mut p = Position::new();
    p.game.variant = Variant::DuelCommander;
    p.field(ME, PLAINS);
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda"), rules("Serra Angel")]);
    let (a, b) = (p.game.player(ME).command[0], p.game.player(ME).command[1]);
    assert!(!p.game.locked_in_command_zone(a) && !p.game.locked_in_command_zone(b));
    p.game.card_mut(a).commander_casts += 1;
    assert!(!p.game.locked_in_command_zone(a) && p.game.locked_in_command_zone(b));
    // in Commander nothing is locked
    let mut p = Position::new();
    p.game.add_commanders(ME, vec![rules("Isamaru, Hound of Konda"), rules("Serra Angel")]);
    let (a, b) = (p.game.player(ME).command[0], p.game.player(ME).command[1]);
    p.game.card_mut(a).commander_casts += 1;
    assert!(!p.game.locked_in_command_zone(b));
}

#[test]
fn a_signature_spell_needs_its_oathbreaker_and_comes_back() {
    let mut p = Position::new();
    p.game.variant = Variant::Oathbreaker;
    p.field(ME, &["Island", "Island", "Island", "Swamp", "Swamp", "Swamp"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.game.add_commanders(ME, vec![rules("Jace Beleren"), rules("Murder")]);
    let (jace, murder) = (p.game.player(ME).command[0], p.game.player(ME).command[1]);
    assert_eq!((p.game.name(jace), p.game.name(murder)), ("Jace Beleren", "Murder"));
    assert_eq!(p.life(ME), 20);
    // without the oathbreaker out it can't be cast
    assert!(p.game.barred_from_casting(ME, murder));
    p.moves(ME, &["cast Jace Beleren", "main2", "cast Murder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(jace), Zone::Battlefield, "{}", p.log());
    assert_eq!((p.zone(bears), p.zone(murder)), (Zone::Graveyard, Zone::Command), "{}", p.log());
    assert_eq!(p.game.card(murder).commander_casts, 1);
}

#[test]
fn the_first_mulligan_is_free_with_three_players_and_in_brawl() {
    for (players, variant, free) in
        [(2, Variant::Commander, false), (3, Variant::Commander, true), (2, Variant::Brawl, true)]
    {
        let mut p = Position::with_players(players);
        p.game.variant = variant;
        p.moves(ME, &["yes", "no"]);
        p.from_start = true;
        p.run(1);
        // only the first turn was played, and it was not mine
        let hand = p.game.player(ME).hand.len();
        assert_eq!(hand, if free { 7 } else { 6 }, "{variant:?} with {players}\n{}", p.log());
    }
}
