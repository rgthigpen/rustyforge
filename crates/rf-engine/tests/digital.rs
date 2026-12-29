//! Mechanics of digital cards, and others that Forge's AI does not use much.

mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::Zone;

#[test]
fn intensity_grows_wherever_the_cards_are() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Static Discharge", "Static Discharge"]);
    p.moves(ME, &["cast Static Discharge", "you", "cast Static Discharge", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 3 - 4, "{}", p.log());
}

#[test]
fn double_team_makes_another_one_without_it() {
    let mut p = Position::new();
    let rouser = p.field(ME, &["Genasi Rabble-Rouser"])[0];
    p.moves(ME, &["attack Genasi Rabble-Rouser"]);
    p.run(1);
    let made = p.game.player(ME).hand.iter().copied().find(|id| p.game.name(*id) == "Genasi Rabble-Rouser");
    let made = made.unwrap_or_else(|| panic!("{}", p.log()));
    assert!(p.game.card(made).rules.triggers.is_empty() && p.game.card(rouser).rules.triggers.is_empty());
    // it attacks again, and nothing happens
    p.moves(ME, &["attack Genasi Rabble-Rouser"]);
    p.run(2);
    assert_eq!(p.log().matches("makes a card").count(), 1, "{}", p.log());
}

#[test]
fn a_leyline_begins_the_game_on_the_battlefield() {
    for (answer, zone) in [("Leyline of Sanctity", Zone::Battlefield), ("nothing", Zone::Hand)] {
        let mut p = Position::new();
        let leyline = p.hand(YOU, &["Leyline of Sanctity"])[0];
        p.moves(YOU, &[answer]);
        p.run(1);
        assert_eq!(p.zone(leyline), zone, "{}", p.log());
    }
}

#[test]
fn populate_copies_a_token() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Krenko's Command", "Wake the Reflections"]);
    p.moves(ME, &["cast Krenko's Command", "cast Wake the Reflections"]);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Goblin Token").count(), 3, "{}", p.log());
}

#[test]
fn everybody_gets_back_what_they_own() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Homeward Path"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Serra Angel", "main2", "use Homeward Path"]);
    p.run(1);
    assert_eq!(p.game.card(angel).controller, YOU, "{}", p.log());
}

