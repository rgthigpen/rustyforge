//! Triggers that only watch what happens. Each test has an enchantment that gains its controller life.

mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::Zone;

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

/// A discovered card that is not cast goes to the hand, even if the player wanted to cast it. Java: `DiscoverEffect`.
#[test]
fn a_discovery_that_cannot_be_cast() {
    let mut p = watched("Discoveries", &[], &["Find Three"], &["cast Find Three", "yes"]);
    p.field(YOU, &["Drannith Magistrate"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
    let hand: Vec<_> = p.game.player(ME).hand.iter().map(|id| p.game.name(*id)).collect();
    assert_eq!(hand, ["Grizzly Bears"], "{}", p.log());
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
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.game.library = common::library(&all);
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

/// Java: `CardDb.streamAllFaces` and `CardUtil.turnToRightFace`. Only the battlefield keeps the other face.
#[test]
fn a_card_can_be_named_by_its_other_face() {
    let cast = |spell: &str, all: &[&str]| {
        let mut p = watched("Fights", &[], &[spell], &[&format!("cast {spell}")]);
        p.game.library = common::library(all);
        p.run(1);
        p
    };
    let p = cast("Any Legend", &["Two Sided Pup", "Grizzly Bears"]);
    assert!(p.board(ME).contains(&"Two Sided Hound"), "{}", p.log());
    let p = cast("Legend In Hand", &["Two Sided Pup", "Grizzly Bears"]);
    let hand = |p: &Position| p.game.player(ME).hand.iter().map(|id| p.game.name(*id).to_owned()).collect::<Vec<_>>();
    assert!(hand(&p).contains(&"Two Sided Pup".to_owned()), "{}", p.log());
    // without such a card the log says so
    let p = cast("Legend In Hand", &["Grizzly Bears"]);
    assert!(p.log().contains("there is no such card to name"), "{}", p.log());
}

/// Java: `StaticAbilityContinuous` writes the chosen type into the keyword.
#[test]
fn landwalk_of_a_chosen_type() {
    for (land, blocks) in [("Island", false), ("Swamp", true)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        let giant = p.field(YOU, &[land, "Hill Giant"])[1];
        let scout = p.hand(ME, &["Wandering Scout"])[0];
        p.moves(ME, &["cast Wandering Scout", "Island"]);
        p.run(1);
        assert_eq!(p.game.can_block(giant, scout), blocks, "{land}: {}", p.log());
    }
}

/// Java: `PumpEffect` with `DefinedKW$ ChosenType` does so once, as it resolves.
#[test]
fn a_keyword_of_a_chosen_type_stays_as_it_was_given() {
    let mut p = Position::new();
    p.field(ME, &["Type Guide", "Grizzly Bears"]);
    p.field(YOU, &["Island", "Hill Giant"]);
    p.moves(ME, &["use Type Guide", "Grizzly Bears", "Island"]);
    p.moves(ME, &["use Type Guide", "Type Guide", "Swamp"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// Java: `Protection:ChosenType`, for creatures and for the player.
#[test]
fn protection_from_a_chosen_card_type() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.field(YOU, &["Mountain", "Prodigal Sorcerer"]);
    p.hand(ME, &["Type Emissary"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Type Emissary", "Creature"]);
    p.run(1);
    // a creature cannot even target them, an instant can
    let (me, emissary) = (rf_engine::state::Target::Player(ME), p.game.battlefield.len());
    assert!(emissary > 3 && !p.game.player(ME).guards.is_empty());
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    let sorcerer = *p.game.battlefield.iter().find(|id| p.game.name(**id) == "Prodigal Sorcerer").expect("it is there");
    let shock = p.game.player(YOU).graveyard[0];
    assert!(p.game.could_target(YOU, shock, me));
    assert!(p.game.is_guarded_from(p.game.battlefield[3], sorcerer));
}

/// Java: `Protection.getProtectionValid` for `Player.PlayerUID_`.
#[test]
fn protection_from_a_chosen_player() {
    for (who, blocks) in [("you", false), ("me", true)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        let giant = p.field(YOU, &["Hill Giant"])[0];
        let nemesis = p.hand(ME, &["Player Nemesis"])[0];
        p.moves(ME, &["cast Player Nemesis", who]);
        p.run(1);
        assert_eq!(p.game.can_block(giant, nemesis), blocks, "{who}: {}", p.log());
    }
}

/// Java: `PumpEffect` with `DefinedKW$` and players. Damage from what an opponent controls is prevented.
#[test]
fn a_player_with_protection_from_opponents() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Safe From Them"]);
    p.moves(ME, &["cast Safe From Them"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    p.moves(YOU, &["attack Hill Giant"]);
    p.run(2);
    assert_eq!(p.life(ME), 17, "{}", p.log());
}

/// Java: `CostRevealChosen`, once a player was chosen.
#[test]
fn a_secret_is_revealed_to_pay() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Secret Hunter"]);
    p.moves(ME, &["cast Secret Hunter", "use Secret Hunter"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
    // even if the same cost gives up what it was chosen for
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Secret Keeper"]);
    p.moves(ME, &["cast Secret Keeper", "Elf", "use Secret Keeper"]);
    p.run(1);
    assert_eq!((p.life(ME), p.board(ME).contains(&"Secret Keeper")), (23, false), "{}", p.log());
}

/// Java: `ChooseType2$` and `ChosenType2`.
#[test]
fn lands_of_one_chosen_type_become_the_other() {
    let mut p = Position::new();
    let [forest, island] = p.field(ME, &["Forest", "Island"])[..] else { panic!() };
    p.hand(ME, &["Land Changer"]);
    p.moves(ME, &["cast Land Changer", "Island", "Swamp"]);
    p.run(1);
    let types = |id| p.game.card(id).rules.types.subtypes.join(" ");
    assert_eq!((types(forest).as_str(), types(island).as_str()), ("Forest", "Swamp"), "{}", p.log());
}

/// Java: `Note$ True` leaves out what was noted before. With nothing left, nothing is chosen.
#[test]
fn a_type_is_only_noted_once() {
    let mut p = watched("Fights", &["Type Notebook", "Growing Elf"], &[], &[]);
    p.moves(ME, &["use Type Notebook", "Elf", "use Type Notebook"]);
    p.run(1);
    // one for the Elf, and none for the Goblin that is left
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

/// Java: `CreatureInTargetedDeck`, out of all cards that the player owns.
#[test]
fn a_random_type_out_of_a_deck() {
    let mut p = watched("Fights", &[], &["Jaguar Cub"], &["cast Jaguar Cub"]);
    p.field(YOU, &["Grizzly Bears"]);
    gains(p, 1);
}

/// Java: `Trigger.looksBackInTime`.
#[test]
fn some_triggers_see_their_own_source_go() {
    for moves in [&["cast Break It"][..], &["cast Give Up All"]] {
        let spell = moves[0].trim_start_matches("cast ");
        gains(watched("Fights", &["Last Witness"], &[spell], moves), 1);
    }
}

/// Java: `TriggerType.Always` runs with the static abilities, before what waits is counted.
#[test]
fn an_enduring_story_counts_for_what_began_it() {
    for (others, life) in [(&["Ornithopter"][..], 1), (&["Ornithopter", "Ornithopter"][..], 2)] {
        gains(watched("Fights", others, &["Story Doubler"], &["cast Story Doubler"]), life);
    }
}

/// Java: `StaticAbilityCantPutCounter.applyCantPutCounter` for players.
#[test]
fn some_players_get_no_counters() {
    let mut p = watched("Fights", &["Poison Ward"], &["Poison Both"], &["cast Poison Both"]);
    p.run(1);
    let poison = |p: &Position, who| p.game.player(who).counters.iter().map(|(_, n)| *n).sum::<i32>();
    assert_eq!((poison(&p, ME), poison(&p, YOU)), (0, 2), "{}", p.log());
}

/// Java: `ReplaceTokenEffect` with `TokenScript$ Chosen`. Nothing changes if there is nothing to copy.
#[test]
fn tokens_become_copies_of_a_creature() {
    for (others, made) in [(&["Hill Giant"][..], "Hill Giant"), (&[], "Goblin Token")] {
        let mut p = watched("Fights", &["Token Bloom"], &["Two Sprouts"], &["cast Two Sprouts"]);
        p.field(ME, others);
        p.run(1);
        let tokens = p.game.battlefield.iter().filter(|id| p.game.card(**id).token);
        let names: Vec<_> = tokens.map(|id| p.game.name(*id)).collect();
        assert_eq!(names, [made, made], "{}", p.log());
    }
}

/// Java: `ChooseNumberEffect` with `MatchedAbility$` and `UnmatchedAbility$`.
#[test]
fn players_choose_the_same_number_or_not() {
    for (mine, yours, life) in [("2", "2", 1), ("2", "3", 5)] {
        let mut p = watched("Fights", &[], &["Same Number"], &["cast Same Number", mine]);
        p.moves(YOU, &[yours]);
        gains(p, life);
    }
}

/// Java: `Highest$` for each of them, and then `RememberHighest$`.
#[test]
fn the_highest_number_is_remembered() {
    for (mine, yours, lives) in [("3", "1", (24, 20)), ("1", "2", (20, 18)), ("2", "2", (25, 18))] {
        let mut p = watched("Fights", &[], &["Highest Number"], &["cast Highest Number", mine]);
        p.moves(YOU, &[yours]);
        p.run(1);
        assert_eq!((p.life(ME), p.life(YOU)), lives, "{}", p.log());
    }
}

/// Java: `Guesser$`, `GuessWrong$` with the number that was guessed, and `RemoveChoices$`.
#[test]
fn an_opponent_guesses_a_number() {
    let mut p = watched("Fights", &["Guessing Trap"], &[], &["use Guessing Trap", "2"]);
    // what was chosen before cannot be chosen again, so only one and three are left
    p.moves(ME, &["use Guessing Trap", "1"]);
    p.moves(YOU, &["3", "1"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    assert!(!p.board(ME).contains(&"Guessing Trap"), "{}", p.log());
}

/// Java: `NumRandomChoices$`, which takes some away at random before anybody chooses.
#[test]
fn only_some_choices_are_offered() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..24 {
        // the second of the two that are left
        let mut p = watched("Fights", &[], &["Two Of Three"], &["cast Two Of Three"]);
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.run(1);
        seen.insert(p.life(ME) - 20);
    }
    // it takes the first one, which is never the last of all three
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1, 2]);
}

/// Java: `ColorsFrom$` and `ExcludeColorsFrom$` of `ChooseColorEffect`.
#[test]
fn colors_of_certain_cards_only() {
    let mut p = watched("Fights", &["Missing Color"], &["Shock"], &["use Missing Color"]);
    let id = *p.game.battlefield.last().expect("it is there");
    p.run(1);
    let red = rf_cards::mana::Colors::from_name("red").expect("a color");
    assert_eq!(p.game.card(id).rules.colors, red, "{}", p.log());
}

/// Java: `Card.isTokenCard`, which counts as a token and stays where a token would not.
#[test]
fn a_card_can_count_as_a_token() {
    let mut p = watched("Fights", &[], &["Card Of Tokens"], &["cast Card Of Tokens"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
    assert!(p.game.player(ME).hand.iter().any(|id| p.game.name(*id) == "Grizzly Bears"));
    // it also counts as one that was created
    gains(
        watched("Fights", &[], &["Card Of Tokens", "Counted Tokens"], &["cast Card Of Tokens", "cast Counted Tokens"]),
        2,
    );
}

/// Java: `Condition$ Kicked` of a delayed trigger, and `ClearTriggered$`.
#[test]
fn delayed_triggers_with_a_condition_or_taken_back() {
    for (kicks, life) in [("yes", 6), ("no", 1)] {
        gains(watched("Fights", &[], &["Late Regret"], &["cast Late Regret", kicks]), life);
    }
    for (kicks, life) in [("yes", 0), ("no", 5)] {
        gains(watched("Fights", &[], &["Changed Mind"], &["cast Changed Mind", kicks]), life);
    }
}

/// Java: `ReplacementHandler` with `ReplacementResult$ Updated`, and a cost that is asked for on the way in.
#[test]
fn a_land_that_enters_tapped_unless_life_is_paid() {
    for (pays, life, tapped) in [("yes", 18, false), ("no", 20, true)] {
        let mut p = Position::new();
        let land = p.hand(ME, &["Paid Passage"])[0];
        p.moves(ME, &["play Paid Passage", "Island", pays]);
        p.run(1);
        assert_eq!((p.life(ME), p.game.card(land).tapped), (life, tapped), "{}", p.log());
        assert!(p.game.card(land).rules.types.has_subtype("Island"), "{}", p.log());
    }
}

/// Java: `TriggerHandler.runWaitingTrigger` looks at the delayed triggers that there were before the event.
#[test]
fn a_delayed_trigger_is_not_forgotten_by_its_own_event() {
    gains(watched("Fights", &[], &["Last Regret", "Give Up All"], &["cast Last Regret", "cast Give Up All"]), 2);
}

/// Java: `TokenCreateTable` has one row for each player, and one that was replaced altogether comes last.
#[test]
fn replaced_tokens_are_made_last() {
    for (field, first) in [(&["Token Bloom", "Hill Giant"][..], YOU), (&[], ME)] {
        let mut p = watched("Fights", field, &["Sprouts For All"], &["cast Sprouts For All"]);
        p.run(1);
        let tokens = p.game.battlefield.iter().filter(|id| p.game.card(**id).token);
        let owners: Vec<_> = tokens.map(|id| p.game.card(*id).owner).collect();
        assert_eq!((owners.len(), owners[0]), (2, first), "{}", p.log());
    }
}

/// Java: the keywords of a player are on a card that this player controls, and so is who their opponents are.
#[test]
fn protection_from_opponents_is_about_those_of_the_player() {
    let mut p = Position::new();
    p.field(ME, &["Safe Virtue"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

/// Java: `TokenInfo` with `TokenTypes$` and `TokenColors$`.
#[test]
fn a_token_of_the_chosen_color_and_type() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Elf Printer"]);
    p.moves(ME, &["cast Elf Printer", "blue", "Elf", "use Elf Printer"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("there is one");
    let rules = &p.game.card(token).rules;
    let blue = rf_cards::mana::Colors::from_name("blue").expect("a color");
    assert_eq!((rules.name.as_str(), rules.colors), ("Elf", blue), "{}", p.log());
    assert!(rules.types.has_subtype("Elf") && rules.types.has_subtype("Goblin"));
}

/// Java: `TokenEffectBase` with `AddTriggersFrom$` and `TokenRemembered$`.
#[test]
fn a_token_with_the_triggers_of_a_card() {
    let mut p = watched("Fights", &[], &["Noted Bats"], &["cast Noted Bats"]);
    p.put(ME, Zone::Graveyard, &["Last Witness"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("there is one");
    let card = p.game.card(token);
    assert_eq!((card.rules.triggers.len(), card.remembered.len()), (2, 1), "{}", p.log());
}

/// Java: `SpellAbilityEffect.registerDelayedTrigger` with `AtEOTCondition$`.
#[test]
fn a_token_is_only_exiled_on_a_condition() {
    for (field, there) in [(&["Ornithopter"][..], 0), (&[], 1)] {
        let mut p = watched("Fights", field, &["Fleeting Copy"], &["cast Fleeting Copy"]);
        p.run(1);
        let tokens = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
        assert_eq!(tokens, there, "{}", p.log());
    }
}

/// Java: `PlayerControllerHuman.chooseModeForAbility` with `Pawprint$`: no more than five altogether.
#[test]
fn modes_have_to_fit_the_budget() {
    for (modes, life) in [
        (&["One", "One"][..], 2),
        (&["Four", "Nine"], 13),
        (&["Four", "Four", "One"], 9),
        (&["Four", "Four", "Nine"], 8),
    ] {
        let moves: Vec<_> = ["cast Season Of Tests"].iter().chain(modes).copied().collect();
        gains(watched("Fights", &[], &["Season Of Tests"], &moves), life);
    }
}

/// Java: `CharmEffect` with `Chooser$ Opponent`.
#[test]
fn an_opponent_chooses_the_mode() {
    let mut p = watched("Fights", &[], &["Their Choice"], &["cast Their Choice"]);
    p.moves(YOU, &["Four"]);
    gains(p, 4);
}

/// Java: `ChooseCardEffect` with `AllCards$`, wherever they are.
#[test]
fn a_card_is_chosen_among_all_cards() {
    for zone in [Zone::Library, Zone::Hand, Zone::Graveyard] {
        let mut p = watched("Fights", &[], &["Any Creature Of All"], &["cast Any Creature Of All"]);
        p.put(YOU, zone, &["Hill Giant"]);
        p.run(1);
        assert!(p.log().contains("gains"), "{zone:?}: {}", p.log());
    }
}

/// Java: `ChooseCardNameEffect` with `ChooseFromDefinedCards$`.
#[test]
fn a_name_out_of_certain_cards() {
    gains(watched("Fights", &[], &["High Arbiter", "Shock", "Hill Giant"], &["cast High Arbiter", "Shock"]), 1);
}

/// Java: `RollDiceEffect` with `MaxRollsResults$`.
#[test]
fn the_highest_rolls_are_counted() {
    gains(watched("Fights", &[], &["Lucky Dice"], &["cast Lucky Dice"]), 5);
}

/// Java: `TriggerDamageDone` with `TargetToughness`.
#[test]
fn damage_as_much_as_toughness() {
    for (creature, life) in [("Hill Giant", 0), ("Grizzly Bears", 1)] {
        let mut p = watched("Fights", &["Exact Shot"], &["Shock"], &["cast Shock", creature]);
        p.field(YOU, &[creature]);
        gains(p, life);
    }
}

/// Java: `TriggerScry` with `ToBottom$` and `ScryBottom`.
#[test]
fn cards_that_went_to_the_bottom_with_scry() {
    for (moves, life) in [(&["use Deep Anchor", "then Forest", "then Forest"][..], 2), (&["use Deep Anchor"], 0)] {
        gains(watched("Fights", &["Deep Anchor"], &[], moves), life);
    }
}

/// Java: `ImmediateTriggerEffect` makes a trigger with the same parameters, `IsPresent$` as well.
#[test]
fn a_reflexive_trigger_with_a_condition() {
    for (field, life) in [(&["Ornithopter"][..], 4), (&[], 1)] {
        gains(watched("Fights", field, &["Present Case"], &["cast Present Case"]), life);
    }
}

/// Java: `CounterKeywordType` for a keyword that is more than a yes or no, and `withoutDecayed`.
#[test]
fn a_decayed_counter_gives_the_keyword() {
    let mut p =
        watched("Fights", &["Rot Keeper", "Grizzly Bears"], &["Rot Curse"], &["cast Rot Curse", "Grizzly Bears"]);
    p.field(YOU, &["Island"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(3);
    // it can't block, is sacrificed after it has attacked, and did have decayed
    assert!(!p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

/// Java: `NotDefinedParentTarget`.
#[test]
fn another_target_than_the_first_one() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Forest", "Grizzly Bears"])[1];
    let spell = p.hand(ME, &["Other Target"])[0];
    p.moves(ME, &["cast Other Target", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert_eq!(p.game.card(bears).zone, Zone::Battlefield);
    assert_eq!(p.game.card(spell).zone, Zone::Graveyard);
    // it can't be chosen again
    let mut p = Position::new();
    p.field(ME, &["Forest", "Grizzly Bears", "Hill Giant"]);
    p.hand(ME, &["Other Target"]);
    p.moves(ME, &["cast Other Target", "Grizzly Bears", "Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

/// Java: `SpellAbility.isLegalAfterStack`.
#[test]
fn a_target_that_has_to_fit_as_it_is_chosen() {
    let with = |theirs: &[&str], moves: &[&str]| {
        let mut p = watched("Fights", &["Beast Keeper"], &[], moves);
        p.field(YOU, theirs);
        p
    };
    gains(with(&["Hill Giant", "Hill Giant"], &["use Beast Keeper", "you"]), 4);
    // with only as many creatures it cannot be used, which the test position complains about
    let mut p = with(&["Hill Giant"], &["use Beast Keeper", "you"]);
    let unused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.run(1)));
    assert!(unused.is_err() && p.life(ME) == 20, "{}", p.log());
}

/// Java: `AbilityUtils.filterListByType` with `TriggeredCard`.
#[test]
fn a_permanent_that_shares_a_type_is_sacrificed() {
    let mut p =
        watched("Fights", &["Alike In Type", "Grizzly Bears"], &["Break It"], &["cast Break It", "Grizzly Bears"]);
    p.field(YOU, &["Hill Giant", "Ornithopter"]);
    p.run(1);
    let creatures = p.board(YOU).into_iter().filter(|n| ["Hill Giant", "Ornithopter"].contains(n)).count();
    assert_eq!(creatures, 1, "{}", p.log());
}

/// Java: `Card.addFlipResult` and `FlippedTails`.
#[test]
fn coins_are_remembered_for_each_player() {
    for seed in 0..6 {
        let mut p = watched("Fights", &[], &["Tails You Lose"], &["cast Tails You Lose"]);
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.run(1);
        for who in [ME, YOU] {
            assert!([17, 25].contains(&p.life(who)), "{}", p.log());
        }
    }
}

/// Java: `AbilityKey.Defender` of `AttackerBlocked`, and the players among `Defenders`.
#[test]
fn what_was_attacked_is_known() {
    let mut p = Position::new();
    p.field(ME, &["Brute In The Way", "Call The Attacked"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["attack Brute In The Way", "attack Call The Attacked"]);
    p.moves(YOU, &["Hill Giant blocks Brute In The Way"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (21, 18), "{}", p.log());
}

/// Java: `AbilityKey.Cards` of `SeekAll`.
#[test]
fn cards_that_were_sought() {
    let mut p = watched("Fights", &["Seek Twice"], &["Seek One"], &["cast Seek One"]);
    p.put(ME, Zone::Library, &["Ornithopter"]);
    p.run(1);
    let there = p.game.player(ME).graveyard.iter().filter(|id| p.game.name(**id) == "Ornithopter").count();
    assert_eq!(there, 1, "{}", p.log());
}

/// Java: `StaticAbilityPanharmonicon` with `ValidActivator$`.
#[test]
fn only_what_i_cast_triggers_again() {
    let mut p = watched(
        "Fights",
        &["Any Cast", "Cast Again"],
        &["Shock", "Ornithopter"],
        &["cast Shock", "you", "cast Ornithopter"],
    );
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "you"]);
    p.run(2);
    // twice for my instant, and once for what is none and for that of the other player
    assert_eq!(p.life(ME), 24, "{}", p.log());
}

/// Java: `StaticAbilityDisableTriggers` with `ValidTrigger$ Triggered.Ward`.
#[test]
fn ward_can_be_turned_off() {
    for (field, life) in [(&["No Warding"][..], 20), (&[], 11)] {
        let mut p = watched("Fights", field, &["Break It"], &["cast Break It", "Warded Giant"]);
        p.field(YOU, &["Warded Giant"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

/// Java: `CountersPutEffect` with `UpTo$` as it enters.
#[test]
fn it_enters_with_up_to_so_many_counters() {
    for (choice, n) in [("0", 0), ("1", 1), ("2", 2)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        let shoes = p.hand(ME, &["Two Shoes"])[0];
        p.moves(ME, &["cast Two Shoes", choice]);
        p.run(1);
        let have: i32 = p.game.card(shoes).counters.iter().map(|(_, n)| *n).sum();
        assert_eq!(have, n, "{}", p.log());
    }
}

/// Java: `Card.isBoon`.
#[test]
fn boons_are_counted() {
    gains(watched("Fights", &[], &["Small Boon"], &["cast Small Boon"]), 1);
}

/// Java: `Player.discard` with `RememberDiscarded$` of the ability that is paid for.
#[test]
fn what_was_discarded_for_it_is_remembered() {
    let hand = &["Discard Two", "Ornithopter", "Ornithopter"];
    gains(watched("Fights", &[], hand, &["cast Discard Two", "yes"]), 2);
}

/// Java: `sharesNameWith` with something that is defined, asked of a spell.
#[test]
fn spells_with_the_name_of_a_card() {
    for (card, life) in [("Shock", 20), ("Grizzly Bears", 18)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"]);
        p.field(YOU, &["Mountain"]);
        p.hand(ME, &["Same Name Counter"]);
        p.put(ME, Zone::Graveyard, &[card]);
        p.hand(YOU, &["Shock"]);
        p.moves(YOU, &["cast Shock", "me"]);
        p.moves(ME, &["respond", "cast Same Name Counter"]);
        p.run(2);
        assert_eq!(p.life(ME), life, "{card}: {}", p.log());
    }
}

/// Java: `blockingValid`.
#[test]
fn it_is_blocking_something_of_that_kind() {
    for (attacker, dies) in [("Goblin Piker", true), ("Grizzly Bears", false)] {
        let mut p = Position::new();
        p.field(ME, &[attacker]);
        p.field(YOU, &["Goblin Sting"]);
        p.moves(ME, &[&format!("attack {attacker}")]);
        p.moves(YOU, &[&format!("Goblin Sting blocks {attacker}")]);
        p.run(1);
        assert_eq!(!p.board(ME).contains(&attacker), dies, "{}", p.log());
    }
}

/// Java: `Card.changeCardState` without a mode.
#[test]
fn it_is_turned_face_down_by_its_state() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let beast = p.hand(ME, &["Skittish One"])[0];
    p.moves(ME, &["cast Skittish One"]);
    p.run(1);
    assert_eq!(p.game.card(beast).now.power, 2, "{}", p.log());
}

/// Java: `GameEntity.canBeAttached`: a creature can be attached if it has reconfigure.
#[test]
fn an_effect_attaches_a_creature_with_reconfigure() {
    let mut p = Position::new();
    let [_, bears, blade] = p.field(ME, &["Forest", "Grizzly Bears", "Cat Blade"])[..] else { panic!() };
    p.hand(ME, &["Hand It Over"]);
    p.moves(ME, &["cast Hand It Over"]);
    p.run(1);
    assert_eq!(p.game.card(blade).attached_to, Some(bears), "{}", p.log());
    assert!(!p.game.card(blade).rules.is(rf_cards::CoreType::Creature));
}

/// Java: `ControlGainVariantEffect` takes a copy of the players, so `Game.getCardsIn` goes through them as before.
#[test]
fn handing_control_round_leaves_the_order_of_the_players() {
    let mut p = Position::new();
    p.field(YOU, &["Island"]);
    p.hand(YOU, &["Homeward Way"]);
    let first = |p: &Position| p.game.card(p.game.cards_in(Zone::Library)[0]).owner;
    assert_eq!(first(&p), ME);
    p.moves(YOU, &["cast Homeward Way"]);
    p.run(2);
    assert_eq!(first(&p), ME, "{}", p.log());
}

/// A position where the text of these cards can be changed, as their scripts are known.
fn with_texts(field: &[&str], hand: &[&str], moves: &[&str]) -> Position {
    let mut p = watched("Fights", field, hand, moves);
    let names: Vec<_> = field.iter().chain(hand).copied().chain(["Forest", "Island"]).collect();
    p.game.library = common::library(&names);
    p
}

fn find(p: &Position, name: &str) -> rf_engine::state::CardId {
    *p.game.battlefield.iter().find(|id| p.game.name(**id) == name).unwrap_or_else(|| panic!("{}", p.log()))
}

/// Java: `ChangeTextEffect`, which changes types and abilities. A copy has the words that the card came with.
#[test]
fn words_of_a_permanent_change_and_a_copy_has_the_old_ones() {
    let moves = ["cast Other Creatures", "Elf Lord", "then Elf", "then Goblin", "main2", "cast Copy It", "Elf Lord"];
    let mut p = with_texts(&["Elf Lord", "Goblin Piker", "Growing Elf"], &["Other Creatures", "Copy It"], &moves);
    p.run(1);
    let lord = find(&p, "Elf Lord");
    let has = |id, t: &str| p.game.card(id).rules.types.has_subtype(t);
    assert!(has(lord, "Goblin") && !has(lord, "Elf"), "{}", p.log());
    assert_eq!(p.game.card(find(&p, "Goblin Piker")).now.power, 3, "{}", p.log());
    let copy = *p.game.battlefield.iter().find(|id| p.game.card(**id).token).expect("there is one");
    assert!(has(copy, "Elf") && !has(copy, "Goblin"), "{}", p.log());
}

/// Java: `WordChangedType` gives a land another type, and with that another kind of mana. It ends with the turn.
#[test]
fn a_land_becomes_another_one_for_a_turn() {
    let moves = ["cast Other Lands", "Island", "then Island", "then Swamp", "main2", "cast Count Swamps"];
    let mut p = with_texts(&[], &["Other Lands", "Count Swamps"], &moves);
    let island = find(&p, "Island");
    p.run(1);
    // the one that was there and this one
    assert_eq!(p.life(ME), 22, "{}", p.log());
    // only until the end of the turn
    assert!(p.game.card(island).rules.types.has_subtype("Island"));
}

/// Java: `AbilityUtils.applyAbilityTextChangeEffects` asks the host of a spell each time.
#[test]
fn a_spell_that_is_changed_on_the_stack() {
    for (change, dies) in [(true, false), (false, true)] {
        let mut p = with_texts(&[], &["Kill Green"], &["cast Kill Green", "Grizzly Bears"]);
        p.field(YOU, &["Grizzly Bears", "Island"]);
        p.hand(YOU, &["Other Colors"]);
        p.game.library = common::library(&["Kill Green", "Grizzly Bears"]);
        if change {
            p.moves(YOU, &["respond", "cast Other Colors", "Kill Green", "then green", "then red"]);
        }
        p.run(1);
        assert_eq!(!p.board(YOU).contains(&"Grizzly Bears"), dies, "{}", p.log());
    }
}

/// Java: `TokenInfo.protoTypeApplyTextChange`.
#[test]
fn tokens_go_by_the_words_of_what_makes_them() {
    let moves = [
        "cast Other Creatures",
        "Goblin Printer",
        "then Goblin",
        "then Elf",
        "main2",
        "cast Other Colors",
        "Goblin Printer",
        "then red",
        "then blue",
        "main2",
        "use Goblin Printer",
    ];
    let mut p = with_texts(&["Goblin Printer"], &["Other Creatures", "Other Colors"], &moves);
    p.run(1);
    let token = *p.game.battlefield.iter().find(|id| p.game.card(**id).token).expect("there is one");
    let rules = &p.game.card(token).rules;
    let blue = rf_cards::mana::Colors::from_name("blue").expect("a color");
    assert_eq!((rules.name.as_str(), rules.colors), ("Elf Token", blue), "{}", p.log());
    assert!(rules.types.has_subtype("Elf") && !rules.types.has_subtype("Goblin"));
}

/// Java: `GameAction.changeZone` does not move a token that has left the battlefield, so that nothing is forgotten.
#[test]
fn a_token_does_not_come_back_and_is_still_remembered() {
    for (field, name, life) in [(&["Goblin Printer"][..], "Goblin Token", 1), (&["Hill Giant"], "Hill Giant", 0)] {
        // with only one creature there is nothing to choose
        let mut moves = vec!["cast There And Back", "then yes"];
        if life == 1 {
            moves.splice(0..0, ["use Goblin Printer", "main2"]);
        }
        let mut p = watched("Fights", field, &["There And Back"], &moves);
        p.run(1);
        assert_eq!((p.life(ME), p.board(ME).contains(&name)), (20 + life, life == 0), "{}", p.log());
    }
}

/// Java: `SpellAbilityEffect.addUntilCommand` with `UntilTargetedUntaps`.
#[test]
fn a_copy_for_as_long_as_the_target_is_tapped() {
    let mut p = watched("Fights", &["Body Print"], &[], &["use Body Print"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    let copy = find(&p, "Body Print");
    p.run(1);
    assert_eq!((p.game.name(copy), p.game.card(giant).tapped), ("Hill Giant", true), "{}", p.log());
    // it untaps in the next turn
    p.run(1);
    assert_eq!(p.game.name(copy), "Body Print", "{}", p.log());
}

/// Java: `HumanCostDecision.exileFromTopGraveType`: the last ones that fit, without a choice.
#[test]
fn the_top_cards_of_a_graveyard_pay() {
    let mut p = watched("Fights", &[], &["Spinning Dark"], &["cast Spinning Dark with AltCost"]);
    let dark = p.put(ME, Zone::Graveyard, &["Grudge Keeper", "Shock", "Grudge Keeper", "Grudge Keeper"]);
    p.run(1);
    let there: Vec<_> = dark.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert_eq!(there, [Zone::Graveyard, Zone::Graveyard, Zone::Exile, Zone::Exile], "{}", p.log());
}

/// Java: a chapter that is `AB$` with a cost is optional, like other triggers of that kind.
#[test]
fn a_chapter_with_a_cost() {
    for (answer, life) in [("yes", 5), ("no", 0)] {
        gains(
            watched("Fights", &["Ornithopter"], &["Moonlit Saga"], &["cast Moonlit Saga", &format!("then {answer}")]),
            life,
        );
    }
}

/// Java: `TriggerType.Adapt` of `CountersPutEffect`.
#[test]
fn it_triggers_when_it_adapts() {
    let moves = &["use Adapt Watcher", "main2", "use Adapt Watcher"];
    // the second time it already has counters
    gains(watched("Fights", &["Adapt Watcher"], &[], moves), 1);
}

/// Java: `CostPutCounter.getHashForCardList`.
#[test]
fn what_got_counters_as_a_cost_is_known() {
    let mut p = Position::new();
    p.field(ME, &["Blighted Copy", "Hill Giant"]);
    p.moves(ME, &["attack Blighted Copy", "then yes", "then Hill Giant"]);
    p.run(1);
    let token = p.game.battlefield.iter().find(|id| p.game.card(**id).token).map(|id| p.game.name(*id));
    assert_eq!(token, Some("Hill Giant"), "{}", p.log());
}

/// Java: `Card` in the triggering objects is a copy of the card as it was. A card that died face down was only a
/// creature, whatever it is in the graveyard.
#[test]
fn it_shares_a_type_with_what_the_card_was() {
    let mut p = watched("Fights", &["Alike In Type", "Goblin Printer"], &["Break It"], &["cast Break It"]);
    let there = p.field(YOU, &["Two Shoes", "Hill Giant"]);
    let printer = find(&p, "Goblin Printer");
    p.game.show_face(printer, rf_engine::rules::Face::FaceDown);
    p.moves(ME, &["a face-down card"]);
    p.run(1);
    let zones: Vec<_> = there.iter().map(|id| p.zone(*id)).collect();
    // not the other artifact
    assert_eq!(zones, [Zone::Battlefield, Zone::Graveyard], "{}", p.log());
}

/// Java: `ManaEffect` with `Chooser$`, where somebody else gets the mana.
#[test]
fn mana_of_a_color_that_another_player_chooses() {
    let mut p = Position::new();
    p.field(ME, &["Their Lotus"]);
    p.hand(YOU, &["Shock"]);
    // one player chooses the color, and the other one can pay with it
    p.moves(ME, &["use Their Lotus", "you", "then red"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

/// Java: `FlipOntoBattlefieldEffect`. It misses, or destroys one card or two next to each other.
#[test]
fn it_is_thrown_onto_the_battlefield() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let mut p = Position::new();
        p.field(ME, &["Throw It"]);
        p.field(YOU, &["Hill Giant", "Grizzly Bears", "Goblin Piker"]);
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.moves(ME, &["use Throw It", "then Grizzly Bears"]);
        p.run(1);
        seen.insert(3 - p.board(YOU).len());
        assert!(p.board(ME).contains(&"Throw It"));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 1, 2]);
}

/// Java: `CopyPermanentEffect` with `RandomCopied$`.
#[test]
fn a_copy_of_a_random_creature() {
    let mut p = watched("Fights", &["Growth Pool"], &[], &["use Growth Pool", "2"]);
    p.game.library = common::library(&["Grizzly Bears", "Hill Giant", "Shock"]);
    p.run(1);
    let token = p.game.battlefield.iter().find(|id| p.game.card(**id).token).map(|id| p.game.name(*id));
    assert_eq!(token, Some("Grizzly Bears"), "{}", p.log());
}

/// Java: `CostExile` with `withSharedCardType`.
#[test]
fn two_cards_with_a_type_in_common_pay() {
    let mut p = Position::new();
    p.field(ME, &["Pair Of A Kind", "Hill Giant"]);
    let there = p.put(ME, Zone::Graveyard, &["Forest", "Grizzly Bears", "Shock"]);
    p.moves(ME, &["use Pair Of A Kind"]);
    p.run(1);
    let zones: Vec<_> = there.iter().map(|id| p.zone(*id)).collect();
    assert_eq!((p.life(ME), p.board(ME)), (26, vec!["Pair Of A Kind"]), "{}", p.log());
    assert_eq!(zones, [Zone::Graveyard, Zone::Exile, Zone::Graveyard], "{}", p.log());
}

/// Java: `AbilityFactory` takes `Cost$` of a spell, whatever the card says.
#[test]
fn a_spell_costs_what_its_script_says() {
    gains(watched("Fights", &[], &["Odd Price"], &["cast Odd Price"]), 2);
}

/// Java: `checkStaticAbilities` registers what a permanent has got from an event before
/// `collectTriggerForWaiting` looks at that event. `checkStateEffects` holds it back until the dead are gone, and
/// then it is too late.
#[test]
fn it_sees_the_death_that_gives_it_the_ability() {
    // the creature is the seventh card in the graveyard both times
    for (spell, there, life) in [("Break It", 6, 1), ("Shock", 5, 0)] {
        let mut p = watched("Fights", &["Rotting Soil", "Grizzly Bears"], &[spell], &[&format!("cast {spell}")]);
        p.put(ME, Zone::Graveyard, &vec!["Forest"; there]);
        p.moves(ME, &["Grizzly Bears"]);
        gains(p, life);
    }
}

/// Java: `TriggerManaAdded`, which happens at once for mana abilities. A player can count on that mana.
#[test]
fn more_mana_whenever_a_land_makes_some() {
    let mut p = Position::new();
    p.field(ME, &["Grey Sun", "Forest"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

/// Java: `AbilityUtils.xCount` with `AmountManaProduced`, for `TriggerType.AbilityResolves` of `MagicStack.add`.
#[test]
fn as_many_counters_as_mana() {
    let mut p = Position::new();
    p.field(ME, &["Mana Grower"]);
    p.hand(ME, &["Grizzly Bears"]);
    let elf = find(&p, "Mana Grower");
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(elf).counters(&rf_engine::rules::CounterKind::P1P1), 3, "{}", p.log());
}

/// Java: `CardProperty` with `SharesColorWith TriggeredProduced`.
#[test]
fn it_shares_a_color_with_the_mana() {
    for (creature, life) in [("Grizzly Bears", 1), ("Hill Giant", 0)] {
        let mut p = Position::new();
        p.field(ME, &["Same Color Land Watcher", "Forest", creature]);
        p.moves(ME, &["mana 0 Forest", creature]);
        p.run(1);
        assert_eq!(p.life(ME), 20 + life, "{}", p.log());
    }
}

/// Java: `AbilityUtils.getDefinedCards` with `TriggeredSpellAbility>TappedCards`.
#[test]
fn what_was_tapped_for_an_ability_is_known() {
    let moves = &["use Merfolk Tapper", "Grizzly Bears"];
    let mut p = watched("Fights", &["Merfolk Tapper", "Grizzly Bears", "Hill Giant"], &[], moves);
    p.run(1);
    let board = p.board(ME);
    assert_eq!((board.contains(&"Grizzly Bears"), board.contains(&"Hill Giant")), (false, true), "{}", p.log());
}

/// Java: `AbilityUtils.adjustTriggerContext` with `Spawner>`.
#[test]
fn a_delayed_trigger_is_about_the_card_that_led_to_it() {
    let mut p =
        watched("Fights", &["Late Return", "Ornithopter"], &["Moonlit Saga"], &["cast Moonlit Saga", "then yes"]);
    let thopter = find(&p, "Ornithopter");
    p.run(1);
    assert_eq!(p.zone(thopter), Zone::Battlefield, "{}", p.log());
    assert!(p.log().contains("sacrifices Ornithopter"), "{}", p.log());
}

/// Java: `MultiplePilesEffect`. Each player picks two piles, the rest is the third, and one of them goes.
#[test]
fn one_of_three_piles_goes() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..30 {
        let mut p = watched("Fights", &["Hill Giant", "Grizzly Bears", "Goblin Piker"], &["Three Piles"], &[]);
        p.moves(ME, &["cast Three Piles", "then Hill Giant", "then Grizzly Bears"]);
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.run(1);
        let left = |name| p.board(ME).contains(&name);
        seen.insert([left("Hill Giant"), left("Grizzly Bears"), left("Goblin Piker")]);
    }
    // the two that were chosen first, the one that was left over, or the empty pile between them
    let one_gone = [[false, false, true], [true, true, false], [true, true, true]];
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), one_gone);
}

/// Java: `CounterEffect` with `RememberSplicedOntoCounteredSpell`.
#[test]
fn what_was_spliced_onto_a_countered_spell_is_known() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 6]);
    p.field(YOU, &["Island"]);
    let hand = p.hand(ME, &["Glacial Ray", "Glacial Ray", "Shock"]);
    p.hand(YOU, &["Unsplice"]);
    p.moves(ME, &["cast Glacial Ray", "Glacial Ray", "you", "you"]);
    p.moves(YOU, &["respond", "cast Unsplice"]);
    p.run(1);
    let there: Vec<_> = hand.iter().map(|id| p.zone(*id)).collect();
    assert_eq!((p.life(YOU), there), (20, vec![Zone::Graveyard, Zone::Graveyard, Zone::Hand]), "{}", p.log());
}

/// Java: `CountersNoteEffect`, as `EffectEffect` and `ChangeZoneEffect` use it.
#[test]
fn it_comes_back_with_the_counters_it_had() {
    let mut p = watched("Fights", &["Small Coffin", "Grizzly Bears"], &["Break It"], &["use Small Coffin"]);
    let bears = find(&p, "Grizzly Bears");
    let kinds = [(rf_engine::rules::CounterKind::P1P1, 2), (rf_engine::rules::CounterKind::Lore, 1)];
    p.game.card_mut(bears).counters = kinds.to_vec();
    p.moves(ME, &["Grizzly Bears", "main2", "cast Break It"]);
    p.run(1);
    let card = p.game.card(bears);
    let counters: Vec<_> = kinds.iter().map(|(k, _)| card.counters(k)).collect();
    assert_eq!((card.zone, card.tapped, counters), (Zone::Battlefield, true, vec![2, 1]), "{}", p.log());
}

/// Java: `CardProperty` with `CanBeTargetedBy`.
#[test]
fn what_a_spell_could_target_instead() {
    // every creature, or only the Giant
    for (spell, life) in [("Break It", 2), ("Big Help", 1)] {
        let moves = [&format!("cast {spell}")[..], "Spell Sharer"];
        gains(watched("Fights", &["Spell Sharer", "Grizzly Bears", "Hill Giant"], &[spell], &moves), life);
    }
}

/// Java: `AnimateEffectBase` with `UntilAnimatedFaceup`.
#[test]
fn it_lasts_until_the_card_is_turned_up() {
    for (moves, size) in
        [(&["cast Cover Up"][..], (7, 7)), (&["cast Cover Up", "main2", "use a face-down card"], (0, 0))]
    {
        // it is a Forest
        let mut p = watched("Fights", &[], &["Cover Up"], moves);
        p.run(1);
        let id =
            *p.game.battlefield.iter().find(|id| p.game.card(**id).entered_turn == p.game.turn).expect("it is there");
        let now = &p.game.card(id).now;
        assert_eq!((now.power, now.toughness), size, "{}", p.log());
    }
}

/// Java: `StoreSVarEffect` with `Type$ Triggered`.
#[test]
fn the_greatest_mana_value_is_noted() {
    let moves = &["use Exile Noter", "Hill Giant", "main2", "use Exile Noter", "Grizzly Bears"];
    let mut p = watched("Fights", &["Exile Noter", "Grizzly Bears", "Hill Giant"], &[], moves);
    let noter = find(&p, "Exile Noter");
    p.run(1);
    assert!(!p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    assert_eq!(p.game.card(noter).now.power, 4, "{}", p.log());
}

/// Java: `Player.triggerElementalBend`.
#[test]
fn all_four_elements() {
    let moves = ["use Bend Watcher", "Grizzly Bears", "cast Earth Bending", "Forest", "use Bend Watcher #1"];
    let fights = ["attack Bend Watcher"];
    // air, earth and water, and fire as the last one
    for (moves, life) in [(moves.to_vec(), 103), ([&moves[..], &fights].concat(), 113), (fights.to_vec(), 1)] {
        gains(watched("Fights", &["Bend Watcher", "Grizzly Bears"], &["Earth Bending"], &moves), life);
    }
}

/// Java: `TriggerRolledDie` with `ValidSA`.
#[test]
fn what_rolled_a_die_is_copied() {
    gains(watched("Fights", &["Roll Copier"], &["Sure Roll"], &["cast Sure Roll"]), 4);
}

/// Java: `Card.getStoredRolls`. `RollDiceEffect.rerollDice` rolls those that are picked, also if they are the same.
#[test]
fn results_of_dice_are_stored() {
    for (more, size) in [(&[][..], 6), (&["main2", "use Dice Keeper #1", "then 1", "then 1", "then 1"], 4)] {
        let mut p = watched("Fights", &["Dice Keeper"], &[], &[&["use Dice Keeper"], more].concat());
        let keeper = find(&p, "Dice Keeper");
        p.run(1);
        assert_eq!(p.game.card(keeper).now.power, size, "{}", p.log());
    }
}

/// Java: `ChooseCardEffect` and `MakeCardEffect` with `ChosenMap`.
#[test]
fn copies_of_cards_that_another_player_has() {
    let mut p = watched("Fights", &[], &["Juggling"], &["cast Juggling"]);
    let theirs: Vec<_> = p.game.player(YOU).library.clone();
    for id in theirs {
        p.game.card_mut(id).zone = Zone::Nowhere;
    }
    p.game.player_mut(YOU).library.clear();
    p.put(YOU, Zone::Library, &["Hill Giant"; 5]);
    p.run(1);
    let giants = p.game.player(ME).hand.iter().filter(|id| p.game.name(**id) == "Hill Giant").count();
    assert_eq!((giants, p.game.player(YOU).library.len()), (3, 5), "{}", p.log());
}

/// Java: `CardCopyService.copyCard` shares `getLeavesPlayCommands`. Seed 6106300, game 168.
#[test]
fn tokens_made_together_end_the_same_things() {
    for (moves, name) in [(&[][..], "Hill Giant"), (&["end", "cast Break It", "Hill Giant #2"], "Body Print")] {
        let first = ["cast Two Giants", "Hill Giant", "main2", "use Body Print", "Hill Giant #1"];
        let mut p =
            watched("Fights", &["Body Print", "Hill Giant"], &["Two Giants", "Break It"], &[&first, moves].concat());
        let copy = find(&p, "Body Print");
        p.run(1);
        assert_eq!(p.game.name(copy), name, "{}", p.log());
    }
}

/// Java: `PlayEffect` with `ValidZone$ None`. Seed 6106300, game 16.
#[test]
fn a_card_that_was_only_made_is_copied_and_cast() {
    let mut p = watched("Fights", &[], &["Copy Out Of Nowhere"], &["cast Copy Out Of Nowhere"]);
    p.run(1);
    let token = p.game.battlefield.iter().find(|id| p.game.card(**id).token).map(|id| p.game.name(*id));
    assert_eq!(token, Some("Grizzly Bears"), "{}", p.log());
}

/// Java: `SpellAbilityEffect.addSelfTrigger` adds it to the side that the token shows. Seed 6106300, game 134.
#[test]
fn a_copy_of_a_back_side_is_sacrificed_as_well() {
    let mut p = watched("Fights", &["Notorious Copier"], &[], &["use Notorious Auntie"]);
    let copier = find(&p, "Notorious Copier");
    p.game.show_face(copier, rf_engine::rules::Face::Backside);
    p.run(1);
    assert!(p.log().contains("creates a "), "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Notorious Auntie").count(), 1, "{}", p.log());
}

/// Java: `Card.switchPhaseState` forgets which cards are encoded on it. Seed 6106300, game 292.
#[test]
fn a_card_is_no_longer_encoded_on_what_phased_out() {
    let first = ["cast Small Secret", "then yes"];
    for (moves, encoded) in [(&[][..], true), (&["main2", "cast Slip Out the Back", "Hill Giant"], false)] {
        let hand = ["Small Secret", "Slip Out the Back"];
        let mut p = watched("Fights", &["Hill Giant"], &hand, &[&first, moves].concat());
        let giant = find(&p, "Hill Giant");
        p.run(1);
        let secret = *p.game.player(ME).exile.first().expect("it is exiled");
        let on = p.game.card(secret).encoded_on.map(|o| o.id);
        assert_eq!(on, encoded.then_some(giant), "{}", p.log());
    }
}

/// Java: `MagicStack.isRepeatingTrigger`. CR 104.4b. Seed 6106700, game 168.
#[test]
fn an_endless_chain_of_triggers_is_a_draw() {
    let play = |field: &str, moves: &[&str]| {
        let mut p = watched("Fights", &[field], &["Small Secret"], &[&["cast Small Secret"], moves].concat());
        let outcome = p.run(1);
        (outcome, p.life(ME))
    };
    // 50 times are allowed
    assert_eq!(play("Endless Life", &[]), (rf_engine::Outcome::Finished(None), 71));
    // and as often as somebody wants it
    let wants = ["then yes"; 60];
    assert_eq!(play("Optional Life", &[&wants[..], &["then no"]].concat()).1, 81);
}

/// A token that is a copy notes on itself and finds it there. Java's `CardTraitBase.getSVar` looks at the original for
/// what the abilities of a token that is a copy stored. Seed 6106700, game 140.
#[test]
fn a_copy_has_the_number_that_it_noted() {
    let make = ["cast Two Giants", "Exile Noter", "main2", "use Exile Noter"];
    // the original sees the Giant go, and does not see itself go
    for (target, seen) in [("Hill Giant", vec![4, 4, 4]), ("Exile Noter", vec![1, 1])] {
        let mut p =
            watched("Fights", &["Exile Noter", "Hill Giant"], &["Two Giants"], &[&make[..], &[target]].concat());
        p.run(1);
        let all = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Exile Noter");
        let power: Vec<_> = all.map(|id| p.game.card(*id).now.power).collect();
        assert_eq!(power, seen, "{}", p.log());
        if target == "Exile Noter" {
            assert!(p.game.java_bug.get().is_some(), "{}", p.log());
        }
    }
}
