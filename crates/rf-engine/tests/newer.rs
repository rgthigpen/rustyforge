//! The cards and building blocks that came with Forge's later scripts: schooling, diving, another target, and abilities
//! that change dice. The outcomes are what Java's code does.

#[allow(dead_code)]
mod common;

use std::path::PathBuf;

use common::{ME, Position, YOU, dice};
use rf_cards::compile::compile;
use rf_cards::db::{CardDb, Entry};
use rf_cards::script::RawCard;
use rf_cards::types::TypeLists;
use rf_engine::describe::{at_work, effect_text};
use rf_engine::library::Library;
use rf_engine::rules::{CounterKind, Zone};
use rf_engine::state::CardId;

fn with_lands() -> Position {
    let mut p = Position::new();
    for who in [ME, YOU] {
        for land in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
            p.field(who, &[land, land, land]);
        }
    }
    p
}

fn counters(p: &Position, id: CardId) -> i32 {
    p.game.card(id).counters.iter().map(|(_, n)| n).sum()
}

fn named(p: &Position, part: &str) -> usize {
    p.game.battlefield.iter().filter(|id| p.game.name(**id).to_lowercase().contains(part)).count()
}

#[test]
fn bala_gives_schooling_to_the_other_creatures() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let bala = p.hand(ME, &["Bala, Hammer of Halsia"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Bala, Hammer of Halsia", "main2", "cast Shock", "you", "then yes"]);
    p.run(1);
    assert_eq!(counters(&p, bears), 1, "{}", p.log());
    assert_eq!(counters(&p, bala), 0, "{}", p.log());
    // the test cards have one stand-in for several tokens
    assert_eq!(named(&p, "goblin"), 1, "{}", p.log());
}

#[test]
fn a_prowler_dives_until_it_hits_while_attacking() {
    let mut p = with_lands();
    let prowler = p.field(ME, &["Deepwater Prowler"])[0];
    let wall = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Tormenting Voice", "Forest"]);
    assert!(p.game.can_block(wall, prowler));
    p.moves(ME, &["cast Tormenting Voice", "Forest"]);
    p.run(1);
    assert!(p.game.card(prowler).marks.diving, "{}", p.log());
    // not only until the end of the turn
    p.run(1);
    assert!(!p.game.can_block(wall, prowler), "{}", p.log());
    p.moves(ME, &["attack Deepwater Prowler"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
    assert!(!p.game.card(prowler).marks.diving, "{}", p.log());
    assert!(p.game.can_block(wall, prowler));
}

#[test]
fn a_diving_blocker_stays_under() {
    let mut p = with_lands();
    let prowler = p.field(ME, &["Deepwater Prowler"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Tormenting Voice", "Forest"]);
    p.moves(ME, &["cast Tormenting Voice", "Forest"]);
    p.run(1);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["Deepwater Prowler blocks Grizzly Bears"]);
    p.run(1);
    assert!(p.log().contains("Deepwater Prowler deals 1 damage"), "{}", p.log());
    assert!(p.game.card(prowler).marks.diving, "{}", p.log());
}

#[test]
fn a_shark_pup_copies_what_a_shark_triggers() {
    let mut p = with_lands();
    p.field(ME, &["Shark Pup"]);
    p.hand(ME, &["Goramou the Coral-Taken"]);
    p.moves(ME, &["cast Goramou the Coral-Taken", "use Shark Pup"]);
    p.run(1);
    assert_eq!(named(&p, "blood"), 2, "{}", p.log());
}

/// Java lets the player who controls the copy of "discard that card" do it, although the card is in another hand.
#[test]
fn a_copied_discard_is_that_of_the_one_who_copied_it() {
    let mut p = with_lands();
    p.field(ME, &["Shark Pup"]);
    p.field(YOU, &["Arius, Flyby Trawler", "Marauding Mako"]);
    p.moves(YOU, &["attack Arius, Flyby Trawler"]);
    p.moves(ME, &["end", "use Shark Pup"]);
    p.run(2);
    assert!(p.log().contains("me discards"), "{}", p.log());
    let mako = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Marauding Mako").expect("it is there");
    assert_eq!(counters(&p, mako), 0, "{}", p.log());
}

#[test]
fn a_shark_pup_leaves_other_triggers_alone() {
    let mut p = with_lands();
    p.field(ME, &["Shark Pup"]);
    p.hand(ME, &["Elvish Visionary"]);
    p.moves(ME, &["cast Elvish Visionary"]);
    p.run(1);
    assert!(!p.offered.borrow().iter().any(|(_, what)| what == "use Shark Pup"), "{}", p.log());
}

#[test]
fn a_misdirection_has_to_choose_another_target() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Shock", "Misdirection"]);
    // no answer for the new target: there has to be one all the same
    p.moves(ME, &["cast Shock", "you", "cast Misdirection", "Shock"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn a_misdirection_without_another_target_changes_nothing() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Murder", "Misdirection"]);
    p.moves(ME, &["cast Murder", "Craw Wurm", "cast Misdirection", "Murder"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

/// It is still on the stack while it resolves (CR 608.2n), and has a single target.
#[test]
fn a_misdirection_can_take_the_place_of_the_target() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Shock", "Misdirection"]);
    p.hand(YOU, &["Misdirection"]);
    // theirs would send the Shock elsewhere, and mine sends theirs to itself
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["cast Misdirection", "Shock"]);
    p.moves(ME, &["cast Misdirection", "Misdirection"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_moratorium_stone_exiles_all_of_a_name() {
    let mut p = with_lands();
    p.field(ME, &["Moratorium Stone"]);
    let mine = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    let theirs = p.put(YOU, Zone::Graveyard, &["Grizzly Bears", "Craw Wurm"]);
    let there = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Moratorium Stone #1", "Grizzly Bears"]);
    p.run(1);
    for id in [mine, theirs[0], there] {
        assert_eq!(p.zone(id), Zone::Exile, "{}", p.log());
    }
    assert_eq!(p.zone(theirs[1]), Zone::Graveyard, "{}", p.log());
}

/// The same die is rolled both times. With a counter for each change, one die can be changed again.
#[test]
fn xenosquirrels_change_the_same_die_twice() {
    let game = |answers: &[&str]| {
        let mut p = with_lands();
        let squirrels = p.field(ME, &["Xenosquirrels", "Chicken à la King", "Storm Crow"])[0];
        p.game.card_mut(squirrels).counters.push((CounterKind::P1P1, 3));
        p.moves(ME, &[&["use Chicken à la King"], answers].concat());
        p.run(1);
        (counters(&p, squirrels), p)
    };
    let (left, p) = game(&[]);
    let log = p.log();
    let at = log.find(" rolls ").expect("a die is rolled") + " rolls ".len();
    let n: i32 = log[at..=at].parse().expect("one die");
    assert_eq!(left, 3, "{log}");
    let (first, second) = (format!("then {n}"), format!("then {}", n + 1));
    let (left, p) = game(&[&first, "then increase", &second, "then increase"]);
    assert_eq!(left, 1, "{}", p.log());
    assert!(p.log().contains(&format!("{} is now {}", n + 1, n + 2)), "{}", p.log());
}

#[test]
fn a_centaur_rolls_the_picked_results_again() {
    let game = |answers: &[&str]| {
        let mut p = with_lands();
        let centaur = p.hand(ME, &["Centaur of Attention"])[0];
        p.moves(ME, &["cast Centaur of Attention"]);
        p.run(1);
        let first = p.game.card(centaur).marks.rolls.clone();
        p.moves(ME, answers);
        p.run(2);
        (first, p.game.card(centaur).marks.rolls.len(), p)
    };
    let (first, _, _) = game(&[]);
    let (_, stored, p) = game(&[&format!("then {}", first[0])]);
    assert_eq!(stored, 5, "{}", p.log());
    assert_eq!(p.log().matches(" rolls ").count(), 2, "{}", p.log());
}

/// A line that cannot be read is not there, so the card must not be played without it.
#[test]
fn a_card_with_an_unknown_static_ability_is_refused() {
    let (raw, problems) = RawCard::parse("Name:Muddle\nTypes:Enchantment\nS:Mode$ Muddles | ValidPlayer$ You");
    let types = TypeLists::default();
    let (card, more) = compile(&raw, &types, |_| None);
    let problems = [problems, more].concat();
    let entry = Entry { path: PathBuf::new(), raw, card, problems, printed: Default::default() };
    let cards = Library::of(CardDb::of(vec![entry], types), Default::default());
    assert!(cards.find("Muddle").is_err());
}

/// Java looks at what it is face down, so not at the morph ability.
#[test]
fn a_face_down_creature_has_no_abilities() {
    let mut p = with_lands();
    p.field(ME, &["Muraganda Petroglyphs"]);
    let bender = p.hand(ME, &["Willbender"])[0];
    p.moves(ME, &["cast Willbender with FaceDown"]);
    p.run(1);
    assert_eq!(p.game.card(bender).now.power, 4, "{}", p.log());
}

/// What a die came to that `ME` rolled with Chicken à la King, for these cards and answers.
fn rolled(mine: &[&str], theirs: &[&str], results: &[i32], answers: &[&str]) -> (i32, Position) {
    let mut p = with_lands();
    p.field(ME, &["Chicken à la King", "Storm Crow", "Dice Reader"]);
    p.field(ME, mine);
    p.field(YOU, theirs);
    dice(results);
    p.moves(ME, &[&["use Chicken à la King"], answers].concat());
    p.run(1);
    (p.life(ME) - 20, p)
}

#[test]
fn a_clam_rolls_only_a_three_again() {
    let (now, p) = rolled(&["Clam-I-Am"], &[], &[3, 3, 5], &["then 3", "then 3"]);
    assert_eq!(now, 5, "{}", p.log());
    // nobody is asked about anything else
    let (now, p) = rolled(&["Clam-I-Am"], &[], &[4], &[]);
    assert_eq!(now, 4, "{}", p.log());
    assert!(!p.log().contains("Clam-I-Am:"), "{}", p.log());
}

#[test]
fn a_squirrel_adds_one_to_a_die_of_anyone() {
    let (now, p) = rolled(&["Snickering Squirrel"], &[], &[5], &["then 5"]);
    assert_eq!(now, 6, "{}", p.log());
    let mut p = with_lands();
    p.field(ME, &["Chicken à la King", "Storm Crow", "Dice Reader"]);
    let squirrel = p.field(YOU, &["Snickering Squirrel"])[0];
    dice(&[2]);
    p.moves(ME, &["use Chicken à la King"]);
    p.moves(YOU, &["then 2"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert!(p.game.card(squirrel).tapped);
}

#[test]
fn a_scheme_adds_two_to_every_die_without_asking() {
    let (now, p) = rolled(&["Squirrel-Powered Scheme"], &["Squirrel-Powered Scheme"], &[4], &[]);
    assert_eq!(now, 6, "{}", p.log());
    // two of them, and then a choice for what they came to
    let mine = ["Squirrel-Powered Scheme", "Squirrel-Powered Scheme", "Snickering Squirrel"];
    let (now, p) = rolled(&mine, &[], &[1], &["then 5"]);
    assert_eq!(now, 6, "{}", p.log());
}

#[test]
fn a_sprocketer_keeps_one_result_and_uses_it() {
    let mut p = with_lands();
    let knight = p.field(ME, &["Socketed Sprocketer", "Chicken à la King", "Storm Crow", "Dice Reader"])[0];
    p.game.card_mut(knight).marks.rolls = vec![2, 5];
    dice(&[6, 1]);
    // the old results go without a question
    p.moves(ME, &["use Socketed Sprocketer"]);
    p.run(1);
    assert_eq!(p.game.card(knight).marks.rolls, [6], "{}", p.log());
    p.moves(ME, &["use Chicken à la King", "then 1"]);
    p.run(2);
    assert_eq!(p.life(ME), 32, "{}", p.log());
    assert!(p.game.card(knight).marks.rolls.is_empty(), "{}", p.log());
}

#[test]
fn a_sprocketer_draws_for_a_six_only() {
    for (stored, drawn, left) in [(&[4, 6][..], 1, &[4][..]), (&[4, 5], 0, &[4, 5])] {
        let mut p = with_lands();
        let knight = p.field(ME, &["Socketed Sprocketer"])[0];
        p.game.card_mut(knight).marks.rolls = stored.to_vec();
        if drawn == 1 {
            p.moves(ME, &["main2", "use Socketed Sprocketer #1"]);
        }
        p.run(1);
        assert!(drawn == 1 || !p.offered.borrow().iter().any(|(_, what)| what.contains("Sprocketer #1")));
        assert_eq!(p.game.card(knight).marks.rolls, left, "{}", p.log());
    }
}

fn die(p: &Position) -> CardId {
    p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Die Token").expect("a die")
}

#[test]
fn a_die_of_pippas_is_as_big_as_its_result() {
    let mut p = with_lands();
    p.field(ME, &["Pippa, Duchess of Dice"]);
    dice(&[4]);
    p.moves(ME, &["use Pippa, Duchess of Dice"]);
    p.run(1);
    let now = p.game.card(die(&p)).now;
    assert_eq!((now.power, now.toughness), (4, 4), "{}", p.log());
    // a die that lies there can be increased as well, by anyone
    p.field(YOU, &["Snickering Squirrel"]);
    p.moves(YOU, &["use Die Token", "then 4"]);
    p.run(1);
    let now = p.game.card(die(&p)).now;
    assert_eq!((now.power, now.toughness), (5, 5), "{}", p.log());
    assert_eq!(p.game.card(die(&p)).marks.rolls, [5]);
}

#[test]
fn a_die_that_nothing_can_change_is_not_offered() {
    let mut p = with_lands();
    // the first is free and only for dice that are rolled, the other one is about dice of its controller
    p.field(ME, &["Pippa, Duchess of Dice", "Squirrel-Powered Scheme"]);
    p.field(YOU, &["Socketed Sprocketer"]);
    dice(&[1]);
    p.moves(ME, &["use Pippa, Duchess of Dice"]);
    p.run(1);
    assert_eq!(p.game.card(die(&p)).now.power, 3, "{}", p.log());
    assert!(!p.offered.borrow().iter().any(|(_, what)| what.contains("Die Token")), "{}", p.log());
}

/// Whoever rolls a die again is the one who has rolled it. Java: `DieRollResult.setPlayer`.
#[test]
fn pippa_rolls_a_die_of_another_player() {
    let mut p = with_lands();
    let pippa = p.field(YOU, &["Pippa, Duchess of Dice", "Dice Reader"])[0];
    p.field(ME, &["Chicken à la King", "Storm Crow", "Dice Reader"]);
    dice(&[6, 2]);
    p.moves(ME, &["use Chicken à la King"]);
    p.moves(YOU, &["then 6"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 22), "{}", p.log());
    assert!(p.game.card(pippa).tapped);
    // it has just entered, so it cannot be tapped
    let mut p = with_lands();
    p.field(ME, &["Chicken à la King", "Storm Crow"]);
    let pippa = p.hand(ME, &["Pippa, Duchess of Dice"])[0];
    dice(&[6]);
    p.moves(ME, &["cast Pippa, Duchess of Dice", "main2", "use Chicken à la King"]);
    p.run(1);
    assert!(!p.game.card(pippa).tapped && !p.log().contains("Pippa, Duchess of Dice:"), "{}", p.log());
}

/// CR 701.20: what is taken from the top has to be shown if it has to be of a kind, and the others know it from then on.
#[test]
fn a_card_that_is_taken_for_what_it_is_is_shown() {
    for (spell, shown) in [("Open Look", true), ("Impulse", false)] {
        let mut p = with_lands();
        for id in p.game.player(ME).library.clone() {
            p.game.card_mut(id).zone = Zone::Nowhere;
        }
        p.game.player_mut(ME).library.clear();
        let top = p.put(ME, Zone::Library, &["Hill Giant"; 9]);
        p.hand(ME, &[spell]);
        p.moves(ME, &[&format!("cast {spell}"), "Hill Giant"]);
        p.run(1);
        let taken = top.into_iter().find(|id| p.zone(*id) == Zone::Hand).expect("one is taken");
        assert_eq!(p.game.knows_card(YOU, taken), shown, "{}", p.log());
    }
}

/// One Flagbearer among all the targets is enough, whichever part of the spell it is a target of.
#[test]
fn a_later_part_of_a_spell_can_target_the_flagbearer() {
    for second in ["Standard Bearer", "Craw Wurm"] {
        let mut p = with_lands();
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        let theirs = p.field(YOU, &["Standard Bearer", "Craw Wurm"]);
        p.hand(ME, &["Two Marks"]);
        p.moves(ME, &["cast Two Marks", "Grizzly Bears", second]);
        p.run(1);
        assert_eq!(counters(&p, bears), 1, "{}", p.log());
        // it is the only one left that can be chosen in the end
        assert_eq!((counters(&p, theirs[0]), counters(&p, theirs[1])), (1, 0), "{}", p.log());
    }
}

/// Everybody does something in turn order, also after that was turned around (CR 101.4).
#[test]
fn everybody_acts_in_the_new_turn_order() {
    for turned in [false, true] {
        let mut p = Position::with_players(3);
        p.field(ME, &["Upside Down", "Round of Drinks"]);
        p.moves(
            ME,
            if turned { &["use Upside Down", "main2", "use Round of Drinks"] } else { &["use Round of Drinks"] },
        );
        p.run(1);
        let log = p.log();
        let at = |who: &str| log.find(&format!("{who} draws")).unwrap_or_else(|| panic!("nothing for {who}\n{log}"));
        assert_eq!(at("third") < at("you"), turned, "{log}");
    }
}

/// An effect says what it does, and the one token that it is about can be told from the others.
#[test]
fn an_effect_says_what_it_does_and_to_what() {
    let mut p = with_lands();
    let other = p.field(ME, &["Eager Drummer", "Grizzly Bears"])[1];
    p.moves(ME, &["use Eager Drummer"]);
    p.run(1);
    let does = vec!["This creature attacks each combat if able.".to_owned()];
    let effects = &p.game.player(ME).command;
    assert_eq!(effects.len(), 1, "{}", p.log());
    assert!(p.game.is_effect(effects[0]) && !p.game.is_effect(other));
    assert_eq!(effect_text(&p.game, effects[0]), does);
    let goblin = *p.game.battlefield.iter().find(|id| p.game.card(**id).token).expect("a token");
    assert_eq!(at_work(&p.game, goblin), does);
    assert!(at_work(&p.game, other).is_empty());
}
