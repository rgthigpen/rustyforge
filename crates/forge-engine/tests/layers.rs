//! What cards are after everything that changes them. What is right is whatever Forge does; see
//! `GameAction.checkStaticAbilities` and the tables of changes in `Card.java`.

mod common;

use common::{ME, Position, YOU};
use forge_cards::CoreType;
use forge_engine::PlayerId;
use forge_engine::rules::{CounterKind, Kw, Zone};
use forge_engine::state::CardId;

const LANDS: &[&str] = &["Mountain", "Mountain", "Forest", "Forest", "Plains", "Plains", "Island", "Island"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

fn size(p: &Position, id: CardId) -> (i32, i32) {
    let now = p.game.card(id).now;
    (now.power, now.toughness)
}

fn controller(p: &Position, id: CardId) -> PlayerId {
    p.game.card(id).controller
}

fn abilities(p: &Position, id: CardId) -> usize {
    p.game.card(id).rules.activated.len()
}

#[test]
fn what_changes_who_is_affected_goes_first() {
    // the enchantment is older, but whom it gives reach depends on who flies
    let mut p = Position::new();
    p.field(ME, &["Chaosphere"]);
    let scarecrow = p.field(ME, &["Watchwing Scarecrow", "Air Elemental"])[0];
    assert!(p.game.has(scarecrow, Kw::Flying) && !p.game.has(scarecrow, Kw::Reach));
}

#[test]
fn lands_of_another_type_lose_everything_else() {
    let mut p = Position::new();
    let lands = p.field(ME, &["Bayou", "Azorius Guildgate", "Mutavault", "Forest"]);
    let before: Vec<_> = lands.iter().map(|l| abilities(&p, *l)).collect();
    assert_eq!(before, [2, 1, 2, 1]);
    p.field(YOU, &["Blood Moon"]);
    let after: Vec<_> = lands.iter().map(|l| abilities(&p, *l)).collect();
    assert_eq!(after, [1, 1, 1, 1]);
    let types: Vec<_> = lands.iter().map(|l| p.game.card(*l).rules.types.to_string()).collect();
    assert_eq!(types, ["Land - Mountain", "Land - Mountain", "Land - Mountain", "Basic Land - Forest"]);
}

#[test]
fn a_land_that_becomes_a_mountain_does_not_enter_tapped() {
    for (moon, tapped) in [(true, false), (false, true)] {
        let mut p = Position::new();
        if moon {
            p.field(YOU, &["Blood Moon"]);
        }
        let gate = p.hand(ME, &["Azorius Guildgate"])[0];
        p.moves(ME, &["play Azorius Guildgate"]);
        p.run(1);
        assert_eq!(p.game.card(gate).tapped, tapped, "{}", p.log());
    }
}

#[test]
fn losing_all_abilities_does_not_stop_later_ones() {
    let mut p = with_lands();
    let [angel, bear] = p.field(ME, &["Serra Angel", "Grizzly Bears"])[..] else { unreachable!() };
    p.field(ME, &["Glorious Anthem", "Humility", "Bonesplitter"]);
    assert_eq!((size(&p, angel), p.game.has(angel, Kw::Flying)), ((2, 2), false));
    p.hand(ME, &["Giant Growth"]);
    p.moves(ME, &["cast Giant Growth", "Grizzly Bears", "use Bonesplitter", "Grizzly Bears"]);
    p.run(1);
    // until end of turn is over, the equipment stays
    assert_eq!(size(&p, bear), (4, 2), "{}", p.log());
    assert!(p.log().contains("Giant Growth"), "{}", p.log());
}

#[test]
fn creature_types_are_replaced() {
    let mut p = with_lands();
    let elf = p.field(YOU, &["Llanowar Elves"])[0];
    p.hand(ME, &["Lignify"]);
    p.moves(ME, &["cast Lignify", "Llanowar Elves"]);
    p.run(1);
    let card = p.game.card(elf);
    assert_eq!((size(&p, elf), abilities(&p, elf)), ((0, 4), 0), "{}", p.log());
    assert_eq!(card.rules.types.to_string(), "Creature - Treefolk");
}

#[test]
fn control_lasts_as_long_as_the_aura() {
    let mut p = with_lands();
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Serra Angel"]);
    p.run(1);
    assert_eq!((controller(&p, angel), p.game.card(angel).settled), (ME, false), "{}", p.log());
    // it can attack once it has been there since the turn began
    p.moves(ME, &["attack Serra Angel"]);
    p.run(2);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn control_until_end_of_turn_ends_with_the_turn() {
    let mut p = with_lands();
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Threaten"]);
    p.moves(ME, &["cast Threaten", "Serra Angel", "attack Serra Angel"]);
    p.run(1);
    assert_eq!((p.life(YOU), controller(&p, angel)), (16, YOU), "{}", p.log());
    assert!(!p.game.has(angel, Kw::Haste));
}

#[test]
fn control_ends_when_the_thief_leaves() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Sower of Temptation"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Sower of Temptation", "Grizzly Bears"]);
    p.moves(YOU, &["main2", "cast Shock", "Sower of Temptation"]);
    p.run(1);
    assert!(p.log().contains("me gets control of Grizzly Bears"), "{}", p.log());
    assert_eq!((controller(&p, bear), p.board(ME).contains(&"Sower of Temptation")), (YOU, false), "{}", p.log());
}

