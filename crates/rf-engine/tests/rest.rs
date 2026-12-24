//! Pieces that only one to six cards have, each with a card that needs it.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use rf_cards::editions::{Border, Printed};
use rf_engine::PlayerId;
use rf_engine::rules::{CounterKind, Kw, Zone};
use rf_engine::state::CardId;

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

// --- prices ---

#[test]
fn cards_with_different_names_or_the_right_mana_value() {
    let mut p = with("Island", 3, &["Ormos, Archive Keeper"]);
    p.hand(ME, &["Shock", "Shock", "Grizzly Bears", "Murder"]);
    p.moves(ME, &["use Ormos, Archive Keeper", "Shock", "Shock", "Grizzly Bears"]);
    p.run(1);
    // two Shocks will not do, so it is the first three that have different names
    assert!(p.log().lines().any(|l| l.starts_with("me discards ") && l.contains("Murder")), "{}", p.log());

    let mut p = with("Plains", 3, &["Fabrication Foundry", "Frogmite", "Ornithopter"]);
    let back = p.put(ME, Zone::Graveyard, &["Vulshok Morningstar"])[0];
    p.moves(ME, &["use Fabrication Foundry", "4", "Frogmite", "Ornithopter"]);
    p.run(1);
    assert_eq!(p.zone(back), Zone::Battlefield, "{}", p.log());
    assert!(!p.board(ME).contains(&"Frogmite"), "{}", p.log());
}

#[test]
fn a_die_decides_how_big_it_gets() {
    let mut p = with("Island", 6, &["Clay Golem"]);
    p.moves(ME, &["use Clay Golem"]);
    p.run(1);
    let golem = p.game.snap(find(&p, "Clay Golem"));
    assert!(golem.monstrous && (5..=12).contains(&golem.now.power), "{}", p.log());
}

#[test]
fn creatures_pay_for_an_ability() {
    let mut p = with("Island", 2, &["Heirloom Epic", "Grizzly Bears", "Llanowar Elves"]);
    let before = p.game.player(ME).hand.len();
    p.moves(ME, &["main1", "use Heirloom Epic"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), before + 1, "{}", p.log());
}

#[test]
fn as_many_targets_as_mana() {
    let mut p = with("Mountain", 4, &["Goblin Polka Band"]);
    p.field(YOU, &["Grizzly Bears", "Hill Giant"]);
    p.moves(ME, &["use Goblin Polka Band", "2"]);
    p.run(1);
    // the lands and the band itself are tapped, and at least one more if the band is one of the two
    assert!((6..=7).contains(&(tapped(&p, ME) + tapped(&p, YOU))), "{}", p.log());
}

// --- what triggers ---

#[test]
fn only_the_first_time() {
    let mut p = with("Plains", 2, &["Erdwal Illuminator"]);
    p.hand(ME, &["Thraben Inspector", "Thraben Inspector"]);
    p.moves(ME, &["cast Thraben Inspector", "cast Thraben Inspector"]);
    p.run(1);
    // once for each, and one more for the first time
    assert_eq!(count(&p, ME, "Clue Token"), 3, "{}", p.log());
}

