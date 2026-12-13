//! Triggers that only watch what happens. Each test has an enchantment that gains its controller life.

mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;

const LANDS: &[&str] = &["Forest", "Forest", "Island", "Mountain", "Plains", "Swamp"];

/// `ME` has the watcher, these permanents and these cards in hand, and does this.
fn watched(watcher: &str, field: &[&str], hand: &[&str], moves: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p.field(ME, &[&format!("Watch {watcher}")]);
    p.field(ME, field);
    p.put(ME, Zone::Library, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, hand);
    p.moves(ME, moves);
    p
}

#[track_caller]
fn gains(mut p: Position, life: i32) {
    p.run(1);
    assert_eq!(p.life(ME), 20 + life, "{}", p.log());
}

/// Java: `GameAction.destroy`, where `Causer` is who controls the spell, and nobody for the rules.
#[test]
fn destroyed_by_an_opponent() {
    for (who, life) in [(YOU, 1), (ME, 0)] {
        let mut p = watched("Destroyed", &["Grizzly Bears"], &[], &[]);
        p.hand(who, &["Break It"]);
        p.moves(who, &["cast Break It"]);
        p.run(2);
        assert_eq!(p.life(ME), 20 + life, "{}", p.log());
        assert!(p.log().contains("Grizzly Bears is destroyed"), "{}", p.log());
    }
    // too much damage is nobody's doing
    let mut p = watched("Destroyed", &["Grizzly Bears"], &[], &[]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

/// Java: `MagicStack.resolveStack`.
#[test]
fn an_ability_that_resolved() {
    gains(watched("Resolves", &["Prodigal Sorcerer"], &[], &["use Prodigal Sorcerer", "you"]), 1);
}

/// Java: `CardZoneTable.triggerTokenCreatedOnce`.
#[test]
fn tokens_made_together() {
    gains(watched("Tokens", &[], &["Two Sprouts", "Two Sprouts"], &["cast Two Sprouts", "cast Two Sprouts"]), 2);
    gains(watched("FirstTokens", &[], &["Two Sprouts", "Two Sprouts"], &["cast Two Sprouts", "cast Two Sprouts"]), 1);
}

/// Java: `GameAction.sacrifice`. The amount only counts what matches.
#[test]
fn what_was_sacrificed_together() {
    gains(watched("Sacrifices", &["Grizzly Bears", "Grizzly Bears"], &["Give Up All"], &["cast Give Up All"]), 2);
}

/// Java: `DiscoverEffect`.
#[test]
fn a_discovery() {
    gains(watched("Discoveries", &[], &["Find Three"], &["cast Find Three", "yes", "Grizzly Bears"]), 3);
}

/// Java: `CostCollectEvidence` and `CostForage`.
#[test]
fn evidence_and_forage_as_costs() {
    let finders = [("Evidence", "Clue Finder", 1), ("Forage", "Food Finder", 1), ("Evidence", "Food Finder", 0)];
    for (watcher, finder, life) in finders {
        let mut p = watched(watcher, &[finder], &[], &[&format!("use {finder}")]);
        p.put(ME, Zone::Graveyard, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
        gains(p, life);
    }
}

/// Java: `Player.mill`, once for each card.
#[test]
fn every_card_that_is_milled() {
    let mut p = watched("Mills", &[], &["Mill Three"], &["cast Mill Three"]);
    let top = p.put(ME, Zone::Library, &["Grizzly Bears", "Forest", "Grizzly Bears"]);
    p.game.player_mut(ME).library.rotate_right(top.len());
    gains(p, 2);
}

/// Java: `Card.addCounterInternal` with the keyword of the ability.
#[test]
fn a_creature_that_evolves() {
    let hand = &["Hill Giant"];
    let mut p = watched("Evolution", &["Growing Elf", "Forest", "Mountain"], hand, &["cast Hill Giant"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

/// Java: `CountersPutEffect` for mentor, and `Card.addCounterInternal` for training.
#[test]
fn creatures_that_teach_and_learn() {
    gains(
        watched("Mentors", &["Elf Teacher", "Grizzly Bears"], &[], &["attack Elf Teacher", "attack Grizzly Bears"]),
        1,
    );
    gains(watched("Training", &["Elf Pupil", "Grizzly Bears"], &[], &["attack Elf Pupil", "attack Grizzly Bears"]), 1);
}

/// Java: `ChangeZoneEffect` with `Champion`.
#[test]
fn a_championed_creature() {
    let mut p = watched("Champions", &[], &["Elf Champion"], &["cast Elf Champion", "Growing Elf"]);
    let elf = p.field(ME, &["Growing Elf"])[0];
    p.run(1);
    assert_eq!((p.life(ME), p.zone(elf)), (21, Zone::Exile), "{}", p.log());
    assert!(p.board(ME).contains(&"Elf Champion"));
}

/// Java: `PhaseHandler.declareBlockersTurnBasedAction`, once for all attackers.
#[test]
fn attackers_blocked_together() {
    let mut p =
        watched("Blocks", &["Grizzly Bears", "Hill Giant"], &[], &["attack Grizzly Bears", "attack Hill Giant"]);
    p.field(YOU, &["Prodigal Sorcerer", "Growing Elf"]);
    p.moves(YOU, &["Prodigal Sorcerer blocks Grizzly Bears", "Growing Elf blocks Hill Giant"]);
    gains(p, 1);
}

/// Java: `FightEffect`, once for each fighter and once for both.
#[test]
fn creatures_that_fight() {
    for watcher in ["Fights", "OneFight"] {
        let mut p = watched(watcher, &["Hill Giant"], &["Bear Fight"], &["cast Bear Fight"]);
        p.field(YOU, &["Grizzly Bears"]);
        gains(p, 1);
    }
}

/// Java: `ManifestDreadEffect`.
#[test]
fn manifesting_dread() {
    gains(watched("Dread", &[], &["See Dread"], &["cast See Dread", "0"]), 1);
}

/// Java: `CardDamageTable.triggerPreventDamage`.
#[test]
fn damage_that_is_prevented() {
    let mut p = watched("Prevention", &[], &["Shelter", "Shock"], &["cast Shelter", "main2", "cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

/// Java: the end of `Untap.doUntap`.
#[test]
fn what_untaps_in_the_untap_step() {
    let mut p =
        watched("Untapping", &["Grizzly Bears", "Hill Giant"], &[], &["attack Grizzly Bears", "attack Hill Giant"]);
    p.run(3);
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

/// Java: `Card.switchPhaseState`, `PhasesEffect` and `Untap.doPhasing`.
#[test]
fn what_phases_out() {
    let hand = &["Everyone Out"];
    gains(watched("Phasing", &["Grizzly Bears", "Hill Giant"], hand, &["cast Everyone Out"]), 1);
    // it triggers although it is gone by then
    let mut p = watched("Fights", &["Fading Imp"], &[], &[]);
    p.run(3);
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

/// Java: `SacrificeEffect` with `Echo`.
#[test]
fn an_echo_that_is_paid() {
    let mut p = watched("Fights", &[], &["Costly Friend"], &["cast Costly Friend", "yes"]);
    p.run(3);
    assert_eq!(p.life(ME), 24, "{}", p.log());
}

/// Java: `ChooseCardNameEffect` with `ValidCards$`, where any card in Forge can be meant, and `MakeCardEffect`.
#[test]
fn any_card_that_there_is_can_be_made() {
    let all = ["Grizzly Bears", "Story Dwarf", "Hill Giant", "Ornithopter", "Shock"];
    let cast = |spell: &str, moves: &[&str], seed: i64| {
        let mut p = watched("Fights", &[], &[spell], moves);
        p.game.rng = forge_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.game.library = Some(common::library(&all));
        p.run(1);
        p
    };
    // the only one with that mana value, however often
    for seed in 0..5 {
        let p = cast("Any Creature", &["cast Any Creature"], seed);
        assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    }
    let p = cast("Any Legend", &["cast Any Legend"], 0);
    assert!(p.board(ME).contains(&"Story Dwarf"), "{}", p.log());
}