#[test]
fn power_and_toughness_trade_places_last() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.game.card_mut(wurm).counters.push((CounterKind::P1P1, 1));
    p.hand(ME, &["Inside Out", "Giant Growth"]);
    // 6/4 with a counter is 7/5, and Giant Growth counts although it comes later
    p.moves(ME, &["attack Craw Wurm", "cast Inside Out", "Craw Wurm", "cast Giant Growth", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 8, "{}", p.log());
    assert_eq!(size(&p, wurm), (7, 5));
}

#[test]
fn a_giant_with_two_heads_blocks_twice() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Raging Goblin"]);
    let giant = p.field(YOU, &["Two-Headed Giant of Foriys"])[0];
    p.moves(ME, &["attack Grizzly Bears", "attack Raging Goblin"]);
    let blocks = "Two-Headed Giant of Foriys blocks ";
    p.moves(YOU, &[&format!("{blocks}Grizzly Bears"), &format!("{blocks}Raging Goblin"), "2", "2"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(giant)), (20, Zone::Battlefield), "{}", p.log());
    assert!(p.board(ME).iter().all(|n| LANDS.contains(n)), "{}", p.log());
}

#[test]
fn protection_stops_targets_damage_and_blocks() {
    let mut p = with_lands();
    let both = p.field(YOU, &["Grizzly Bears", "Silver Knight"]);
    p.hand(ME, &["Shock"]);
    // Shock cannot be aimed at the knight, so it goes to the only other target, a player
    p.moves(ME, &["cast Shock", "Silver Knight", "me"]);
    p.run(1);
    assert_eq!((p.zone(both[1]), p.life(ME)), (Zone::Battlefield, 18), "{}", p.log());

    let mut p = with_lands();
    let same = p.field(YOU, &["Silver Knight", "Grizzly Bears"]);
    p.hand(ME, &["Pyroclasm"]);
    p.moves(ME, &["cast Pyroclasm"]);
    p.run(1);
    assert_eq!((p.zone(same[0]), p.zone(same[1])), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());

    let mut p = Position::new();
    let [knight, goblin, bear] = p.field(ME, &["Silver Knight", "Raging Goblin", "Grizzly Bears"])[..] else {
        unreachable!()
    };
    assert!(!p.game.can_block(goblin, knight) && p.game.can_block(bear, knight));
}

#[test]
fn landwalk_needs_the_defender_to_have_the_land() {
    let mut p = Position::new();
    let walker = p.field(ME, &["River Bear"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Island"]);
    assert!(p.game.can_block(bear, walker));
    p.field(YOU, &["Island"]);
    assert!(!p.game.can_block(bear, walker));
}

#[test]
fn a_creature_cannot_stay_attached() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Island"]);
    let [axe, bear] = p.field(ME, &["Bonesplitter", "Grizzly Bears"])[..] else { unreachable!() };
    p.hand(ME, &["Mightstone's Animation"]);
    p.moves(ME, &["use Bonesplitter", "Grizzly Bears", "cast Mightstone's Animation", "Bonesplitter"]);
    p.run(1);
    assert_eq!((size(&p, axe), size(&p, bear)), ((4, 4), (2, 2)), "{}", p.log());
    assert_eq!(p.game.card(axe).attached_to, None);
}

#[test]
fn an_aura_that_is_a_land_stays() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Control Magic", "Song of the Dryads"]);
    p.moves(ME, &["cast Control Magic", "Grizzly Bears", "cast Song of the Dryads", "Control Magic"]);
    p.run(1);
    let aura = *p.game.battlefield.iter().find(|id| p.game.name(**id) == "Control Magic").expect("it stays");
    assert_eq!((p.game.card(aura).attached_to, abilities(&p, aura)), (None, 1), "{}", p.log());
    assert_eq!(controller(&p, bear), YOU);
}

#[test]
fn a_land_animates_itself_for_a_turn() {
    let mut p = with_lands();
    let vault = p.field(ME, &["Mutavault"])[0];
    p.moves(ME, &["use Mutavault", "attack Mutavault"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(vault).rules.is(CoreType::Creature)), (18, false), "{}", p.log());
    assert_eq!(size(&p, vault), (0, 0));
}

#[test]
fn a_book_keeps_the_whole_hand() {
    for (cards, left) in [(&["Spellbook"][..], 10), (&[], 7)] {
        let mut p = Position::new();
        p.field(ME, cards);
        p.hand(ME, &["Craw Wurm"; 10]);
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), left, "{}", p.log());
    }
}

