//! Cards that only needed one more piece each. What is right is whatever Forge does.

mod common;

use common::{ME, Position, THIRD, YOU};
use forge_engine::rules::{Face, Zone};

/// Whether I was able to do this whenever I had priority so far.
fn could(p: &Position, what: &str) -> bool {
    p.offered.borrow().contains(&(ME, what.to_owned()))
}

#[test]
fn werewolves_turn_when_nobody_casts_anything_and_back_after_two_spells() {
    let mut p = Position::new();
    let waif = p.field(ME, &["Reckless Waif"])[0];
    p.field(ME, &["Mountain", "Mountain"]);
    // Java only looks at a list of spells, which is empty before the first turn as well
    p.run(1);
    assert_eq!(p.game.card(waif).face, Face::Backside, "{}", p.log());
    p.run(1);
    // one spell is not enough to turn it back
    p.hand(ME, &["Shock", "Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(2);
    assert_eq!(p.game.card(waif).face, Face::Backside, "{}", p.log());
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you"]);
    p.run(2);
    assert_eq!(p.game.card(waif).face, Face::Original, "{}", p.log());
}

#[test]
fn whoever_has_more_than_each_other_player_gets_it() {
    // with equal life nobody does
    let mut p = Position::with_players(3);
    let dogs = p.field(ME, &["Wild Dogs"])[0];
    p.run(1);
    assert_eq!(p.game.card(dogs).controller, ME, "{}", p.log());
    let mut p = Position::with_players(3);
    p.field(ME, &["Wild Dogs", "Sokenzan Renegade"]);
    p.game.player_mut(YOU).life = 21;
    p.hand(THIRD, &["Forest", "Forest"]);
    p.hand(YOU, &["Forest"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Wild Dogs"], "{}", p.log());
    assert_eq!(p.board(THIRD), ["Sokenzan Renegade"], "{}", p.log());
    // two with the same number of cards, and nobody gets it
    let mut p = Position::with_players(3);
    let renegade = p.field(ME, &["Sokenzan Renegade"])[0];
    p.hand(THIRD, &["Forest"]);
    p.hand(YOU, &["Forest"]);
    p.run(1);
    assert_eq!(p.game.card(renegade).controller, ME, "{}", p.log());
}

#[test]
fn barren_glory_wants_nothing_else_and_an_empty_hand() {
    for (mine, hand, wins) in [(&[][..], &[][..], true), (&["Forest"], &[], false), (&[], &["Forest"], false)] {
        let mut p = Position::new();
        p.field(ME, &["Barren Glory"]);
        p.field(ME, mine);
        p.hand(ME, hand);
        // what opponents have does not matter
        p.field(YOU, &["Forest"]);
        p.run(1);
        assert_eq!(p.game.winner.is_some(), wins, "{mine:?} {hand:?}: {}", p.log());
    }
}

#[test]
fn an_additional_upkeep_never_comes_from_paradox_haze() {
    // Java counts the first upkeep before it asks whether there has been none
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island"]);
    p.hand(ME, &["Paradox Haze"]);
    p.moves(ME, &["cast Paradox Haze", "me"]);
    p.run(3);
    assert!(!p.log().contains("Paradox Haze triggers"), "{}", p.log());
}

#[test]
fn several_phases_are_added_at_once() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Grizzly Bears"]);
    p.hand(ME, &["Full Throttle"]);
    // before the usual combat there are two more, and what attacked untaps each time
    let attack = "attack Grizzly Bears";
    p.moves(ME, &["cast Full Throttle", attack, attack, attack]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());

    // two damage, two more upkeeps, each of which draws a card
    let mut p = Position::new();
    p.field(ME, &["Obeka, Splitter of Seconds", "Phyrexian Arena"]);
    p.moves(ME, &["attack Obeka, Splitter of Seconds"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(ME)), (18, 17), "{}", p.log());
}

#[test]
fn creatures_are_protected_from_the_color_that_was_chosen() {
    // the Giant is red, and can block only if they are protected from something else
    for (color, life) in [("red", 18), ("blue", 20)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Plains", "Plains", "Grizzly Bears"]);
        p.hand(ME, &["Akroma's Blessing"]);
        p.field(YOU, &["Hill Giant"]);
        p.moves(ME, &["cast Akroma's Blessing", color, "attack Grizzly Bears"]);
        if color == "blue" {
            p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{color}: {}", p.log());
    }
}

#[test]
fn a_shield_gives_protection_from_the_color_it_was_made_for() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Floating Shield"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["cast Floating Shield", "Grizzly Bears", "red"]);
    // sacrificed, it protects another one from the same color
    p.moves(ME, &["use Floating Shield", "Craw Wurm", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert!(!p.board(ME).contains(&"Floating Shield"), "{}", p.log());
}

#[test]
fn hexproof_from_the_chosen_color_only_stops_that() {
    for (color, dies) in [("black", false), ("red", true)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Skrelv, Defector Mite"]);
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
        p.hand(YOU, &["Murder"]);
        p.moves(ME, &["use Skrelv, Defector Mite", color, "Grizzly Bears"]);
        // if it cannot be the target, the Mite is the only one that is left
        p.moves(YOU, &["end", "cast Murder", "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(bears) == Zone::Graveyard, dies, "{color}: {}", p.log());
    }
}

#[test]
fn foretelling_costs_less_and_can_be_done_in_the_turns_of_others() {
    let foretell = "special Foretell Doomskar";
    let mut p = Position::new();
    p.field(ME, &["Plains", "Cosmos Charger"]);
    let card = p.hand(ME, &["Doomskar"])[0];
    p.run(1);
    p.moves(ME, &[foretell]);
    p.run(1);
    assert_eq!(p.zone(card), Zone::Exile, "{}", p.log());
    // without it neither is possible
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    p.run(1);
    p.hand(ME, &["Doomskar"]);
    p.run(1);
    assert!(!could(&p, foretell), "{}", p.log());
    // in my own turn, but for two mana
    p.run(1);
    assert!(could(&p, foretell), "{}", p.log());
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    p.hand(ME, &["Doomskar"]);
    p.run(1);
    assert!(!could(&p, foretell), "{}", p.log());
}

#[test]
fn plotting_and_unlocking_can_cost_less() {
    // each with exactly the mana that it costs then
    let cases: [(&[&str], &str, &str, &[&str]); 2] = [
        (&["Doc Aurlock, Grizzled Genius"], "Aloe Alchemist", "special Plot Aloe Alchemist", &["Forest"]),
        (
            &["Inquisitive Glimmer"],
            "",
            "special UnlockRight Derelict Attic // Widow's Walk",
            &["Swamp", "Swamp", "Swamp"],
        ),
    ];
    for (with, hand, action, lands) in cases {
        for (help, possible) in [(true, true), (false, false)] {
            let mut p = Position::new();
            p.field(ME, lands);
            if help {
                p.field(ME, with);
            }
            if hand.is_empty() {
                p.hand(ME, &["Derelict Attic"]);
                p.moves(ME, &["cast Derelict Attic"]);
                p.run(2);
            } else {
                p.hand(ME, &[hand]);
            }
            p.run(1);
            assert_eq!(could(&p, action), possible, "{action}: {}", p.log());
        }
    }
}

#[test]
fn what_is_face_down_can_cost_more_or_less_to_turn_up() {
    // Battering Craghorn has morph for three mana, and after it is cast there are as many
    let up = "special TurnUp Battering Craghorn";
    for (others, possible) in [(&[][..], true), (&["Exiled Doomsayer"], false)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Mountain", "Mountain"]);
        // it does not matter who has it
        p.field(YOU, others);
        p.hand(ME, &["Battering Craghorn"]);
        p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
        p.run(3);
        assert_eq!(could(&p, up), possible, "{others:?}: {}", p.log());
    }
    // the Swarm makes whatever is face down cheaper, and better once it is turned up
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let craghorn = p.hand(ME, &["Battering Craghorn", "Harrowing Swarm"])[0];
    p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
    p.run(2);
    p.moves(ME, &["cast Harrowing Swarm"]);
    p.run(2);
    let mountains = p.field(ME, &["Mountain", "Mountain"]);
    p.moves(ME, &[up]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    // {1}{R}{R} less two generic mana, of which there is only one
    assert!(mountains.iter().all(|id| p.game.card(*id).tapped) && tapped == 2, "{tapped}: {}", p.log());
    let card = p.game.card(craghorn);
    assert_eq!((card.rules.name.as_str(), card.counters.len()), ("Battering Craghorn", 1), "{}", p.log());
}