/// The players stay in their order, whoever uses the Path. Java: `ControlGainVariantEffect`.
#[test]
fn the_order_of_the_players_stays() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"]);
    p.field(YOU, &["Homeward Path"]);
    let mine = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    let theirs = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Raise Either"]);
    p.moves(YOU, &["use Homeward Path"]);
    p.moves(ME, &["main2", "cast Raise Either", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(mine), p.zone(theirs)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

#[test]
fn only_so_many_untap() {
    let mut p = Position::new();
    p.field(ME, &["Winter Orb"]);
    let lands = p.field(YOU, &["Island", "Forest", "Plains"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    lands.iter().chain([&bear]).for_each(|id| p.game.card_mut(*id).tapped = true);
    p.moves(YOU, &["Forest"]);
    p.run(2);
    let tapped: Vec<_> = lands.iter().chain([&bear]).map(|id| p.game.card(*id).tapped).collect();
    assert_eq!(tapped, [true, false, true, false], "{}", p.log());
}

#[test]
fn some_need_company() {
    let mut p = Position::new();
    p.field(ME, &["Mogg Flunkies"]);
    p.moves(ME, &["attack Mogg Flunkies"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["attack Mogg Flunkies", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(YOU), 20 - 3 - 2, "{}", p.log());
}

#[test]
fn legends_band_together() {
    for (cathedral, life) in [(&["Cathedral of Serra"][..], 20), (&[], 15)] {
        let mut p = Position::new();
        p.field(ME, cathedral);
        p.field(ME, &["Isamaru, Hound of Konda", "Torsten Von Ursus"]);
        p.field(YOU, &["Giant Spider"]);
        p.moves(ME, &["attack Isamaru, Hound of Konda", "attack Torsten Von Ursus", "Torsten Von Ursus"]);
        p.moves(YOU, &["Giant Spider blocks Isamaru, Hound of Konda"]);
        p.run(1);
        // a band is blocked as one
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

/// Six lands, Lukamina, and these cards to discard.
fn druid(cards: &[&str]) -> (Position, rf_engine::state::CardId) {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 6]);
    let druid = p.field(ME, &["Lukamina, Moon Druid"])[0];
    p.hand(ME, cards);
    (p, druid)
}

#[test]
fn a_card_specializes_for_good() {
    let (mut p, druid) = druid(&["Plains", "Grizzly Bears"]);
    p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
    p.hand(YOU, &["Murder"]);
    // only the land goes with white
    p.moves(ME, &["use Lukamina, Moon Druid", "white"]);
    p.run(1);
    assert_eq!(p.game.name(druid), "Lukamina, Hawk Form", "{}", p.log());
    assert_eq!(p.game.player(ME).graveyard.len(), 1, "{}", p.log());
    let tapped = |p: &Position| p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped(&p), 3, "{}", p.log());
    // it stays what it is elsewhere, and in Java this one does not find itself again
    p.moves(YOU, &["cast Murder", "Lukamina, Hawk Form"]);
    p.run(2);
    assert_eq!((p.zone(druid), p.game.name(druid)), (Zone::Graveyard, "Lukamina, Hawk Form"), "{}", p.log());
}

#[test]
fn a_card_can_unspecialize() {
    let (mut p, druid) = druid(&["Island"]);
    p.field(YOU, &["Swamp", "Swamp", "Swamp", "Hill Giant"]);
    p.hand(YOU, &["Murder"]);
    p.moves(ME, &["use Lukamina, Moon Druid", "blue"]);
    p.moves(YOU, &["main2", "cast Murder", "Lukamina, Crocodile Form"]);
    p.run(2);
    assert_eq!((p.zone(druid), p.game.name(druid)), (Zone::Battlefield, "Lukamina, Moon Druid"), "{}", p.log());
    assert!(p.game.card(druid).tapped, "{}", p.log());
}

#[test]
fn a_colour_without_a_card_for_it_is_taken_back() {
    let (mut p, druid) = druid(&["Plains"]);
    p.moves(ME, &["use Lukamina, Moon Druid", "red"]);
    p.run(1);
    assert_eq!(p.game.name(druid), "Lukamina, Moon Druid", "{}", p.log());
    assert_eq!(p.game.player(ME).hand.iter().filter(|id| p.game.name(**id) == "Plains").count(), 1, "{}", p.log());
    assert!(p.game.battlefield.iter().all(|id| !p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn one_specializes_in_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 6]);
    p.field(YOU, &["Hill Giant"]);
    let karlach = p.put(ME, Zone::Graveyard, &["Karlach, Raging Tiefling"])[0];
    p.hand(ME, &["Mountain"]);
    p.moves(ME, &["use Karlach, Raging Tiefling", "red"]);
    p.run(1);
    assert_eq!(p.zone(karlach), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.name(karlach), "Karlach, Tiefling Berserker", "{}", p.log());
}

const LEYLINE: &str = "If a card would be put into an opponent's graveyard from anywhere, exile it instead.";

#[test]
fn an_omen_and_a_leyline_both_want_the_card() {
    for (text, zone) in [("Omen", Zone::Library), (LEYLINE, Zone::Exile)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Plains"]);
        p.field(YOU, &["Leyline of the Void"]);
        let dragon = p.hand(ME, &["Riling Dawnbreaker"])[0];
        p.moves(ME, &["cast Signaling Roar", text]);
        p.run(1);
        assert_eq!(p.zone(dragon), zone, "{}", p.log());
    }
}

#[test]
fn what_arrives_does_not_look_back() {
    // it has gained an ability for when it leaves the graveyard
    for (spell, zombies) in [("Raise Dead", 1), ("Zombify", 0)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Oglor, Devoted Assistant"]);
        p.hand(ME, &[spell]);
        let before = p.game.player(ME).library.len();
        p.put(ME, Zone::Library, &["Hill Giant", "Swamp"]);
        p.game.player_mut(ME).library.rotate_left(before);
        p.moves(ME, &["Hill Giant", &format!("cast {spell}")]);
        p.run(1);
        assert_eq!(p.board(ME).iter().filter(|n| **n == "Zombie Token").count(), zombies, "{}", p.log());
    }
}

#[test]
fn a_perpetual_ward_counts_on_the_battlefield() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 7]);
    p.put(ME, Zone::Graveyard, &["Wilson, Bear Comrade"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wilson = p.game.player(ME).graveyard[0];
    // as if it had specialized before it died
    assert!(p.game.specialize_into(wilson, 4));
    p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
    p.hand(YOU, &["Murder"]);
    p.moves(ME, &["use Wilson, Majestic Bear"]);
    p.moves(YOU, &["main2", "cast Murder", "Grizzly Bears"]);
    p.run(1);
    // nobody can pay for ward
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert!(p.log().contains("Murder is countered"), "{}", p.log());
}

#[test]
fn a_heisted_card_can_be_played_with_any_mana() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Grave Expectations"]);
    // the only card there that is not a land
    let library = std::mem::take(&mut p.game.player_mut(YOU).library);
    let giant = p.put(YOU, Zone::Library, &["Hill Giant"])[0];
    p.game.player_mut(YOU).library.extend(library.iter().copied().filter(|id| *id != giant));
    let heist = "Heist target opponent's library.";
    p.moves(ME, &["cast Grave Expectations", heist, "cast Hill Giant"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(giant).controller, ME, "{}", p.log());
    // what let it be played is over
    assert!(p.game.player(ME).command.is_empty(), "{}", p.log());
}

#[test]
fn a_warped_spell_counts_for_void() {
    for (cast, left) in [("cast Axavar, Fate Thief with Warp", 0), ("cast Axavar, Fate Thief", 1)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp", "Swamp", "Mountain", "Mountain"]);
        p.hand(ME, &["Axavar, Fate Thief", "Hill Giant"]);
        p.put(YOU, Zone::Library, &["Grizzly Bears"]);
        p.moves(ME, &[cast]);
        p.run(1);
        // it discards the other card in the end step
        let giants = p.game.player(ME).hand.iter().filter(|id| p.game.name(**id) == "Hill Giant").count();
        assert_eq!(giants, left, "{}", p.log());
    }
}

#[test]
fn one_returns_from_exile() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let immortal = p.put(ME, Zone::Exile, &["Mister Immortal"])[0];
    p.moves(ME, &["use Mister Immortal"]);
    p.run(1);
    assert_eq!(p.zone(immortal), Zone::Battlefield, "{}", p.log());
    assert!(p.game.card(immortal).tapped, "{}", p.log());
}

const HIDDEN: &str = "a face-down card";

/// Lukamina has specialized, and then she is turned face down.
fn hidden_druid(then: &[&str], theirs: &[&str]) -> (Position, rf_engine::state::CardId) {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Mountain", "Mountain", "Swamp", "Swamp", "Swamp"]);
    let druid = p.field(ME, &["Lukamina, Moon Druid"])[0];
    assert!(p.game.specialize_into(druid, 4));
    p.hand(ME, &["Cyber Conversion", "Murder"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(YOU, &["Break Open"]);
    let form = p.game.name(druid).to_owned();
    assert_ne!(form, "Lukamina, Moon Druid");
    p.moves(ME, &["cast Cyber Conversion", &form]);
    p.moves(ME, then);
    p.moves(YOU, theirs);
    p.run(1);
    (p, druid)
}

#[test]
fn a_specialized_card_turns_up_as_its_front() {
    let (p, druid) = hidden_druid(&[], &[]);
    assert_eq!(p.game.name(druid), HIDDEN, "{}", p.log());
    let (p, druid) = hidden_druid(&[], &["main2", "cast Break Open"]);
    assert_eq!(p.game.name(druid), "Lukamina, Moon Druid", "{}", p.log());
}

#[test]
fn a_specialized_card_that_dies_face_down_stays_nameless() {
    let (p, druid) = hidden_druid(&["main2", "cast Murder", HIDDEN], &[]);
    assert_eq!((p.zone(druid), p.game.name(druid)), (Zone::Graveyard, HIDDEN), "{}", p.log());
}