#[test]
fn a_band_is_blocked_together_and_its_side_divides_the_damage() {
    let mut p = with_lands();
    let [hero, wurm] = p.field(ME, &["Benalish Hero", "Craw Wurm"])[..] else { unreachable!() };
    let giant = p.field(YOU, &["Giant Spider"])[0];
    p.moves(ME, &["attack Benalish Hero", "attack Craw Wurm", "Craw Wurm"]);
    // all of it goes to the one that survives
    p.moves(ME, &["0"]);
    p.moves(YOU, &["Giant Spider blocks Benalish Hero"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(hero), p.zone(wurm)), (20, Zone::Battlefield, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard);
}

#[test]
fn wither_leaves_counters() {
    let mut p = with_lands();
    p.field(ME, &["Sickle Ripper"]);
    let spider = p.field(YOU, &["Giant Spider"])[0];
    p.moves(ME, &["attack Sickle Ripper"]);
    p.moves(YOU, &["Giant Spider blocks Sickle Ripper"]);
    p.run(1);
    assert_eq!(size(&p, spider), (0, 2), "{}", p.log());
}

#[test]
fn exploration_allows_another_land() {
    let mut p = Position::new();
    p.field(ME, &["Exploration"]);
    p.hand(ME, &["Island", "Forest"]);
    p.moves(ME, &["play Island", "play Forest"]);
    p.run(1);
    assert_eq!(p.game.player(ME).lands_played, 2);
}

#[test]
fn a_goaded_creature_attacks() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Psychic Impetus"]);
    p.moves(ME, &["cast Psychic Impetus", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 16, "{}", p.log());
}

#[test]
fn everything_that_can_has_to_block_a_lure() {
    let mut p = with_lands();
    p.field(ME, &["Taunting Elf", "Craw Wurm"]);
    p.field(YOU, &["Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["attack Taunting Elf", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert!(p.log().contains("Grizzly Bears (2/2) blocks Taunting Elf"), "{}", p.log());
}

#[test]
fn ward_counters_what_is_not_paid_for() {
    for (lands, zone) in [(5, Zone::Graveyard), (4, Zone::Battlefield)] {
        let mut p = Position::new();
        p.field(YOU, &["Swamp"; 5][..lands]);
        let creature = p.field(ME, &["Tomakul Honor Guard"])[0];
        p.hand(YOU, &["Murder"]);
        p.moves(YOU, &["cast Murder", "Tomakul Honor Guard"]);
        p.run(1);
        assert_eq!(p.zone(creature), zone, "{lands} lands\n{}", p.log());
        assert!(p.log().contains("triggers: Ward"), "{}", p.log());
    }
}

#[test]
fn a_player_with_shroud_is_no_target() {
    let mut p = with_lands();
    p.hand(ME, &["Gilded Light"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Gilded Light"]);
    // it cannot be aimed at me
    p.moves(YOU, &["main2", "cast Shock", "me", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 18), "{}", p.log());
}

#[test]
fn only_the_newest_world_stays() {
    let mut p = with_lands();
    let old = p.field(YOU, &["Mystic Decree"])[0];
    let new = p.hand(ME, &["Mystic Decree"])[0];
    p.moves(ME, &["cast Mystic Decree"]);
    p.run(1);
    assert_eq!((p.zone(old), p.zone(new)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());

    // two that are equally new both go
    let mut p = with_lands();
    p.field(ME, LANDS);
    p.field(YOU, &["Mystic Decree"]);
    let dragon = p.hand(ME, &["Astral Dragon"])[0];
    p.moves(ME, &["cast Astral Dragon", "Mystic Decree"]);
    p.run(1);
    assert!(p.game.battlefield.iter().all(|id| p.game.name(*id) != "Mystic Decree"), "{}", p.log());
    assert!(p.game.has(dragon, Kw::Flying));
}

#[test]
fn what_was_attached_to_something_that_is_gone_is_known() {
    let mut p = with_lands();
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    let axe = p.field(YOU, &["Bonesplitter"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.game.card_mut(axe).attached_to = Some(bear);
    p.hand(ME, &["Murderous Spoils"]);
    p.moves(ME, &["cast Murderous Spoils", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), controller(&p, axe)), (Zone::Graveyard, ME), "{}", p.log());
}

#[test]
fn a_card_that_returns_itself_is_still_the_source() {
    let mut p = with_lands();
    p.field(ME, &["Llanowar Elves"]);
    let heroes = p.put(ME, Zone::Graveyard, &["Vladimir and Godfrey"])[0];
    p.moves(ME, &["use Vladimir and Godfrey"]);
    p.run(1);
    assert_eq!((p.zone(heroes), size(&p, heroes)), (Zone::Battlefield, (4, 3)), "{}", p.log());
}

#[test]
fn damage_in_combat_knows_the_defending_player() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Bonesplitter"]);
    let axe = p.field(YOU, &["Bonesplitter"])[0];
    p.hand(ME, &["Storm the Citadel"]);
    p.moves(ME, &["cast Storm the Citadel", "attack Grizzly Bears", "Bonesplitter"]);
    p.run(1);
    assert_eq!(p.zone(axe), Zone::Graveyard, "{}", p.log());
}
