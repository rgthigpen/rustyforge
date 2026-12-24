//! North Star, Piracy, Shaman's Trance, Raging River and Shadow of the Goblin.

mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;

/// Java: `StaticAbilityManaConvert.checkManaConvert` asks, and the effect's `ForgetOnCast` ends it with the spell.
#[test]
fn north_star_lets_one_spell_be_paid_with_any_mana() {
    let mut p = Position::new();
    p.field(ME, &["North Star", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use North Star", "cast Shock", "yes", "you"]);
    p.run(1);
    // the fifth Forest paid for the red mana
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    // the effect is for that one spell
    assert!(p.game.cards_in(Zone::Command).is_empty(), "{}", p.log());
}

/// Java: `GameActionUtil.getAlternativeCosts` lets a player with Piracy tap lands of others, for spells.
#[test]
fn piracy_taps_the_lands_of_others_for_spells() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    let mountain = p.field(YOU, &["Mountain"])[0];
    p.hand(ME, &["Piracy", "Shock"]);
    p.moves(ME, &["cast Piracy", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(p.game.card(mountain).tapped, "{}", p.log());
}

/// Java: `SpellAbilityRestriction.checkZoneRestrictions` lets a player with Shaman's Trance use flashback on the cards of
/// others.
#[test]
fn shamans_trance_lets_flashback_work_in_any_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Shaman's Trance"]);
    let [purge, forest] = p.put(YOU, Zone::Graveyard, &["Coffin Purge", "Forest"])[..] else { panic!() };
    p.moves(ME, &["cast Shaman's Trance", "cast Coffin Purge with Flashback", "Forest"]);
    p.run(1);
    assert_eq!((p.zone(purge), p.zone(forest)), (Zone::Exile, Zone::Exile), "{}", p.log());
}

/// Java: `StaticAbilityContinuous.getAffectedCards` leaves out `YouOwn` for a player with Shaman's Trance.
#[test]
fn shamans_trance_lets_lands_be_played_from_any_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Crucible of Worlds"]);
    p.hand(ME, &["Shaman's Trance"]);
    p.put(YOU, Zone::Graveyard, &["Island"]);
    p.moves(ME, &["cast Shaman's Trance", "play Island"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Island"), "{}", p.log());
}

/// Java: `TwoPilesEffect` with `LeftRightPile$`. What cannot block the attacker that has chosen its pile is left out.
#[test]
fn raging_river_lets_only_the_creatures_of_a_pile_block_what_chose_it() {
    for (left, blocked) in [(&[][..], false), (&["Hill Giant"][..], true)] {
        let mut p = Position::new();
        p.field(ME, &["Raging River", "Beckoning Bear"]);
        p.field(YOU, &["Hill Giant"]);
        // the bear is the only attacker in the left pile, and has to be blocked by whatever can
        p.moves(ME, &["attack Beckoning Bear", "Beckoning Bear"]);
        p.moves(YOU, left);
        p.run(1);
        assert_eq!(p.life(YOU), if blocked { 20 } else { 18 }, "{left:?}\n{}", p.log());
    }
}

/// An origin that is the ante is a place nothing comes from.
#[test]
fn shadow_of_the_goblin_hurts_for_a_land_played_from_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Shadow of the Goblin", "Crucible of Worlds"]);
    p.put(ME, Zone::Graveyard, &["Mountain"]);
    p.moves(ME, &["play Mountain"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}