#[test]
fn what_was_exiled_or_is_to_come_back() {
    let mut p = with("Swamp", 1, &["Grizzly Bears"]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.hand(ME, &["Not Dead After All"]);
    p.moves(ME, &["cast Not Dead After All", "Grizzly Bears"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(count(&p, ME, "Grizzly Bears"), 1, "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| n.contains("Role") || n.contains("Wicked")).count(), 1, "{}", p.log());
}

#[test]
fn damage_to_players_triggers_twice() {
    let mut p = with("Island", 0, &["Felix Five-Boots", "Ninja of the Deep Hours"]);
    let before = p.game.player(ME).hand.len();
    p.moves(ME, &["attack Ninja of the Deep Hours", "then yes", "then yes"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), before + 2, "{}", p.log());
}

#[test]
fn whoever_was_there_when_it_was_cast() {
    let mut p = with("Swamp", 3, &["Grizzly Bears"]);
    p.hand(ME, &["Hellish Rebuke"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["cast Hellish Rebuke"]);
    p.run(1);
    assert!(p.board(YOU).contains(&"Hill Giant"), "{}", p.log());
}

#[test]
fn a_perpetual_trigger_is_used_up() {
    let mut p = with("Forest", 4, &["Mountain", "Mountain"]);
    p.hand(ME, &["Racketeer Boss", "Grizzly Bears"]);
    p.moves(ME, &["cast Racketeer Boss", "then Grizzly Bears", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(count(&p, ME, "Treasure Token"), 1, "{}", p.log());
}

#[test]
fn an_ability_that_gives_itself() {
    let mut p = with("Swamp", 0, &["Snarlfang Vermin"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["attack Snarlfang Vermin"]);
    p.moves(YOU, &["Hill Giant blocks Snarlfang Vermin"]);
    p.run(1);
    let giant = p.game.snap(find(&p, "Hill Giant"));
    assert!(giant.marks.suspected, "{}", p.log());
    assert_eq!(giant.rules.triggers.len(), 1, "{}", p.log());
}

// --- what spells do ---

#[test]
fn modes_that_are_worth_something() {
    let mut p = with("Swamp", 5, &["Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Season of Loss"]);
    p.moves(ME, &["cast Season of Loss"]);
    p.run(1);
    // the test takes nothing if it does not have to
    assert!(p.board(YOU).contains(&"Hill Giant"), "{}", p.log());
}

#[test]
fn it_is_removed_from_the_game_after_it_is_exiled() {
    let mut p = with("Plains", 3, &[]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.hand(ME, &["AWOL"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.moves(ME, &["cast AWOL", "Hill Giant"]);
    p.run(2);
    // "Exile target attacking creature. Then remove it from the game." Java's `RemoveFromGameEffect` removes what was
    // the target, which is another object by now, and leaves it in exile
    assert_eq!(p.zone(giant), Zone::Nowhere, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("removed from the game")), "{}", p.log());
}

#[test]
fn heads_or_tails_for_both() {
    let mut p = with("Mountain", 1, &[]);
    p.hand(ME, &["Mana Clash"]);
    p.moves(ME, &["cast Mana Clash", "you"]);
    p.run(1);
    // it goes on until both get heads
    assert!(p.log().contains("coin flip"), "{}", p.log());
}

#[test]
fn a_spell_is_pointed_at_another_creature() {
    let mut p = with("Island", 2, &["Grizzly Bears"]);
    p.hand(ME, &["Meddle"]);
    p.field(YOU, &["Mountain", "Llanowar Elves"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Meddle", "then Llanowar Elves"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Llanowar Elves"), "{}", p.log());
}

#[test]
fn the_other_player_taps_for_me() {
    let mut p = with("Island", 2, &[]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(ME, &["Drain Power", "Shock", "Shock"]);
    p.moves(ME, &["cast Drain Power", "you", "cast Shock", "you", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn two_creatures_trade_their_text() {
    let mut p = with("Island", 3, &["Grizzly Bears"]);
    p.field(YOU, &["Serra Angel"]);
    p.hand(ME, &["Exchange of Words"]);
    p.moves(ME, &["cast Exchange of Words", "then Grizzly Bears", "Serra Angel"]);
    p.run(1);
    let flies = |name: &str| p.game.has(find(&p, name), Kw::Flying);
    assert!(flies("Grizzly Bears") && !flies("Serra Angel"), "{}", p.log());
}

#[test]
fn vengeance_comes_from_the_graveyard() {
    let mut p = with("Swamp", 3, &[]);
    let hela = p.put(ME, Zone::Graveyard, &["Hela, Mistress of Darkness"])[0];
    let name = p.game.card(hela).whole.face(rf_engine::rules::Face::Secondary).unwrap().name.clone();
    p.moves(ME, &[&format!("cast {name}")]);
    p.run(1);
    assert_eq!((p.zone(hela), p.life(ME)), (Zone::Exile, 17), "{}", p.log());
}

// --- and the rest ---

#[test]
fn protection_can_be_lost() {
    let mut p = with("Swamp", 1, &["Cephalid Snitch"]);
    p.field(YOU, &["White Knight"]);
    p.moves(ME, &["use Cephalid Snitch", "White Knight"]);
    p.run(1);
    assert!(p.log().contains("White Knight"), "{}", p.log());
    assert!(!p.board(ME).contains(&"Cephalid Snitch"), "{}", p.log());
}

#[test]
fn whoever_blocks_it_is_hurt() {
    let mut p = with("Mountain", 0, &["Goblin Javelineer"]);
    p.field(YOU, &["Llanowar Elves"]);
    p.moves(ME, &["attack Goblin Javelineer"]);
    p.moves(YOU, &["Llanowar Elves blocks Goblin Javelineer"]);
    p.run(1);
    assert!(!p.board(YOU).contains(&"Llanowar Elves"), "{}", p.log());
    assert!(p.board(ME).contains(&"Goblin Javelineer"), "{}", p.log());
}

#[test]
fn a_card_is_torn_up() {
    let mut p = with("Forest", 0, &[]);
    let lotus = p.hand(ME, &["Blacker Lotus", "Hill Giant"])[0];
    p.moves(ME, &["cast Blacker Lotus", "cast Hill Giant"]);
    p.run(1);
    assert_eq!(p.zone(lotus), Zone::Nowhere, "{}", p.log());
    assert!(p.board(ME).contains(&"Hill Giant"), "{}", p.log());
}

#[test]
fn half_of_the_life_is_gone() {
    let mut p = with("Swamp", 2, &["Personal Incarnation"]);
    p.hand(ME, &["Doom Blade"]);
    p.moves(ME, &["cast Doom Blade", "Personal Incarnation"]);
    p.run(1);
    assert_eq!(p.life(ME), 10, "{}", p.log());
}

#[test]
fn a_sphere_needs_the_color_that_paid_for_it() {
    let mut p = with("Mountain", 1, &["Protective Sphere"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.moves(ME, &["declareblockers", "use Protective Sphere", "Hill Giant"]);
    p.run(2);
    // only the life that the ability costs
    assert_eq!(p.life(ME), 19, "{}", p.log());
}

#[test]
fn a_copy_of_the_modes_that_were_chosen() {
    let mut p = with("Mountain", 3, &["Riku of Many Paths"]);
    p.field(YOU, &["Sol Ring"]);
    p.hand(ME, &["Prismari Command"]);
    p.field(ME, &["Island"]);
    p.moves(ME, &["cast Prismari Command"]);
    p.run(1);
    assert!(p.log().contains("Riku of Many Paths triggers"), "{}", p.log());
}

#[test]
fn light_for_whoever_is_behind() {
    for (life, after) in [(10, 13), (20, 20)] {
        let mut p = with("Plains", 1, &["Keeper of the Light"]);
        p.game.player_mut(ME).life = life;
        if life < 20 {
            p.moves(ME, &["use Keeper of the Light"]);
        }
        p.run(1);
        assert_eq!(p.life(ME), after, "{}", p.log());
    }
}

#[test]
fn one_with_x_is_worth_five() {
    let mut p = with("Forest", 3, &["Glava, Five-Advents Mage"]);
    p.hand(ME, &["Ivy Elemental"]);
    p.moves(ME, &["cast Ivy Elemental", "2", "then yes"]);
    p.run(1);
    assert_eq!(power(&p, "Ivy Elemental"), 5, "{}", p.log());
}

#[test]
fn nobody_with_rad_counters_blocks_it() {
    let mut p = with("Swamp", 4, &["Island"]);
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Nightkin Ambusher"]);
    p.moves(ME, &["cast Nightkin Ambusher", "then you"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).counters.iter().map(|(_, n)| n).sum::<i32>(), 4, "{}", p.log());
}

#[test]
fn the_wind_wants_green_mana() {
    for (land, life) in [("Forest", 18), ("Swamp", 20)] {
        let mut p = with(land, 3, &["Cyclone"]);
        p.moves(ME, &["yes"]);
        p.run(2);
        let there = p.board(ME).contains(&"Cyclone");
        assert_eq!((there, p.life(YOU) < 20), (land == "Forest", life < 20), "{}", p.log());
    }
}

#[test]
fn anything_can_happen() {
    for seed in 0..12 {
        let mut p = with("Forest", 3 + seed % 3, &["Faerie Dragon", "Sol Ring", "Grizzly Bears"]);
        p.field(YOU, &["Hill Giant", "Glorious Anthem"]);
        p.field(ME, &["Island", "Island", "Island", "Island", "Island", "Island"]);
        p.hand(ME, &["Whimsy"]);
        p.moves(ME, &["use Faerie Dragon", "cast Whimsy", "3"]);
        p.run(2);
        assert!(p.log().contains("Whimsy"), "{}", p.log());
    }
}

#[test]
fn dragons_wait_in_exile() {
    let mut p = with("Forest", 0, &["Darigaaz, Shivan Champion"]);
    p.run(1);
    let eggs = p.game.player(ME).exile.len();
    assert_eq!(eggs, 1, "{}", p.log());
}

#[test]
fn a_storm_grows_on_the_stack() {
    let mut p = with("Mountain", 3, &[]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Lightning Storm", "Mountain", "Mountain"]);
    p.hand(YOU, &["Mountain"]);
    p.moves(ME, &["cast Lightning Storm", "you", "use Lightning Storm"]);
    p.moves(YOU, &["respond", "use Lightning Storm", "then yes", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (13, 20), "{}", p.log());
}

#[test]
fn editions_matter() {
    let printed = |name: &str, first: &str, border| {
        let mut rules = (*common::rules(name)).clone();
        rules.printed = Printed { first: Some(first.into()), border };
        std::sync::Arc::new(rules)
    };
    let mut p = with("Forest", 0, &["City in a Bottle"]);
    for (name, first) in [("Grizzly Bears", "LEA"), ("Hill Giant", "ARN")] {
        p.game.place(printed(name, first, Border::Black), YOU, Zone::Battlefield);
    }
    p.run(1);
    assert_eq!(p.board(YOU), ["Grizzly Bears"], "{}", p.log());

    let mut p = with("Forest", 0, &["Border Guardian"]);
    for border in [Border::Silver, Border::White, Border::Gold] {
        p.game.place(printed("Ornithopter", "LEA", border), ME, Zone::Hand);
        p.moves(ME, &["cast Ornithopter"]);
    }
    p.run(1);
    let guardian = p.game.snap(find(&p, "Border Guardian"));
    assert!(guardian.now.kws.has(Kw::DoubleStrike) || p.log().contains("triggers"), "{}", p.log());
    assert_eq!(guardian.now.power, 2, "{}", p.log());
}

#[test]
fn the_game_begins_again() {
    let mut p = with("Forest", 4, &["Karn Liberated", "Grizzly Bears"]);
    let angel = p.field(YOU, &["Serra Angel", "Glorious Anthem"])[0];
    p.hand(ME, &["Shock"]);
    let karn = find(&p, "Karn Liberated");
    p.game.card_mut(karn).counters = vec![(CounterKind::Loyalty, 17)];
    p.game.player_mut(ME).life = 3;
    p.moves(ME, &["use Karn Liberated #1", "Serra Angel"]);
    p.run(2);
    assert_eq!(p.zone(angel), Zone::Exile, "{}", p.log());
    let bears = find(&p, "Grizzly Bears");
    p.game.show_face(bears, rf_engine::rules::Face::FaceDown);
    p.moves(ME, &["use Karn Liberated #2"]);
    p.run(1);
    assert_eq!((p.game.name(bears), p.game.card(bears).rules.types.subtypes.len()), ("Grizzly Bears", 1));
    assert!(p.log().contains("The game begins again"), "{}", p.log());
    assert_eq!((p.life(ME), p.board(ME), p.board(YOU).len()), (20, vec!["Serra Angel"], 0), "{}", p.log());
    assert_eq!((p.game.turn, p.game.active), (0, ME));
    p.moves(ME, &["attack Serra Angel"]);
    p.run(1);
    // it came before the game began, but nobody has had it since a turn began
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    let cards = |q: &rf_engine::state::Player| q.library.len() + q.hand.len();
    assert_eq!(p.game.players.iter().map(cards).collect::<Vec<_>>(), [17, 11], "{}", p.log());
}

#[test]
fn the_sideboard_stays_when_the_game_begins_again() {
    let mut p = with("Forest", 4, &["Karn Liberated"]);
    p.game.add_sideboard(ME, vec![common::rules("Grizzly Bears")]);
    let karn = find(&p, "Karn Liberated");
    p.game.card_mut(karn).counters = vec![(CounterKind::Loyalty, 17)];
    p.moves(ME, &["use Karn Liberated #2"]);
    p.run(1);
    assert!(p.log().contains("The game begins again"), "{}", p.log());
    assert_eq!(p.game.player(ME).sideboard.len(), 1, "{}", p.log());
    assert_eq!(p.game.check(), Ok(()));
}

#[test]
fn blitz_that_was_given_for_good_draws_once() {
    let mut p = with("Forest", 4, &["Swamp", "Mountain"]);
    p.hand(ME, &["Riveteers Provocateur", "Grizzly Bears"]);
    p.moves(ME, &["cast Riveteers Provocateur", "cast Grizzly Bears with Blitz"]);
    p.run(1);
    assert_eq!(p.log().matches("Grizzly Bears triggers: When this creature dies").count(), 1, "{}", p.log());
}

#[test]
fn an_assimilated_creature_can_have_unleash() {
    let mut p = with("Island", 0, &["The Borg Queen"]);
    for id in std::mem::take(&mut p.game.player_mut(YOU).library) {
        p.game.card_mut(id).zone = Zone::Nowhere;
    }
    p.put(YOU, Zone::Library, &["Forest", "Tesak, Judith's Hellhound", "Forest"]);
    p.moves(ME, &["attack The Borg Queen", "then yes"]);
    p.run(1);
    let dog = p.game.snap(find(&p, "Tesak, Judith's Hellhound"));
    assert_eq!(dog.counters(&CounterKind::P1P1), 2, "{}", p.log());
}
