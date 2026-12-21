//! Angrath's Fury searches the library and/or the graveyard for Angrath (`OriginAlternative`, Java's
//! `ChangeZoneEffect.changeHiddenOriginResolve`), and Mind Control keeps its creature with the Aura on it.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;

/// Angrath's Fury is cast from the hand; Angrath himself is in the graveyard: not the library, so the graveyard.
#[test]
fn angrath_is_found_in_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Angrath's Fury"]);
    let angrath = p.put(ME, Zone::Graveyard, &["Angrath, Minotaur Pirate"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    // the creature is the only target there is; then not the library, so the graveyard, and to take him
    p.moves(ME, &["cast Angrath's Fury", "you", "no", "yes", "Angrath, Minotaur Pirate"]);
    p.run(1);
    assert_eq!(p.zone(angrath), Zone::Hand, "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

/// The same with Angrath in the library: the library, not the graveyard as well.
#[test]
fn angrath_is_found_in_the_library() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Angrath's Fury"]);
    let angrath = p.put(ME, Zone::Library, &["Angrath, Minotaur Pirate"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["cast Angrath's Fury", "you", "yes", "no", "yes", "Angrath, Minotaur Pirate"]);
    p.run(1);
    assert_eq!(p.zone(angrath), Zone::Hand, "{}", p.log());
}

#[test]
fn a_stolen_creature_keeps_its_aura() {
    let mut p = Position::new();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Island", "Island", "Island", "Island", "Island"]);
    let aura = p.hand(ME, &["Mind Control"])[0];
    p.moves(ME, &["cast Mind Control", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, ME, "{}", p.log());
    assert_eq!(p.zone(aura), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(aura).attached_to, Some(bears), "{}", p.log());
}
