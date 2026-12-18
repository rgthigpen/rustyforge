//! Who knows which card in a hidden zone (`knowledge.rs` of the engine).

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;
use forge_engine::state::PlayerId;

const THIRD: PlayerId = PlayerId(2);

#[test]
fn a_hand_is_known_to_its_owner_only() {
    let mut p = Position::new();
    let hand = p.hand(YOU, &["Grizzly Bears", "Shock"]);
    for id in hand {
        assert!(p.game.knows_card(YOU, id));
        assert!(!p.game.knows_card(ME, id));
    }
    assert!(p.game.known_to(ME).is_empty());
}

#[test]
fn duress_shows_the_hand_to_everyone() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Swamp"]);
    let hand = p.hand(YOU, &["Grizzly Bears", "Shock", "Murder"]);
    p.hand(ME, &["Duress"]);
    p.moves(ME, &["cast Duress", "Murder"]);
    p.run(1);
    assert_eq!(p.zone(hand[2]), Zone::Graveyard, "{}", p.log());
    for who in [ME, YOU, THIRD] {
        assert!(p.game.knows_card(who, hand[1]), "player {} does not know the Shock", who.0);
    }
    assert!(p.game.known_to(ME).contains(&hand[1]));
    assert!(!p.game.known_to(ME).contains(&hand[2]), "a card in the graveyard is public, not hidden");
}

#[test]
fn a_card_that_was_seen_in_public_is_known_again_in_the_hand() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Unsummon"]);
    p.moves(ME, &["cast Unsummon", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Hand, "{}", p.log());
    assert!(p.game.knows_card(ME, bears) && p.game.known_to(ME).contains(&bears));
}

#[test]
fn shuffling_makes_the_library_unknown() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    p.hand(ME, &["Rampant Growth"]);
    let library = p.game.player(ME).library.clone();
    for id in &library {
        p.game.card_mut(*id).known = 1;
    }
    p.moves(ME, &["cast Rampant Growth", "Forest"]);
    p.run(1);
    let left = p.game.player(ME).library.clone();
    assert!(left.len() < library.len(), "{}", p.log());
    for id in left {
        assert!(!p.game.knows_card(ME, id), "{}", p.log());
    }
}
