//! The cards and building blocks that came with Forge's later scripts: schooling, diving, another target, and abilities
//! that change dice. The outcomes are what Java's code does.

#[allow(dead_code)]
mod common;

use std::path::PathBuf;

use common::{ME, Position, YOU};
use rf_cards::compile::compile;
use rf_cards::db::{CardDb, Entry};
use rf_cards::script::RawCard;
use rf_cards::types::TypeLists;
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
