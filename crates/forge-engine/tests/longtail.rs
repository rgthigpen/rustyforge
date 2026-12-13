//! What few cards ask or say: what happened before, what others are like, odd costs and static abilities.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Kw, Zone};

fn with(cards: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, cards);
    p
}

const BLACK: [&str; 8] = ["Swamp"; 8];

fn pool(p: &Position) -> usize {
    p.game.player(ME).pool.len()
}

// --- what happened before ---

#[test]
fn damage_of_this_turn_is_remembered() {
    let mut p = with(&BLACK);
    p.field(ME, &["Mountain"]);
    p.hand(ME, &["Shock", "Final Punishment"]);
    p.moves(ME, &["cast Shock", "you", "cast Final Punishment", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn a_target_has_to_have_been_dealt_damage_by_the_source() {
    let mut p = with(&BLACK);
    p.field(ME, &["Wicked Akuba"]);
    p.moves(ME, &["attack Wicked Akuba", "main2", "use Wicked Akuba", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn life_lost_in_the_turn_before_counts() {
    let mut p = Position::new();
    let paladin = p.field(ME, &["Paladin of Atonement"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.game.snap(paladin).now.power, 1, "{}", p.log());
    p.run(1);
    assert_eq!(p.game.snap(paladin).now.power, 2, "{}", p.log());
}

#[test]
fn it_has_dealt_damage_to_an_opponent() {
    let mut p = Position::new();
    let outlaw = p.field(ME, &["Dunerider Outlaw"])[0];
    p.moves(ME, &["attack Dunerider Outlaw"]);
    p.run(2);
    assert_eq!(p.game.snap(outlaw).now.power, 2, "{}", p.log());
}

#[test]
fn creatures_that_were_blocked_are_known_after_combat() {
    let mut p = with(&["Swamp"]);
    p.hand(ME, &["Glyph of Doom"]);
    let wall = p.field(ME, &["Wall of Wood"])[0];
    let angel = p.field(YOU, &["Serra Angel"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["Wall of Wood blocks Grizzly Bears", "cast Glyph of Doom", "Wall of Wood"]);
    p.run(2);
    assert_eq!((p.zone(bears), p.zone(angel)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.zone(wall), Zone::Battlefield);
}

#[test]
fn untapped_lands_are_counted_as_the_turn_begins() {
    let mut p = with(&["Power Surge", "Mountain", "Mountain", "Mountain"]);
    let tapped = p.game.battlefield[1];
    p.game.card_mut(tapped).tapped = true;
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

// --- players ---

#[test]
fn only_opponents_without_cards_lose_life() {
    let mut p = with(&BLACK);
    p.field(ME, &["Tinybones, Trinket Thief"]);
    p.moves(ME, &["use Tinybones, Trinket Thief"]);
    p.run(1);
    assert_eq!(p.life(YOU), 10, "{}", p.log());

    let mut p = with(&BLACK);
    p.field(ME, &["Tinybones, Trinket Thief"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Tinybones, Trinket Thief"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn the_player_with_the_least_life_is_found() {
    let mut p = Position::new();
    let keeper = p.field(ME, &["Loxodon Peacekeeper"])[0];
    p.game.player_mut(YOU).life = 5;
    p.run(1);
    assert_eq!(p.game.card(keeper).controller, YOU, "{}", p.log());
}

#[test]
fn an_effect_can_depend_on_who_has_less_life() {
    let mut p = with(&["Plains", "Plains", "Plains"]);
    p.hand(ME, &["Timely Reinforcements"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.game.player_mut(ME).life = 12;
    p.moves(ME, &["cast Timely Reinforcements"]);
    p.run(1);
    assert_eq!((p.life(ME), p.board(ME).len()), (18, 6), "{}", p.log());

    let mut p = with(&["Plains", "Plains", "Plains"]);
    p.hand(ME, &["Timely Reinforcements"]);
    p.moves(ME, &["cast Timely Reinforcements"]);
    p.run(1);
    assert_eq!((p.life(ME), p.board(ME).len()), (20, 3), "{}", p.log());
}

#[test]
fn two_kinds_of_cards_can_have_to_be_there() {
    for (also, power) in [("Braid of Fire", 4), ("Mountain", 2)] {
        let mut p = with(&BLACK);
        p.field(ME, &["Ornithopter", also]);
        let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
        p.moves(ME, &["cast Okiba Salvage"]);
        p.hand(ME, &["Okiba Salvage"]);
        p.run(1);
        assert_eq!(p.game.snap(bears).now.power, power, "{}", p.log());
    }
}

#[test]
fn targets_can_have_to_have_the_same_colors() {
    for (other, zone) in [("Grizzly Bears", Zone::Graveyard), ("Serra Angel", Zone::Battlefield)] {
        let mut p = with(&BLACK);
        p.hand(ME, &["Dead Ringers"]);
        let both = p.field(YOU, &["Wall of Wood", other]);
        p.moves(ME, &["cast Dead Ringers", "Wall of Wood", other]);
        p.run(1);
        assert_eq!((p.zone(both[0]), p.zone(both[1])), (zone, zone), "{}", p.log());
    }
}

// --- cards ---

#[test]
fn power_and_toughness_count_together() {
    let mut p = with(&["Swamp"]);
    p.hand(ME, &["Cut Down"]);
    let bears = p.field(YOU, &["Serra Angel", "Grizzly Bears"])[1];
    p.moves(ME, &["cast Cut Down"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_card_can_lie_right_on_top_of_another() {
    for (yard, comes_back) in [(["Death Spark", "Grizzly Bears"], true), (["Grizzly Bears", "Death Spark"], false)] {
        let mut p = with(&["Mountain"]);
        let spark = p.put(ME, Zone::Graveyard, &yard);
        let spark = *spark.iter().find(|id| p.game.name(**id) == "Death Spark").unwrap();
        p.moves(ME, &["yes"]);
        p.run(1);
        assert_eq!(p.zone(spark) == Zone::Hand, comes_back, "{}", p.log());
    }
}

#[test]
fn the_greatest_mana_value_can_be_tied() {
    for (theirs, cards) in [("Krark's Thumb", 2), ("Jandor's Ring", 1)] {
        let mut p = with(&["Padeem, Consul of Innovation", "Lantern of Undersight", "Krark's Thumb"]);
        p.field(YOU, &[theirs]);
        // one for the turn, if it is not skipped
        p.game.turn = 1;
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), cards, "{}", p.log());
    }
}

// --- counts ---

#[test]
fn urzas_lands_make_more_together() {
    let lands = ["Urza's Mine", "Urza's Power Plant", "Urza's Tower"];
    for (n, most) in [(2, 2), (3, 7)] {
        let mut p = with(&lands[..n]);
        p.hand(ME, &["Jandor's Ring"]);
        let can = most >= 6;
        p.moves(ME, if can { &["cast Jandor's Ring"] } else { &[] });
        p.run(1);
        assert_eq!(p.board(ME).contains(&"Jandor's Ring"), can, "{}", p.log());
    }
}

#[test]
fn cards_in_all_hands_are_counted() {
    let mut p = Position::new();
    let multani = p.field(ME, &["Multani, Maro-Sorcerer"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    p.hand(YOU, &["Shock", "Shock", "Shock"]);
    p.game.turn = 1;
    p.run(1);
    assert_eq!(p.game.snap(multani).now.power, 6, "{}", p.log());
}

#[test]
fn x_can_be_the_number_of_targets() {
    let mut p = with(&["Mountain"]);
    p.hand(ME, &["Firestorm", "Forest", "Forest", "Forest"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Firestorm", "you", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (18, Zone::Graveyard), "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

// --- static abilities ---

#[test]
fn boasting_twice() {
    for (also, times) in [("Ornithopter", 1), ("Birgi, God of Storytelling", 2)] {
        let mut p = with(&["Arni Brokenbrow", "Mountain", "Mountain", "Mountain", also]);
        p.moves(ME, &["attack Arni Brokenbrow"]);
        p.moves(ME, &vec!["use Arni Brokenbrow"; times]);
        p.run(1);
        let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
        assert_eq!(tapped, 1 + times, "{}", p.log());
    }
}

#[test]
fn damage_becomes_poison_without_life() {
    let mut p = with(&["Phyrexian Unlife"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.game.player_mut(ME).life = 0;
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(2);
    let poison = p.game.player(ME).counters.iter().map(|(_, n)| n).sum::<i32>();
    assert_eq!((p.life(ME), poison), (0, 2), "{}", p.log());
}

#[test]
fn everything_withers() {
    let mut p = with(&["Everlasting Torment", "Mountain"]);
    p.hand(ME, &["Shock"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.moves(ME, &["cast Shock", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.game.snap(angel).counters(&CounterKind::M1M1), 2, "{}", p.log());
}

#[test]
fn tapped_creatures_can_block() {
    let mut p = with(&["Masako the Humorless"]);
    let wall = p.field(ME, &["Wall of Wood"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.run(1);
    p.game.card_mut(wall).tapped = true;
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["Wall of Wood blocks Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn it_can_block_dragons_as_if_it_had_reach() {
    let mut p = with(&["Dragon Hunter"]);
    p.field(YOU, &["Shivan Dragon"]);
    p.moves(YOU, &["attack Shivan Dragon"]);
    p.moves(ME, &["Dragon Hunter blocks Shivan Dragon"]);
    p.run(2);
    // and has protection from them
    assert_eq!((p.life(ME), p.board(ME)), (20, vec!["Dragon Hunter"]), "{}", p.log());
}

#[test]
fn counters_stay_on_a_card_that_leaves() {
    let mut p = with(&BLACK);
    let skull = p.field(YOU, &["Skullbriar, the Walking Grave"])[0];
    p.game.card_mut(skull).counters.push((CounterKind::P1P1, 1));
    p.hand(ME, &["Cut Down"]);
    p.moves(ME, &["cast Cut Down"]);
    p.run(1);
    assert_eq!(p.zone(skull), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.snap(skull).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn negative_power_deals_damage() {
    let mut p = with(&["Loot, the Anomaly"]);
    p.moves(ME, &["attack Loot, the Anomaly"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn cards_can_be_drawn_from_the_bottom() {
    let mut p = with(&["Lantern of Undersight"]);
    let last = *p.game.player(ME).library.last().unwrap();
    p.game.turn = 1;
    p.run(1);
    assert_eq!(p.zone(last), Zone::Hand, "{}", p.log());
}

// --- dice and coins ---

#[test]
fn different_results_are_counted() {
    let mut p = with(&["Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Circuits Act"]);
    p.moves(ME, &["cast Circuits Act"]);
    p.run(1);
    let rolls = &p.game.annals.players[0].rolls;
    let mut different = rolls.clone();
    different.dedup();
    assert_eq!((rolls.len(), p.board(ME).len() - 3), (3, different.len()), "{}", p.log());
}

#[test]
fn every_flip_that_is_won_counts() {
    let mut p = with(&["Goblin Traprunner", "Krark's Thumb"]);
    p.moves(ME, &["attack Goblin Traprunner"]);
    p.run(1);
    let won = p.log().matches("wins a coin flip").count();
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Goblin Token").count(), won, "{}", p.log());
    assert_eq!(p.game.annals.players[0].flips, 3);
}

// --- costs ---

#[test]
fn an_upkeep_can_add_mana() {
    let mut p = with(&["Braid of Fire"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["yes", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), pool(&p)), (18, 0), "{}", p.log());
    assert!(p.board(ME).contains(&"Braid of Fire"));
}

#[test]
fn a_whole_graveyard_can_be_the_price() {
    let mut p = with(&["Mountain"]);
    p.hand(ME, &["Shock"]);
    let yard = p.put(ME, Zone::Graveyard, &["Forest", "Grizzly Bears"]);
    p.field(YOU, &["Island", "Island"]);
    p.hand(YOU, &["Grip of Amnesia"]);
    p.moves(ME, &["cast Shock", "you", "yes"]);
    p.moves(YOU, &["respond", "cast Grip of Amnesia"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(yard[0]), p.zone(yard[1])), (18, Zone::Exile, Zone::Exile), "{}", p.log());
}

#[test]
fn only_the_card_drawn_last_can_be_discarded() {
    let mut p = with(&["Jandor's Ring", "Mountain", "Mountain"]);
    let old = p.hand(ME, &["Shock"])[0];
    let drawn = p.game.player(ME).library[0];
    p.game.turn = 1;
    p.moves(ME, &["use Jandor's Ring"]);
    p.run(1);
    assert_eq!((p.zone(old), p.zone(drawn)), (Zone::Hand, Zone::Graveyard), "{}", p.log());
}

#[test]
fn half_of_a_life_is_rounded_up() {
    let mut p = with(&["Swamp"; 4]);
    p.hand(ME, &["Temporal Extortion"]);
    p.game.player_mut(YOU).life = 13;
    p.moves(ME, &["cast Temporal Extortion", "no"]);
    p.moves(YOU, &["yes"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 6), "{}", p.log());
}

#[test]
fn somebody_else_can_pay_the_same_mana_cost() {
    let mut p = with(&["Ice Cave", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Mountain"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn a_name_with_a_comma_can_be_in_a_cost() {
    let mut p = with(&["Swamp", "Korlash, Heir to Blackblade"]);
    let other = p.hand(ME, &["Korlash, Heir to Blackblade"])[0];
    p.moves(ME, &["use Korlash, Heir to Blackblade"]);
    p.run(1);
    assert_eq!(p.zone(other), Zone::Graveyard, "{}", p.log());
}

#[test]
fn x_is_announced_before_anything_is_chosen() {
    let mut p = with(&["Mountain", "Mountain", "Serra Angel", "Grizzly Bears"]);
    p.hand(ME, &["Nahiri's Sacrifice"]);
    let dragon = p.field(YOU, &["Shivan Dragon"])[0];
    p.moves(ME, &["cast Nahiri's Sacrifice", "5", "Shivan Dragon"]);
    p.run(1);
    assert_eq!(p.board(ME), ["Grizzly Bears", "Mountain", "Mountain"], "{}", p.log());
    assert_eq!(p.zone(dragon), Zone::Graveyard, "{}", p.log());
}

// --- effects ---

#[test]
fn what_would_leave_is_exiled() {
    let mut p = with(&BLACK);
    p.field(ME, &["Whip of Erebos"]);
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Whip of Erebos"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
}

#[test]
fn any_number_of_them_phase_out() {
    let mut p = with(&["Island"; 4]);
    let (bears, angel) = (p.field(ME, &["Grizzly Bears"])[0], p.field(ME, &["Serra Angel"])[0]);
    p.hand(ME, &["Change of Plans"]);
    p.moves(ME, &["cast Change of Plans", "2", "Grizzly Bears", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.zone(angel), Zone::Battlefield, "{}", p.log());
}

#[test]
fn it_enters_with_the_counter_that_is_chosen() {
    let mut p = with(&["Swamp", "Swamp"]);
    let nipper = p.hand(ME, &["Boot Nipper"])[0];
    p.moves(ME, &["cast Boot Nipper", "Lifelink"]);
    p.run(1);
    let card = p.game.snap(nipper);
    assert!(card.now.kws.has(Kw::Lifelink) && !card.now.kws.has(Kw::Deathtouch), "{}", p.log());
}

#[test]
fn creatures_are_kept_up_to_a_total_power() {
    let mut p = with(&["Plains", "Plains", "Plains", "Plains", "Grizzly Bears", "Serra Angel", "Wall of Wood"]);
    p.hand(ME, &["Destined Confrontation"]);
    p.moves(ME, &["cast Destined Confrontation", "Grizzly Bears", "Wall of Wood"]);
    p.run(1);
    assert!(!p.board(ME).contains(&"Serra Angel") && p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn cards_put_into_exile_are_noticed_and_copies_are_not() {
    let mut p = with(&BLACK);
    let familiar = p.field(ME, &["Stonebinder's Familiar", "Whip of Erebos"])[0];
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
    p.moves(ME, &["use Whip of Erebos"]);
    p.run(1);
    assert_eq!(p.game.snap(familiar).counters(&CounterKind::P1P1), 1, "{}", p.log());

    let mut p = with(&["Mountain"]);
    let familiar = p.field(ME, &["Stonebinder's Familiar"])[0];
    p.hand(ME, &["Rimrock Knight"]);
    p.moves(ME, &["cast Boulder Rush", "Stonebinder's Familiar"]);
    p.run(1);
    assert_eq!(p.game.snap(familiar).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn what_enters_can_be_given_how_it_enters() {
    let mut p = with(&["Mountain", "Plains", "Plains", "Plains", "Twins of Discord"]);
    let bird = p.hand(ME, &["Shock", "Ornithopter"])[1];
    p.moves(ME, &["cast Shock", "you", "cast Ornithopter"]);
    p.run(1);
    assert_eq!(p.game.snap(bird).counters(&CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn what_enters_tapped_stays_so_if_another_effect_moves_it() {
    let mut p = Position::new();
    p.field(YOU, &["Land Equilibrium"]);
    let others = p.field(ME, &["Forest", "Forest"]);
    let knoll = p.hand(ME, &["Spinerock Knoll"])[0];
    p.moves(ME, &["play Spinerock Knoll", "Spinerock Knoll enters tapped.", "Forest"]);
    p.run(1);
    assert!(p.zone(knoll) == Zone::Battlefield && p.game.card(knoll).tapped, "{}", p.log());
    assert_eq!(p.zone(others[0]), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_token_that_made_mana_was_in_the_graveyard() {
    let mut p = with(&["Mountain"]);
    p.field(ME, &["Laboratory Drudge", "Treasure Token"]);
    p.hand(ME, &["Krark's Thumb"]);
    p.game.turn = 1;
    let cards = p.game.player(ME).hand.len();
    p.moves(ME, &["cast Krark's Thumb"]);
    p.run(1);
    // one for the turn and one for the Treasure
    assert_eq!(p.game.player(ME).hand.len(), cards - 1 + 2, "{}", p.log());
}

#[test]
fn equipment_that_attacks_has_no_defending_player() {
    for (who, left) in [("Grizzly Bears", 0), ("Komainu Battle Armor", 1)] {
        let mut p = with(&["Mountain", "Mountain", who]);
        p.hand(ME, &["Latulla's Orders"]);
        p.field(YOU, &["Krark's Thumb"]);
        p.moves(ME, &["cast Latulla's Orders", who, &format!("attack {who}"), "yes"]);
        p.run(1);
        assert_eq!(p.board(YOU).len(), left, "{}", p.log());
    }
}

#[test]
fn its_own_higher_cost_is_also_that_of_spells_cast_in_response() {
    let mut p = with(&["Mountain"; 5]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Island"; 10]);
    p.hand(YOU, &["Hurkyl's Final Meditation"]);
    p.moves(ME, &["respond", "cast Shock", "you"]);
    p.moves(YOU, &["cast Hurkyl's Final Meditation"]);
    p.run(1);
    let tapped = |who| {
        let own = p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.controller == who && c.tapped);
        own.count()
    };
    assert_eq!((tapped(ME), tapped(YOU)), (4, 10), "{}", p.log());
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn lands_are_tapped_and_their_mana_lost() {
    let mut p = with(&["Island", "Island", "Island"]);
    p.hand(ME, &["Mana Short"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Mana Short", "you"]);
    p.run(1);
    let yours = p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.controller == YOU && c.tapped);
    assert_eq!((yours.count(), p.game.player(YOU).pool.len()), (2, 0), "{}", p.log());
}

#[test]
fn an_attacker_becomes_blocked_by_nothing() {
    let mut p = with(&["Grizzly Bears"]);
    p.field(YOU, &["Plains", "Plains"]);
    p.hand(YOU, &["Curtain of Light"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["cast Curtain of Light"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());

    let mut p = with(&["Grizzly Bears"]);
    p.field(YOU, &["Trap Runner"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["use Trap Runner"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn all_of_a_type_are_tapped_or_untapped() {
    for (which, tapped) in [("tap", true), ("untap", false)] {
        let mut p = with(&["Island"; 4]);
        p.hand(ME, &["Turnabout"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.game.card_mut(bears).tapped = !tapped;
        p.moves(ME, &["cast Turnabout", "you", "Creature", which]);
        p.run(1);
        assert_eq!(p.game.card(bears).tapped, tapped, "{}", p.log());
    }
}

#[test]
fn a_game_can_be_drawn() {
    let mut p = Position::new();
    let card = p.field(ME, &["Divine Intervention"])[0];
    p.game.card_mut(card).counters.push((CounterKind::Named("INTERVENTION".into()), 1));
    p.run(1);
    assert_eq!(p.game.winner, Some(None), "{}", p.log());
}

#[test]
fn a_fight_can_be_declined() {
    for (answer, dragon) in [("yes", Zone::Graveyard), ("no", Zone::Battlefield)] {
        let mut p = with(&["Forest"; 2]);
        p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
        p.hand(ME, &["Kraul Harpooner"]);
        let angel = p.field(YOU, &["Serra Angel"])[0];
        p.moves(ME, &["cast Kraul Harpooner", "Serra Angel", answer]);
        p.run(1);
        assert_eq!(p.zone(angel), dragon, "{}", p.log());
    }
}

#[test]
fn an_opponent_chooses_one_of_their_own_creatures() {
    let mut p = with(&["Arena", "Forest", "Forest", "Forest", "Serra Angel"]);
    let bears = p.field(YOU, &["Grizzly Bears", "Wall of Wood"])[0];
    p.moves(ME, &["use Arena", "Serra Angel"]);
    p.moves(YOU, &["Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.board(ME).len(), 5, "{}", p.log());
}

#[test]
fn only_effects_of_opponents_cannot_make_it_sacrifice() {
    let mut p = with(&["Sigarda, Host of Herons", "Grizzly Bears"]);
    p.field(YOU, &["Swamp", "Swamp"]);
    p.hand(YOU, &["Diabolic Edict"]);
    p.moves(YOU, &["cast Diabolic Edict", "me"]);
    p.run(2);
    assert_eq!(p.board(ME).len(), 2, "{}", p.log());
}

#[test]
fn it_is_sacrificed_after_it_made_an_effect() {
    let mut p = with(&["Varchild's Crusader"]);
    let crusader = p.game.battlefield[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["use Varchild's Crusader", "attack Varchild's Crusader"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(crusader)), (17, Zone::Graveyard), "{}", p.log());
}

#[test]
fn x_takes_mana_of_one_color_only() {
    let mut p = with(&["Crimson Hellkite", "Mountain", "Mountain", "Forest"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Crimson Hellkite", "2", "Grizzly Bears"]);
    p.run(1);
    let forest = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Forest").copied().unwrap();
    assert!(!p.game.card(forest).tapped && p.zone(bears) == Zone::Graveyard, "{}", p.log());
}

#[test]
fn copies_of_tokens_and_of_what_is_not_there() {
    let mut p = with(&["Plains", "Goblin Token"]);
    let token = p.game.battlefield[1];
    p.game.card_mut(token).token = true;
    p.hand(ME, &["Wake the Reflections"]);
    p.moves(ME, &["cast Wake the Reflections"]);
    p.run(1);
    assert_eq!(p.board(ME), ["Goblin Token", "Goblin Token", "Plains"], "{}", p.log());

    let mut p = with(&["Forest", "Forest"]);
    p.hand(ME, &["Domesticated Mammoth"]);
    p.moves(ME, &["cast Domesticated Mammoth"]);
    p.run(1);
    let find = |name| *p.game.battlefield.iter().find(|id| p.game.name(**id) == name).unwrap();
    assert_eq!(p.game.card(find("Pacifism")).attached_to, Some(find("Domesticated Mammoth")), "{}", p.log());
}

#[test]
fn copies_enter_attacking_or_with_counters() {
    let mut p = with(&["Echoing Assault", "Serra Angel"]);
    p.moves(ME, &["attack Serra Angel"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.board(ME).len()), (15, 2), "{}", p.log());

    let mut p = with(&["Littjara Mirrorlake", "Forest", "Forest", "Island", "Forest", "Forest", "Grizzly Bears"]);
    p.moves(ME, &["use Littjara Mirrorlake", "Grizzly Bears"]);
    p.run(1);
    let token = p.game.battlefield.iter().find(|id| p.game.card(**id).token).copied().unwrap();
    assert_eq!(p.game.snap(token).now.power, 3, "{}", p.log());
}

#[test]
fn it_becomes_the_chosen_color() {
    for (color, zone) in [("red", Zone::Graveyard), ("green", Zone::Battlefield)] {
        let mut p = with(&["Wild Mongrel"]);
        p.hand(ME, &["Forest"]);
        // which has protection from green
        let outlaw = p.field(YOU, &["Dunerider Outlaw"])[0];
        p.moves(ME, &["attack Wild Mongrel", "use Wild Mongrel", color]);
        p.moves(YOU, &["Dunerider Outlaw blocks Wild Mongrel"]);
        p.run(1);
        assert_eq!(p.zone(outlaw), zone, "{}", p.log());
    }
}

#[test]
fn each_gets_as_many_counters_as_it_says_itself() {
    let mut p = with(&["Canopy Gargantuan", "Grizzly Bears", "Wall of Wood"]);
    p.run(1);
    let power = |name| p.game.snap(*p.game.battlefield.iter().find(|id| p.game.name(**id) == name).unwrap()).now.power;
    assert_eq!((power("Grizzly Bears"), power("Wall of Wood")), (4, 3), "{}", p.log());
}

#[test]
fn all_other_spells_are_countered() {
    let mut p = with(&["Mountain"]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Plains", "Plains", "Island", "Island", "Island"]);
    p.hand(YOU, &["Swift Silence"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["respond", "cast Swift Silence"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(YOU).hand.len()), (20, 1), "{}", p.log());
}

#[test]
fn the_defending_player_must_not_have_such_creatures() {
    for (theirs, attacks) in [("Serra Angel", false), ("Grizzly Bears", true)] {
        let mut p = with(&["Orgg"]);
        p.field(YOU, &[theirs]);
        if attacks {
            p.moves(ME, &["attack Orgg"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), if attacks { 14 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn who_attacks_casts_no_spells_afterwards() {
    for (other, hand) in [("Angelic Arbiter", 1), ("Wall of Wood", 0)] {
        let mut p = with(&["Mountain", "Serra Angel"]);
        p.hand(ME, &["Shock"]);
        p.field(YOU, &[other]);
        p.moves(ME, &["attack Serra Angel"]);
        // there is nothing to do in the second main phase if it cannot be cast
        if hand == 0 {
            p.moves(ME, &["main2", "cast Shock", "you"]);
        }
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), hand, "{}", p.log());
    }
}

#[test]
fn damage_to_what_has_left_is_still_counted() {
    let mut p = Position::new();
    let wurm = p.field(ME, &["Grothama, All-Devouring"])[0];
    p.game.card_mut(wurm).damage = 6;
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grothama, All-Devouring"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.player(YOU).hand.len()), (Zone::Graveyard, 2), "{}", p.log());
}

#[test]
fn spells_cost_less_for_types_that_lie_in_exile() {
    let mut p = with(&["Forest"; 4]);
    p.hand(ME, &["Cemetery Prowler", "Grizzly Bears"]);
    p.put(ME, Zone::Graveyard, &["Serra Angel"]);
    p.moves(ME, &["cast Cemetery Prowler", "cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn regenerating_is_counted() {
    let mut p = with(&["Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Murder"]);
    p.field(YOU, &["Spiny Starfish", "Island"]);
    p.moves(ME, &["cast Murder", "Spiny Starfish"]);
    p.moves(YOU, &["respond", "use Spiny Starfish"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Island", "Spiny Starfish", "Starfish Token"], "{}", p.log());
}

#[test]
fn an_ability_can_cost_less_for_some_targets() {
    for (target, tapped) in [("Grizzly Bears", 1), ("Serra Angel", 2)] {
        let mut p = with(&["Plains", "Plains", "Raft Security Officer"]);
        p.field(YOU, &["Grizzly Bears", "Serra Angel"]);
        p.moves(ME, &["use Raft Security Officer", target]);
        p.run(1);
        let lands = p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.rules.name == "Plains");
        assert_eq!(lands.filter(|c| c.tapped).count(), tapped, "{}", p.log());
    }
}

#[test]
fn what_a_wall_has_blocked_can_be_targeted() {
    let mut p = with(&["Grizzly Bears"]);
    p.field(YOU, &["Island", "Wall of Wood"]);
    p.hand(YOU, &["Glyph of Delusion"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["Wall of Wood blocks Grizzly Bears", "cast Glyph of Delusion", "Wall of Wood", "Grizzly Bears"]);
    p.run(1);
    let bears = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Grizzly Bears").copied().unwrap();
    assert_eq!(p.game.snap(bears).counters(&CounterKind::Named("GLYPH".into())), 2, "{}", p.log());
}

#[test]
fn an_empty_graveyard_can_be_the_price_as_well() {
    let mut p = with(&["Mountain"]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Island", "Island"]);
    p.hand(YOU, &["Grip of Amnesia"]);
    p.moves(ME, &["cast Shock", "you", "yes"]);
    p.moves(YOU, &["respond", "cast Grip of Amnesia"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}
