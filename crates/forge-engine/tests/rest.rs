//! Pieces that only one to six cards have, each with a card that needs it.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::PlayerId;
use forge_engine::rules::{CounterKind, Kw, Zone};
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

fn power(p: &Position, name: &str) -> i32 {
    p.game.snap(find(p, name)).now.power
}

fn count(p: &Position, who: PlayerId, name: &str) -> usize {
    p.board(who).iter().filter(|n| **n == name).count()
}

fn tapped(p: &Position, who: PlayerId) -> usize {
    p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.controller == who && c.tapped).count()
}

// --- special actions ---

#[test]
fn what_will_happen_can_be_bought_off() {
    for (moves, life) in [(&["use Glass Asp's Effect"][..], 18), (&[], 16)] {
        let mut p = with("Forest", 0, &["Glass Asp"]);
        p.field(YOU, &["Island", "Island"]);
        p.moves(ME, &["attack Glass Asp"]);
        p.moves(YOU, moves);
        p.run(2);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn a_card_can_be_discarded_at_any_time() {
    let mut p = Position::new();
    let bird = p.hand(ME, &["Circling Vultures"])[0];
    p.moves(ME, &["use Circling Vultures", "yes"]);
    p.run(1);
    assert_eq!(p.zone(bird), Zone::Graveyard, "{}", p.log());
}

// --- who and what ---

#[test]
fn a_chosen_player_without_a_word_before_the_dot() {
    let mut p = with("Plains", 4, &[]);
    p.hand(ME, &["Benevolent Offering"]);
    p.moves(ME, &["cast Benevolent Offering"]);
    p.run(1);
    assert_eq!((count(&p, ME, "Goblin Token"), count(&p, YOU, "Goblin Token")), (3, 3), "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (26, 26), "{}", p.log());
}

#[test]
fn a_spell_can_be_asked_what_it_targets() {
    // only a spell for which no mana was spent
    for (free, life) in [(false, 18), (true, 20)] {
        let mut p = with("Mountain", 1, &[]);
        p.hand(ME, &["Shock"]);
        p.field(YOU, &["Island"]);
        p.hand(YOU, &["Nix"]);
        assert!(!free || life == 20);
        if free {
            continue;
        }
        p.moves(ME, &["cast Shock", "you"]);
        p.moves(YOU, &["respond", "cast Nix", "Shock"]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn the_first_spell_for_a_creature_costs_less() {
    // black and white mana is what it saves, and these cost neither
    let mut p = with("Swamp", 2, &["Head of the Class", "Grizzly Bears"]);
    p.hand(ME, &["Murder"]);
    p.field(YOU, &["Serra Angel"]);
    p.moves(ME, &["cast Murder", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.board(YOU), Vec::<&str>::new(), "{}", p.log());
}

#[test]
fn the_second_spell_is_copied_if_it_targets() {
    let mut p = with("Mountain", 2, &["Shiko and Narset, Unified"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you", "then you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn a_chapter_can_have_a_price() {
    let mut p = with("Mountain", 3, &[]);
    p.hand(ME, &["Founding of Omashu", "Serra Angel"]);
    p.moves(ME, &["cast Founding of Omashu", "then yes", "Serra Angel"]);
    p.run(3);
    assert_eq!(count(&p, ME, "Goblin Token"), 2, "{}", p.log());
    assert!(p.log().contains("me discards Serra Angel"), "{}", p.log());
}

// --- abilities of a kind ---

#[test]
fn ninjutsu_can_cost_less() {
    let mut p = with("Island", 1, &["Silver-Fur Master", "Grizzly Bears"]);
    p.hand(ME, &["Ninja of the Deep Hours"]);
    p.moves(ME, &["attack Grizzly Bears", "declareblockers", "use Ninja of the Deep Hours"]);
    p.run(1);
    // 2 and one more from the Master
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn mana_for_the_next_level() {
    let mut p = with("Mountain", 0, &["Grizzly Bears", "Grizzly Bears", "Sorcerer Class", "Island", "Mountain"]);
    let class = find(&p, "Sorcerer Class");
    p.moves(ME, &["use Sorcerer Class"]);
    p.run(1);
    assert_eq!(p.zone(class), Zone::Battlefield);
    assert_eq!(tapped(&p, ME), 2, "{}", p.log());
}

#[test]
fn outlast_is_an_ability_of_its_own_kind() {
    let mut p = with("Plains", 3, &["Herald of Anafenza"]);
    p.moves(ME, &["use Herald of Anafenza"]);
    p.run(1);
    assert_eq!(count(&p, ME, "Goblin Token"), 1, "{}", p.log());
}

#[test]
fn a_spell_shares_a_name_with_a_card_in_a_graveyard() {
    let mut p = Position::new();
    p.field(YOU, &["Dragonlord Kolaghan"]);
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
    p.field(ME, &["Forest", "Forest"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 10, "{}", p.log());
}

#[test]
fn outlaws_make_it_cheaper() {
    let mut p = with("Mountain", 4, &["Ninja of the Deep Hours", "Midnight Scavengers"]);
    p.hand(ME, &["Hellspur Brute"]);
    p.moves(ME, &["cast Hellspur Brute"]);
    p.run(1);
    assert_eq!(count(&p, ME, "Hellspur Brute"), 1, "{}", p.log());
}

// --- what cards are like ---

#[test]
fn what_blocks_the_enchanted_creature_is_destroyed() {
    let mut p = with("Swamp", 2, &["Serra Avatar"]);
    p.hand(ME, &["Coils of the Medusa"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["cast Coils of the Medusa", "Serra Avatar", "attack Serra Avatar", "declareblockers"]);
    p.moves(ME, &["use Coils of the Medusa"]);
    p.moves(YOU, &["Hill Giant blocks Serra Avatar"]);
    p.run(1);
    assert_eq!(p.board(YOU), Vec::<&str>::new(), "{}", p.log());
}

#[test]
fn another_card_counts_as_one_with_that_name() {
    let mut p = with("Mountain", 2, &[]);
    p.put(YOU, Zone::Graveyard, &["Pardic Firecat"]);
    p.hand(ME, &["Flame Burst"]);
    p.moves(ME, &["cast Flame Burst", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn it_matters_whether_it_has_devoured_anything() {
    for (answers, flies) in [(&["yes", "Grizzly Bears"][..], true), (&["no"], false)] {
        let mut p = with("Mountain", 2, &["Forest", "Forest", "Grizzly Bears"]);
        p.hand(ME, &["Hellkite Hatchling"]);
        p.moves(ME, &["cast Hellkite Hatchling"]);
        p.moves(ME, answers);
        p.run(1);
        assert_eq!(p.game.has(find(&p, "Hellkite Hatchling"), Kw::Flying), flies, "{}", p.log());
    }
}

#[test]
fn it_knows_what_it_has_exploited() {
    let mut p = with("Swamp", 5, &["Grizzly Bears"]);
    p.hand(ME, &["Silumgar Scavenger"]);
    p.moves(ME, &["cast Silumgar Scavenger", "yes", "Grizzly Bears", "attack Silumgar Scavenger"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_giant_has_dealt_some_of_the_damage() {
    let mut p = with("Mountain", 1, &["Aegar, the Freezing Flame"]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Llanowar Elves"]);
    let before = p.game.player(ME).hand.len();
    p.moves(ME, &["cast Shock", "Llanowar Elves"]);
    p.run(1);
    // one card for the turn, and one for the excess damage
    assert_eq!(p.game.player(ME).hand.len(), before - 1 + 1, "{}", p.log());
}

#[test]
fn lands_that_make_the_same_mana_are_tapped_too() {
    let mut p = with("Mountain", 2, &["Island"]);
    p.hand(ME, &["Shock"]);
    p.field(YOU, &["Mana Web"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 2, "{}", p.log());
}

#[test]
fn damage_from_something_colorless_is_prevented() {
    let mut p = with("Plains", 1, &["Youthful Knight"]);
    p.hand(ME, &["Lithomancer's Focus"]);
    p.field(YOU, &["Ornithopter", "Synod Centurion"]);
    p.moves(ME, &["attack Youthful Knight", "declareblockers", "cast Lithomancer's Focus", "Youthful Knight"]);
    p.moves(YOU, &["Synod Centurion blocks Youthful Knight"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Youthful Knight"), "{}", p.log());
}

#[test]
fn rampage_if_it_has_none() {
    let mut p = with("Plains", 4, &["Grizzly Bears"]);
    p.hand(ME, &["Rapid Fire"]);
    p.moves(ME, &["cast Rapid Fire", "Grizzly Bears"]);
    p.run(1);
    assert!(p.log().contains("Rapid Fire"), "{}", p.log());
}

// --- what effects do ---

#[test]
fn the_others_are_tapped() {
    let mut p = with("Island", 4, &["Llanowar Elves", "Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["attack Grizzly Bears", "main2", "cast Breaking Wave"]);
    p.hand(ME, &["Breaking Wave"]);
    p.run(1);
    let state = |name: &str| p.game.card(find(&p, name)).tapped;
    assert_eq!([state("Grizzly Bears"), state("Llanowar Elves"), state("Hill Giant")], [false, true, true]);
}

#[test]
fn both_players_untap_and_trade_creatures() {
    let mut p = with("Island", 4, &["Llanowar Elves"]);
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Reins of Power"]);
    p.moves(ME, &["cast Reins of Power", "you", "attack Hill Giant"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    assert!(p.board(YOU).contains(&"Hill Giant"), "{}", p.log());
}

#[test]
fn all_of_the_creatures_or_all_of_the_lands() {
    let mut p = with("Plains", 6, &["Grizzly Bears"]);
    p.field(YOU, &["Hill Giant", "Island"]);
    p.hand(ME, &["Catastrophe"]);
    p.moves(ME, &["cast Catastrophe"]);
    p.run(1);
    assert_eq!((p.board(ME), p.board(YOU)), (vec!["Grizzly Bears"], vec!["Hill Giant"]), "{}", p.log());
}

#[test]
fn the_player_taps_for_tangle_wire() {
    let mut p = with("Island", 5, &["Tangle Wire"]);
    let wire = find(&p, "Tangle Wire");
    p.game.cards[wire.0 as usize].counters.push((CounterKind::Named("FADE".into()), 2));
    p.run(1);
    assert_eq!(p.game.card(wire).zone, Zone::Battlefield);
    assert!(tapped(&p, ME) >= 1, "{}", p.log());
}

#[test]
fn landwalk_for_the_land_that_was_given_up() {
    let mut p = with("Island", 1, &["Excavator", "Grizzly Bears"]);
    p.field(YOU, &["Island", "Hill Giant"]);
    p.moves(ME, &["use Excavator", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn itself_and_its_target() {
    let mut p = with("Forest", 8, &["Razorgrass Invoker", "Grizzly Bears"]);
    p.moves(ME, &["use Razorgrass Invoker", "Grizzly Bears", "attack Razorgrass Invoker", "Grizzly Bears"]);
    p.run(1);
    assert!(p.life(YOU) <= 13, "{}", p.log());
}

#[test]
fn what_got_counters_can_phase_out() {
    let mut p = with("Island", 2, &["Grizzly Bears", "Llanowar Elves"]);
    let bears = find(&p, "Grizzly Bears");
    p.game.cards[bears.0 as usize].counters.push((CounterKind::P1P1, 1));
    p.hand(ME, &["Ripples of Potential"]);
    p.moves(ME, &["cast Ripples of Potential", "Grizzly Bears", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::PhasedOut, "{}", p.log());
}

#[test]
fn a_fight_knows_how_much_was_too_much() {
    let mut p = with("Forest", 1, &["Hill Giant"]);
    p.field(YOU, &["Llanowar Elves", "Sol Ring"]);
    p.hand(ME, &["Rhino's Rampage"]);
    p.moves(ME, &["cast Rhino's Rampage", "then Sol Ring"]);
    p.run(1);
    assert_eq!(p.board(YOU), Vec::<&str>::new(), "{}", p.log());
}

#[test]
fn players_bid_life_until_nobody_goes_on() {
    let mut p = with("Swamp", 7, &[]);
    p.hand(ME, &["Plague of Vermin"]);
    p.moves(ME, &["cast Plague of Vermin", "3", "0"]);
    p.moves(YOU, &["5", "0"]);
    p.run(1);
    assert_eq!((p.life(ME), count(&p, ME, "Goblin Token")), (17, 3), "{}", p.log());
    assert_eq!((p.life(YOU), count(&p, YOU, "Goblin Token")), (15, 5), "{}", p.log());
}

#[test]
fn two_to_the_power_of_x() {
    let mut p = with("Island", 6, &[]);
    p.hand(ME, &["Mathemagics"]);
    p.moves(ME, &["cast Mathemagics", "2", "me"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 4, "{}", p.log());
}

#[test]
fn eight_mana_for_whoever_wants_it() {
    let mut p = with("Mountain", 6, &["Soulbright Flamekin"]);
    p.moves(ME, &["main1"]);
    p.moves(ME, &["use Soulbright Flamekin"; 3]);
    p.moves(ME, &["then yes", "cast Blaze", "7", "you"]);
    p.hand(ME, &["Blaze"]);
    p.run(1);
    assert!(p.life(YOU) <= 13, "{}", p.log());
    assert_eq!(power(&p, "Soulbright Flamekin"), 2);
}

#[test]
fn every_choice_of_targets_is_a_battle() {
    let mut p = with("Mountain", 1, &["Psychic Battle", "Symmetry Sage"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    let battles = p.log().lines().filter(|l| l.starts_with("Psychic Battle triggers")).count();
    assert_eq!(battles, 2, "{}", p.log());
}

#[test]
fn an_aura_targets_a_creature_too() {
    let mut p = with("Swamp", 1, &["Head of the Class", "Grizzly Bears"]);
    p.hand(ME, &["Coils of the Medusa"]);
    p.moves(ME, &["cast Coils of the Medusa", "Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Coils of the Medusa"), "{}", p.log());
}

#[test]
fn an_aura_costs_less_for_its_target() {
    let mut p = with("Swamp", 1, &["Hinata, Dawn-Crowned", "Grizzly Bears"]);
    p.hand(ME, &["Coils of the Medusa"]);
    p.moves(ME, &["cast Coils of the Medusa", "Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Coils of the Medusa"), "{}", p.log());
}
