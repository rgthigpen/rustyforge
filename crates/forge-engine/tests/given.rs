//! Keywords with parts that depend on the card that gives them, and what else only one or two cards give.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::PlayerId;
use forge_engine::rules::Zone;
use forge_engine::state::CardId;

fn with(land: &str, n: usize, cards: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, &vec![land; n]);
    p.field(ME, cards);
    p
}

fn find(p: &Position, name: &str) -> CardId {
    let found = p.game.battlefield.iter().find(|id| p.game.name(**id) == name);
    *found.unwrap_or_else(|| panic!("no {name}\n{}", p.log()))
}

/// An Aura or Equipment that is attached from the beginning.
fn attached(p: &mut Position, who: PlayerId, what: &str, to: CardId) -> CardId {
    let id = p.field(who, &[what])[0];
    p.game.card_mut(id).attached_to = Some(to);
    id
}

// --- protection ---

#[test]
fn protection_from_the_colors_you_have() {
    let mut p = with("Forest", 0, &["Grizzly Bears"]);
    let bears = find(&p, "Grizzly Bears");
    attached(&mut p, ME, "Pledge of Loyalty", bears);
    let theirs = p.field(YOU, &["Hill Giant", "Serra Angel", "Llanowar Elves"]);
    p.game.refresh();
    // white because of the Aura, which stays, and green because of the creature
    let safe: Vec<_> = theirs.iter().map(|id| p.game.is_guarded_from(bears, *id)).collect();
    assert_eq!(safe, [false, true, true]);
    p.run(1);
    assert!(p.board(ME).contains(&"Pledge of Loyalty"), "{}", p.log());
}

#[test]
fn protection_from_all_but_one_number() {
    let mut p = with("Forest", 0, &["Haktos the Unscarred"]);
    let haktos = find(&p, "Haktos the Unscarred");
    let theirs = p.field(YOU, &["Grizzly Bears", "Hill Giant"]);
    p.game.card_mut(haktos).chosen.number = Some(2);
    p.game.refresh();
    let safe: Vec<_> = theirs.iter().map(|id| p.game.is_guarded_from(haktos, *id)).collect();
    assert_eq!(safe, [false, true]);
}

fn bears_are_blocked(rescued: bool) -> Position {
    let mut p = with("Forest", 0, &["Cliffside Rescuer", "Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    if rescued {
        p.moves(ME, &["use Cliffside Rescuer", "Grizzly Bears"]);
    }
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
    p.run(1);
    p
}

#[test]
fn protection_from_opponents_is_not_there_before() {
    assert_eq!(bears_are_blocked(false).life(YOU), 20);
}

#[test]
#[should_panic(expected = "never happened")]
fn protection_from_opponents_of_who_gave_it() {
    bears_are_blocked(true);
}

#[test]
fn protection_from_colors_of_nobodys_commander() {
    // without a commander there are no such colors
    let mut p = with("Forest", 0, &["Grizzly Bears"]);
    let bears = find(&p, "Grizzly Bears");
    attached(&mut p, ME, "Commander's Plate", bears);
    let giant = p.field(YOU, &["Hill Giant", "Llanowar Elves"]);
    p.game.refresh();
    assert!(!p.game.is_guarded_from(bears, giant[0]));
    let mine = p.put(ME, Zone::Command, &["Llanowar Elves"])[0];
    p.game.make_commander(mine);
    p.game.refresh();
    let safe: Vec<_> = giant.iter().map(|id| p.game.is_guarded_from(bears, *id)).collect();
    assert_eq!(safe, [true, false]);
}

#[test]
fn an_aura_of_the_same_player_stays() {
    for (who, stays) in [(ME, true), (YOU, false)] {
        let mut p = with("Forest", 0, &["Grizzly Bears"]);
        let bears = find(&p, "Grizzly Bears");
        let strength = attached(&mut p, who, "Holy Strength", bears);
        let blessing = attached(&mut p, ME, "Benevolent Blessing", bears);
        // white
        p.game.card_mut(blessing).chosen.colors = Some(forge_cards::mana::Colors::WHITE);
        p.run(1);
        assert_eq!(p.zone(strength) == Zone::Battlefield, stays, "{}", p.log());
        assert_eq!(p.zone(blessing), Zone::Battlefield, "{}", p.log());
    }
}

#[test]
fn players_are_protected_too() {
    let mut p = with("Forest", 0, &["Runed Halo"]);
    let halo = find(&p, "Runed Halo");
    p.game.card_mut(halo).chosen.names = vec!["Hill Giant".to_owned()];
    p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
    p.moves(YOU, &["attack Hill Giant", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());

    let mut p = with("Forest", 0, &["Gor Muldrak, Amphinologist"]);
    p.field(YOU, &["Amphin Cutthroat", "Grizzly Bears"]);
    p.moves(YOU, &["attack Amphin Cutthroat", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn protection_for_a_turn_from_a_chosen_color() {
    let mut p = with("Plains", 4, &[]);
    p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
    p.hand(ME, &["Seht's Tiger"]);
    p.moves(YOU, &["attack Hill Giant", "attack Grizzly Bears"]);
    p.moves(ME, &["declareblockers", "cast Seht's Tiger", "then red"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn a_titan_that_wakes_up_is_safe_from_what_woke_it() {
    let mut p = with("Forest", 0, &["Opal Titan"]);
    let titan = find(&p, "Opal Titan");
    p.field(YOU, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    let giant = p.hand(YOU, &["Hill Giant"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(YOU, &["cast Hill Giant"]);
    p.run(2);
    assert_eq!(p.game.snap(titan).now.power, 4, "{}", p.log());
    assert!(p.game.is_guarded_from(titan, giant) && !p.game.is_guarded_from(titan, bears), "{}", p.log());
}

#[test]
fn protection_is_shared_one_color_at_a_time() {
    let mut p = with("Forest", 0, &["Escaped Shapeshifter"]);
    let shifter = find(&p, "Escaped Shapeshifter");
    let theirs = p.field(YOU, &["White Knight", "Hill Giant"]);
    let black = p.put(YOU, Zone::Hand, &["Doom Blade"])[0];
    p.game.refresh();
    assert!(p.game.is_guarded_from(shifter, black));
    assert!(!p.game.is_guarded_from(shifter, theirs[1]));
}

// --- others ---

#[test]
fn hexproof_from_its_own_colors() {
    let mut p = with("Forest", 0, &["Tam, Mindful First-Year", "Hill Giant"]);
    let giant = find(&p, "Hill Giant");
    let shock = p.put(YOU, Zone::Hand, &["Shock"])[0];
    let blade = p.put(YOU, Zone::Hand, &["Doom Blade"])[0];
    p.game.refresh();
    assert!(p.game.is_guarded_from(giant, shock) && !p.game.is_guarded_from(giant, blade));
}

fn treefolk_is_blocked(land: &str) -> Position {
    let mut p = with(land, 1, &["Magnigoth Treefolk"]);
    p.field(YOU, &["Forest", "Hill Giant"]);
    p.moves(ME, &["attack Magnigoth Treefolk"]);
    p.moves(YOU, &["Hill Giant blocks Magnigoth Treefolk"]);
    p.run(1);
    p
}

#[test]
fn no_landwalk_for_lands_that_only_they_have() {
    assert_eq!(treefolk_is_blocked("Swamp").life(YOU), 20);
}

#[test]
#[should_panic(expected = "never happened")]
fn landwalk_for_the_lands_you_have() {
    treefolk_is_blocked("Forest");
}
