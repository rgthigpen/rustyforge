//! Putting cards in order, with real cards: the words about where they go, and which of them ends up on top. The words
//! are a title, then what the first and what the last of the choices end up as.

#[allow(dead_code)]
mod common;

use common::{ABOUT, ME, Position, YOU};
use rf_engine::PlayerId;
use rf_engine::rules::Zone;

fn said() -> Vec<String> {
    ABOUT.with(|a| a.borrow().clone()).into_iter().filter(|a| a.starts_with("Order")).collect()
}

/// The names of a zone's cards, in the list's order: the top of a library first, the top of a graveyard last.
fn names(p: &Position, who: PlayerId, zone: Zone) -> Vec<String> {
    let player = p.game.player(who);
    let list = if zone == Zone::Graveyard { &player.graveyard } else { &player.library };
    list.iter().map(|id| p.game.name(*id).to_owned()).collect()
}

fn stacked(p: &mut Position, who: PlayerId, cards: &[&str]) {
    p.game.player_mut(who).library.clear();
    p.put(who, Zone::Library, cards);
}

const SPELLS: [&str; 3] = ["Shock", "Giant Growth", "Grizzly Bears"];

#[test]
fn the_last_of_them_is_on_top_of_a_library() {
    let mut p = Position::new();
    p.field(ME, &["Island"]);
    p.hand(ME, &["Index"]);
    stacked(&mut p, ME, &["Forest", "Shock", "Giant Growth", "Grizzly Bears", "Island", "Mountain", "Forest"]);
    let order = ["cast Index", "then Mountain", "then Grizzly Bears", "then Shock", "then Island", "then Giant Growth"];
    p.moves(ME, &order);
    p.run(1);
    assert_eq!(said(), ["Order on top of your library\nBottom\nTop"], "{}", p.log());
    // "Top" is the last of them
    let top = ["Giant Growth", "Island", "Shock", "Grizzly Bears", "Mountain"];
    assert_eq!(names(&p, ME, Zone::Library)[..5], top, "{}", p.log());
}

#[test]
fn another_players_library_is_said_to_be_theirs() {
    let mut p = Position::new();
    p.field(ME, &["Island"]);
    p.hand(ME, &["Portent"]);
    stacked(&mut p, YOU, &["Shock", "Giant Growth", "Grizzly Bears", "Forest"]);
    p.moves(ME, &["cast Portent", "then you", "then Grizzly Bears", "then Shock", "then Giant Growth", "no"]);
    p.run(1);
    assert_eq!(said(), ["Order on top of you's library\nBottom\nTop"], "{}", p.log());
    assert_eq!(names(&p, YOU, Zone::Library)[..3], ["Giant Growth", "Shock", "Grizzly Bears"], "{}", p.log());
}

#[test]
fn the_first_of_them_is_uppermost_at_the_bottom_of_a_library() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.hand(ME, &["Anticipate"]);
    let mut cards = vec!["Forest"];
    cards.extend(SPELLS);
    cards.push("Island");
    stacked(&mut p, ME, &cards);
    p.moves(ME, &["cast Anticipate", "then Giant Growth", "then Grizzly Bears", "then Shock"]);
    p.run(1);
    assert_eq!(said(), ["Order for the bottom of your library\nTop\nBottom"], "{}", p.log());
    // "Bottom" is the last of them: the very bottom card
    assert_eq!(names(&p, ME, Zone::Library), ["Island", "Grizzly Bears", "Shock"], "{}", p.log());
}

#[test]
fn creatures_of_two_players_go_to_their_owners_libraries() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Plains", "Plains", "Grizzly Bears"]);
    p.field(YOU, &["Gorger Wurm", "Glistener Elf"]);
    p.hand(ME, &["Hallowed Burial"]);
    p.moves(ME, &["cast Hallowed Burial", "then Glistener Elf", "then Grizzly Bears", "then Gorger Wurm"]);
    p.run(1);
    assert_eq!(said(), ["Order for the bottom of their owners' libraries\nTop\nBottom"], "{}", p.log());
    let theirs = names(&p, YOU, Zone::Library);
    assert_eq!(theirs[theirs.len() - 2..], ["Glistener Elf", "Gorger Wurm"], "{}", p.log());
}

#[test]
fn the_last_of_them_is_on_top_of_a_graveyard() {
    let buried = ["Shock", "Giant Growth", "Grizzly Bears", "Glistener Elf"];
    let play = |order: &[&str]| {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Forest"]);
        p.hand(ME, &["Fossil Find"]);
        p.put(ME, Zone::Graveyard, &buried);
        p.moves(ME, &["cast Fossil Find"]);
        p.moves(ME, order);
        ABOUT.with(|a| a.borrow_mut().clear());
        p.run(1);
        p
    };
    // which of them comes back at random is the same both times
    let first = play(&[]);
    let left: Vec<_> =
        buried.into_iter().filter(|c| names(&first, ME, Zone::Graveyard).iter().any(|n| n == c)).collect();
    assert_eq!(left.len(), 3, "{}", first.log());
    let order: Vec<_> = left.iter().rev().map(|c| format!("then {c}")).collect();
    let p = play(&order.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(said(), ["Order in your graveyard\nBottom\nTop"], "{}", p.log());
    // the last of them is on top; the spell goes there after that
    let mut there: Vec<_> = left.iter().rev().copied().collect();
    there.push("Fossil Find");
    assert_eq!(names(&p, ME, Zone::Graveyard), there, "{}", p.log());
}
