//! One card for each small piece that only a few cards need. What has to happen is read from Java.

#[allow(dead_code)]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Kw, Zone};
use forge_engine::state::CardId;

fn size(p: &Position, id: CardId) -> (i32, i32) {
    let now = &p.game.snap(id).now;
    (now.power, now.toughness)
}

fn counters(p: &Position, id: CardId, kind: &CounterKind) -> i32 {
    p.game.snap(id).counters(kind)
}

fn energy(p: &Position) -> i32 {
    let energy = CounterKind::Named("ENERGY".into());
    p.game.player(ME).counters.iter().filter(|(k, _)| *k == energy).map(|(_, n)| n).sum()
}

/// Puts these on top of a library, the first one on top.
fn on_top(p: &mut Position, who: forge_engine::PlayerId, names: &[&str]) -> Vec<CardId> {
    let ids = p.put(who, Zone::Library, names);
    let library = &mut p.game.player_mut(who).library;
    library.retain(|id| !ids.contains(id));
    library.splice(0..0, ids.iter().copied());
    ids
}

fn named(p: &Position, name: &str) -> usize {
    p.board(ME).iter().filter(|n| **n == name).count()
}

// --- whole zones ---

#[test]
fn a_perpetual_change_reaches_every_zone() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 4]);
    let [there, held] = [Zone::Library, Zone::Hand].map(|z| p.put(ME, z, &["Ornithopter"])[0]);
    p.hand(ME, &["Network Marauder"]);
    p.moves(ME, &["cast Network Marauder"]);
    p.run(1);
    assert_eq!((size(&p, there), size(&p, held)), ((1, 3), (1, 3)), "{}", p.log());
}

#[test]
fn attacks_on_you_count_once_they_are_declared() {
    for attackers in [1, 2] {
        let mut p = Position::new();
        p.field(ME, &["Tomik, Wielder of Law"]);
        p.field(YOU, &["Craw Wurm", "Craw Wurm"]);
        p.moves(YOU, &["attack Craw Wurm", "attack Craw Wurm"][..attackers]);
        p.run(2);
        assert_eq!(p.life(YOU), if attackers == 2 { 17 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn whoever_exiled_the_most_expensive_card_gets_a_turn() {
    let mut p = Position::new();
    p.field(ME, &["Timesifter"]);
    let mine = on_top(&mut p, ME, &["Craw Wurm"])[0];
    p.run(1);
    assert_eq!(p.zone(mine), Zone::Exile, "{}", p.log());
    assert_eq!(p.game.extra_turns.len(), 1, "{}", p.log());
}

#[test]
fn the_first_spell_of_each_turn_is_free_for_whoever_has_the_turn() {
    let mut p = Position::new();
    p.field(ME, &["Weftwalking"]);
    let [first, second] = [0, 1].map(|_| p.hand(ME, &["Craw Wurm"])[0]);
    let other = p.hand(YOU, &["Craw Wurm"])[0];
    p.moves(ME, &["cast Craw Wurm"]);
    p.moves(YOU, &["cast Craw Wurm"]);
    p.run(2);
    let there = [first, second].iter().filter(|id| p.zone(**id) == Zone::Battlefield).count();
    assert_eq!((there, p.zone(other)), (1, Zone::Battlefield), "{}", p.log());
}

// --- what is drawn ---

#[test]
fn the_first_card_drawn_in_a_turn_is_revealed() {
    let mut p = Position::new();
    p.field(ME, &["Rowen"]);
    let before = p.game.player(ME).hand.len();
    p.run(3);
    // none in the very first turn. Then the Forest shows itself and draws another one.
    assert_eq!(p.game.player(ME).hand.len() - before, 2, "{}", p.log());
}

// --- counters on players ---

#[test]
fn energy_is_doubled_or_one_more() {
    // used once each: doubled twice. With the other one, whichever comes first decides between three and four.
    for (other, allowed) in [("Aether Refinery", vec![8]), ("Izzet Generatorium", vec![3, 4])] {
        let mut p = Position::new();
        p.field(ME, &["Aether Refinery", other]);
        p.moves(ME, &["use Aether Refinery", "use Aether Refinery"][..if allowed.len() == 1 { 2 } else { 1 }]);
        p.run(1);
        assert!(allowed.contains(&energy(&p)), "{} {}", energy(&p), p.log());
    }
}

#[test]
fn radiation_is_given_once_and_then_proliferates() {
    let mut p = Position::new();
    p.field(ME, &["Vexing Radgull"]);
    p.moves(ME, &["attack Vexing Radgull"]);
    p.run(1);
    let rads = |p: &Position| p.game.player(YOU).counters.iter().map(|(_, n)| *n).sum::<i32>();
    assert_eq!(rads(&p), 2, "{}", p.log());
}

#[test]
fn rads_on_players_are_counted() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 8]);
    p.hand(ME, &["Vault 12: The Necropolis"]);
    p.moves(ME, &["cast Vault 12: The Necropolis"]);
    p.run(3);
    // three for each player, less what they lost in their first main phase
    let rads = [ME, YOU].map(|w| p.game.player(w).counters.iter().map(|(_, n)| *n).sum::<i32>());
    let tokens = named(&p, "b_2_2_zombie_mutant") as i32;
    assert!(tokens > 0 && tokens >= rads.iter().sum::<i32>(), "{rads:?} {tokens} {}", p.log());
}

#[test]
fn nobody_gets_counters_with_solemnity() {
    let mut p = Position::new();
    p.field(ME, &["Solemnity", "Aether Refinery"]);
    p.moves(ME, &["use Aether Refinery"]);
    p.run(1);
    assert_eq!(energy(&p), 0, "{}", p.log());
}

// --- counters on permanents ---

#[test]
fn counters_depend_on_who_puts_them() {
    let mut p = Position::new();
    p.field(ME, &["Vorinclex, Monstrous Raider", "Forest"]);
    p.field(YOU, &["Forest"]);
    let [mine, yours] = [ME, YOU].map(|who| p.field(who, &["Grizzly Bears"])[0]);
    p.hand(ME, &["Battlegrowth"]);
    p.hand(YOU, &["Battlegrowth"]);
    p.moves(ME, &["cast Battlegrowth", "Grizzly Bears"]);
    p.moves(YOU, &["cast Battlegrowth", "Grizzly Bears"]);
    p.run(2);
    let on = |id| counters(&p, id, &CounterKind::P1P1);
    assert_eq!((on(mine), on(yours)), (2, 0), "{}", p.log());
}

#[test]
fn one_more_counter_of_each_kind_on_what_is_yours() {
    let mut p = Position::new();
    p.field(ME, &["Doc Samson, Super Psychiatrist", "Forest"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Battlegrowth"]);
    p.moves(ME, &["cast Battlegrowth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(counters(&p, bears, &CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn modular_gives_one_more_counter() {
    let mut p = Position::new();
    for id in p.field(ME, &["Zabaz, the Glimmerwasp"; 2]) {
        p.game.card_mut(id).counters.push((CounterKind::P1P1, 1));
    }
    let thopter = p.field(ME, &["Ornithopter"])[0];
    // the legend rule: the second one stays
    p.moves(ME, &["then Zabaz, the Glimmerwasp", "then Ornithopter", "then yes"]);
    p.run(1);
    assert_eq!(counters(&p, thopter, &CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn only_the_first_counters_of_a_turn_set_it_off() {
    let mut p = Position::new();
    p.field(ME, &["Stalwart Successor", "Forest", "Forest"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Battlegrowth", "Battlegrowth"]);
    p.moves(ME, &["cast Battlegrowth", "Grizzly Bears", "main2", "cast Battlegrowth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(counters(&p, bears, &CounterKind::P1P1), 3, "{}", p.log());
}

// --- moving cards ---

#[test]
fn one_card_with_the_name_of_each_creature() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 6]);
    p.field(ME, &["Grizzly Bears", "Craw Wurm", "Craw Wurm"]);
    p.put(ME, Zone::Library, &["Grizzly Bears", "Craw Wurm", "Craw Wurm", "Serra Angel"]);
    p.hand(ME, &["Doubling Chant"]);
    p.moves(ME, &["cast Doubling Chant", "then Grizzly Bears", "then Craw Wurm", "then Craw Wurm"]);
    p.run(1);
    assert_eq!((named(&p, "Grizzly Bears"), named(&p, "Craw Wurm")), (2, 4), "{}", p.log());
}

#[test]
fn what_something_foretells_costs_two_less_later() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Island", "Island", "Forest"]);
    p.hand(ME, &["Ethereal Valkyrie", "Grizzly Bears"]);
    p.moves(ME, &["cast Ethereal Valkyrie", "then Grizzly Bears"]);
    p.run(1);
    let bears = p.game.player(ME).exile.clone();
    assert_eq!(bears.len(), 1, "{}", p.log());
    p.moves(ME, &["cast Grizzly Bears with Foretold"]);
    p.run(2);
    assert_eq!(p.zone(bears[0]), Zone::Battlefield, "{}", p.log());
}

#[test]
fn what_came_from_the_catacombs_is_exiled_when_it_leaves() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 7]);
    let angel = p.put(YOU, Zone::Graveyard, &["Serra Angel"])[0];
    p.hand(ME, &["From the Catacombs", "Murder"]);
    p.moves(ME, &["cast From the Catacombs", "Serra Angel"]);
    p.run(1);
    assert_eq!(p.game.card(angel).controller, ME, "{}", p.log());
    p.moves(ME, &["cast Murder", "Serra Angel"]);
    p.run(2);
    assert_eq!(p.zone(angel), Zone::Exile, "{}", p.log());
}

#[test]
fn an_equipment_is_attached_once_it_is_there() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    p.field(ME, &["Stonehewer Giant"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.put(ME, Zone::Library, &["Bonesplitter"]);
    p.moves(ME, &["use Stonehewer Giant", "then Bonesplitter", "then Grizzly Bears"]);
    p.run(1);
    assert_eq!(size(&p, bears), (4, 2), "{}", p.log());
}

#[test]
fn without_an_origin_a_target_is_moved_from_wherever_it_is() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 3]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Venser's Diffusion"]);
    p.moves(ME, &["cast Venser's Diffusion", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Hand, "{}", p.log());
}

#[test]
fn a_target_and_the_top_card_are_exiled_for_their_owners() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Mountain"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(YOU, &["Forest", "Forest"]);
    p.hand(ME, &["Suspend Aggression"]);
    p.moves(ME, &["cast Suspend Aggression", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.player(ME).exile.len()), (Zone::Exile, 1), "{}", p.log());
    assert_eq!(p.game.card(bears).owner, YOU);
}

#[test]
fn what_is_put_there_attacks_the_same_player() {
    let mut p = Position::new();
    p.field(ME, &["Kaalia of the Vast"]);
    let dragon = p.hand(ME, &["Shivan Dragon"])[0];
    p.moves(ME, &["attack Kaalia of the Vast", "then Shivan Dragon"]);
    p.run(1);
    assert_eq!((p.zone(dragon), p.life(YOU)), (Zone::Battlefield, 13), "{}", p.log());
}

#[test]
fn what_comes_back_has_counters_if_it_is_yours() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Plains", "Island", "Swamp", "Swamp", "Swamp"]);
    let [mine, yours] = [(ME, "Grizzly Bears"), (YOU, "Craw Wurm")].map(|(who, n)| p.field(who, &[n])[0]);
    p.hand(ME, &["Lagrella, the Magpie", "Murder"]);
    p.moves(ME, &["cast Lagrella, the Magpie", "then Grizzly Bears", "then Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(mine), p.zone(yours)), (Zone::Exile, Zone::Exile), "{}", p.log());
    p.moves(ME, &["cast Murder", "Lagrella, the Magpie"]);
    p.run(2);
    assert_eq!((p.zone(mine), p.zone(yours)), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
    let on = |id| counters(&p, id, &CounterKind::P1P1);
    assert_eq!((on(mine), on(yours)), (2, 0), "{}", p.log());
}

#[test]
fn two_lands_have_to_share_a_type() {
    let mut p = Position::new();
    p.field(ME, &["Myriad Landscape", "Plains", "Plains"]);
    on_top(&mut p, ME, &["Island"]);
    // the first wish is a Forest, so there is no Island to wish for after that
    p.moves(ME, &["use Myriad Landscape", "then Forest", "then Forest"]);
    p.run(1);
    assert_eq!((named(&p, "Forest"), named(&p, "Island")), (2, 0), "{}", p.log());
}

#[test]
fn it_has_the_size_and_the_types_of_what_it_exiled() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 6]);
    let bears = p.field(YOU, &["Serra Angel"])[0];
    let it = p.hand(ME, &["Duplicant"])[0];
    p.moves(ME, &["cast Duplicant", "then Serra Angel", "then yes"]);
    p.run(1);
    assert_eq!((p.zone(bears), size(&p, it)), (Zone::Exile, (4, 4)), "{}", p.log());
    assert!(p.game.card(it).rules.types.has_subtype("Angel"), "{}", p.log());
}

#[test]
fn either_of_two_numbers_will_do() {
    for (x, tokens, drawn) in [(1, 0, 1), (2, 0, 0), (3, 1, 0), (4, 1, 1)] {
        let mut p = Position::new();
        p.field(ME, &["Island"; 5][..x + 1]);
        p.hand(ME, &["Multiple Choice"]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Multiple Choice", &format!("then {x}")]);
        p.run(1);
        let now = before - p.game.player(ME).library.len();
        assert_eq!((named(&p, "ur_4_4_elemental"), now), (tokens, drawn), "{x} {}", p.log());
    }
}

// --- what triggers ---

#[test]
fn a_land_that_was_not_played_sets_it_off() {
    let mut p = Position::new();
    p.field(ME, &["Deep Gnome Terramancer"]);
    p.put(ME, Zone::Library, &["Plains"]);
    p.field(YOU, &["Evolving Wilds"]);
    p.hand(YOU, &["Forest"]);
    p.moves(YOU, &["play Forest", "use Evolving Wilds", "then Forest"]);
    p.moves(ME, &["then yes", "then Plains"]);
    p.run(2);
    assert_eq!(named(&p, "Plains"), 1, "{}", p.log());
    assert_eq!(p.log().matches("Deep Gnome Terramancer triggers").count(), 1, "{}", p.log());
}

#[test]
fn only_what_your_abilities_exile_counts() {
    for (who, n) in [(ME, 1), (YOU, 0)] {
        let mut p = Position::new();
        let hero = p.field(ME, &["Hero of Bretagard"])[0];
        p.field(who, &["Plains"]);
        p.field(YOU, &["Grizzly Bears"]);
        p.hand(who, &["Swords to Plowshares"]);
        p.moves(who, &["cast Swords to Plowshares", "Grizzly Bears"]);
        p.run(2);
        assert_eq!(counters(&p, hero, &CounterKind::P1P1), n, "{}", p.log());
    }
}

#[test]
fn adamant_of_any_color_draws() {
    for (lands, n) in [(["Plains", "Plains", "Plains"], 1), (["Plains", "Plains", "Forest"], 0)] {
        let mut p = Position::new();
        p.field(ME, &lands);
        p.hand(ME, &["Clockwork Servant"]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Clockwork Servant"]);
        p.run(1);
        assert_eq!(before - p.game.player(ME).library.len(), n, "{}", p.log());
    }
}

#[test]
fn it_does_not_trigger_on_what_it_does_itself() {
    let mut p = Position::new();
    p.field(ME, &["Kodama of the East Tree", "Forest", "Forest"]);
    p.hand(ME, &["Grizzly Bears", "Glory Seeker", "Glory Seeker"]);
    p.moves(ME, &["cast Grizzly Bears", "then Glory Seeker"]);
    p.run(1);
    assert_eq!(named(&p, "Glory Seeker"), 1, "{}", p.log());
}

#[test]
fn a_boon_can_last_for_a_number_of_times() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 9]);
    p.field(ME, &["Forest"]);
    p.hand(ME, &["Merfolk Tunnel-Guide"]);
    p.hand(ME, &["Merfolk of the Pearl Trident"; 4]);
    let trident = ["cast Merfolk of the Pearl Trident"; 4];
    p.moves(ME, &["cast Merfolk Tunnel-Guide"]);
    p.moves(ME, &trident);
    p.run(1);
    assert_eq!(p.log().matches("Boon triggers").count(), 3, "{}", p.log());
}

#[test]
fn a_land_that_an_opponent_destroys_comes_back() {
    let mut p = Position::new();
    p.field(ME, &["Sacred Ground"]);
    let land = p.field(ME, &["Plains"])[0];
    p.field(YOU, &["Mountain"; 3]);
    p.hand(YOU, &["Stone Rain"]);
    p.moves(YOU, &["cast Stone Rain", "Plains"]);
    p.run(2);
    assert_eq!(p.zone(land), Zone::Battlefield, "{}", p.log());
}

#[test]
fn only_the_first_lands_in_a_turn_make_an_insect() {
    let mut p = Position::new();
    p.field(ME, &["Crawling Sensation", "Millstone", "Plains", "Plains"]);
    p.moves(ME, &["then yes", "use Millstone", "me"]);
    p.run(1);
    assert_eq!(named(&p, "g_1_1_insect"), 1, "{}", p.log());
}

#[test]
fn milled_creatures_make_one_horror() {
    let mut p = Position::new();
    p.field(ME, &["Zellix, Sanity Flayer", "Plains"]);
    on_top(&mut p, YOU, &["Grizzly Bears", "Grizzly Bears", "Forest"]);
    p.moves(ME, &["use Zellix, Sanity Flayer", "you"]);
    p.run(1);
    assert_eq!(named(&p, "b_1_1_horror"), 1, "{}", p.log());
}

#[test]
fn what_an_opponent_makes_you_discard_comes_back() {
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    p.field(YOU, &["Swamp"; 3]);
    let held = p.hand(ME, &["Craw Wurm", "Serra Angel"]);
    p.hand(ME, &["Pure Intentions"]);
    p.hand(YOU, &["Mind Rot"]);
    p.moves(YOU, &["cast Mind Rot", "me"]);
    p.moves(ME, &["respond", "cast Pure Intentions"]);
    p.run(2);
    assert!(held.iter().all(|id| p.zone(*id) == Zone::Hand), "{}", p.log());
}

#[test]
fn only_the_first_discard_of_a_turn_draws() {
    let mut p = Position::new();
    p.field(ME, &["Rielle, the Everwise"]);
    p.field(YOU, &["Swamp"; 6]);
    p.hand(ME, &["Craw Wurm"; 6]);
    p.hand(YOU, &["Mind Rot", "Mind Rot"]);
    let before = p.game.player(ME).library.len();
    p.moves(YOU, &["cast Mind Rot", "me", "main2", "cast Mind Rot", "me"]);
    p.run(2);
    assert_eq!(before - p.game.player(ME).library.len(), 2, "{}", p.log());
}

#[test]
fn prevented_damage_becomes_life_until_the_spell_moves() {
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Hallow"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Hallow", "Shock"]);
    p.run(2);
    assert_eq!(p.life(ME), 22, "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty(), "{}", p.log());
}

#[test]
fn it_has_flying_only_as_long_as_it_has_enough_counters() {
    let mut p = Position::new();
    let hero = p.field(ME, &["Hero of Bretagard"])[0];
    p.game.card_mut(hero).counters.push((CounterKind::P1P1, 5));
    p.run(1);
    assert!(p.game.snap(hero).now.kws.has(Kw::Flying), "{}", p.log());
}

// --- which counters, and on what ---

fn kw(p: &Position, id: CardId, k: Kw) -> i32 {
    counters(p, id, &CounterKind::Keyword(k))
}

/// Puts counters on something before the game goes on.
fn with(p: &mut Position, id: CardId, kinds: &[(CounterKind, i32)]) {
    p.game.card_mut(id).counters.extend(kinds.iter().cloned());
}

#[test]
fn it_enters_with_a_counter_of_each_kind_that_the_source_has() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    let blue = p.field(ME, &["Blue, Loyal Raptor"])[0];
    with(&mut p, blue, &[(CounterKind::P1P1, 2), (CounterKind::Keyword(Kw::Flying), 1)]);
    let other = p.hand(ME, &["Frenzied Raptor"])[0];
    p.moves(ME, &["cast Frenzied Raptor"]);
    p.run(1);
    assert_eq!((counters(&p, other, &CounterKind::P1P1), kw(&p, other, Kw::Flying)), (1, 1), "{}", p.log());
}

#[test]
fn a_copy_enters_with_the_counters_of_what_it_copies() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 6]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    with(&mut p, bears, &[(CounterKind::P1P1, 2)]);
    let it = p.hand(ME, &["Dominion Saboteur"])[0];
    p.moves(ME, &["cast Dominion Saboteur", "then yes"]);
    p.run(1);
    assert_eq!((size(&p, it), counters(&p, it, &CounterKind::P1P1)), ((4, 4), 2), "{}", p.log());
}

#[test]
fn counters_are_taken_off_again_in_the_cleanup_step() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 5]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Bounty of the Hunt"]);
    p.moves(ME, &["cast Bounty of the Hunt", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), counters(&p, bears, &CounterKind::P1P1)), (15, 0), "{}", p.log());
}

#[test]
fn it_has_a_counter_for_each_keyword_of_what_was_discarded() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Forest", "Forest", "Island", "Island"]);
    let it = p.hand(ME, &["Indominus Rex, Alpha"])[0];
    p.hand(ME, &["Serra Angel", "Grizzly Bears"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["cast Indominus Rex, Alpha", "then Serra Angel", "then Grizzly Bears"]);
    p.run(1);
    assert_eq!((kw(&p, it, Kw::Flying), kw(&p, it, Kw::Vigilance), kw(&p, it, Kw::Reach)), (1, 1, 0), "{}", p.log());
    assert_eq!(before - p.game.player(ME).library.len(), 2, "{}", p.log());
}

#[test]
fn keywords_in_the_graveyard_become_counters_and_are_counted() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Plains", "Forest", "Forest"]);
    p.put(ME, Zone::Graveyard, &["Serra Angel"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let it = p.hand(ME, &["Kathril, Aspect Warper"])[0];
    p.moves(ME, &["cast Kathril, Aspect Warper", "then Grizzly Bears", "then Grizzly Bears"]);
    p.run(1);
    assert_eq!((kw(&p, bears, Kw::Flying), kw(&p, bears, Kw::Vigilance)), (1, 1), "{}", p.log());
    assert_eq!(counters(&p, it, &CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn a_copy_of_a_creature_has_a_counter_more() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 4]);
    p.field(ME, &["Grizzly Bears"]);
    let it = p.hand(ME, &["Spark Double"])[0];
    p.moves(ME, &["cast Spark Double", "then yes"]);
    p.run(1);
    assert_eq!((size(&p, it), counters(&p, it, &CounterKind::Loyalty)), ((3, 3), 0), "{}", p.log());
}

#[test]
fn a_keyword_line_can_name_several_kinds() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Island", "Forest"]);
    let it = p.hand(ME, &["Agent's Toolkit"])[0];
    p.moves(ME, &["cast Agent's Toolkit"]);
    p.run(1);
    let each = [CounterKind::P1P1, CounterKind::Keyword(Kw::Flying), CounterKind::Keyword(Kw::Deathtouch)];
    assert!(each.iter().all(|k| counters(&p, it, k) == 1), "{}", p.log());
    assert_eq!(p.game.snap(it).counters.len(), 4, "{}", p.log());
}

#[test]
fn text_that_is_no_condition_does_not_matter() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 3]);
    let it = p.hand(ME, &["Sautekh Immortal"])[0];
    p.moves(ME, &["cast Sautekh Immortal"]);
    p.run(1);
    assert_eq!(p.zone(it), Zone::Battlefield, "{}", p.log());
}

#[test]
fn whoever_takes_the_counters_is_goaded() {
    let mut p = Position::new();
    p.field(ME, &["Agitator Ant"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(YOU, &["then Grizzly Bears"]);
    p.run(1);
    assert_eq!(counters(&p, bears, &CounterKind::P1P1), 2, "{}", p.log());
    assert!(p.game.card(bears).now.goaded_by != 0, "{}", p.log());
}

#[test]
fn a_kind_goes_from_one_thing_to_the_target_only_if_it_is_new_there() {
    for (has, n) in [(false, 1), (true, 1)] {
        let mut p = Position::new();
        p.field(ME, &["Aven Courier"]);
        let [from, to] = ["Craw Wurm", "Grizzly Bears"].map(|n| p.field(ME, &[n])[0]);
        with(&mut p, from, &[(CounterKind::P1P1, 3)]);
        if has {
            with(&mut p, to, &[(CounterKind::P1P1, 1)]);
        }
        p.moves(ME, &["attack Aven Courier", "Grizzly Bears", "then Craw Wurm"][..if has { 3 } else { 2 }]);
        p.run(1);
        assert_eq!(counters(&p, to, &CounterKind::P1P1), n, "{}", p.log());
    }
}

#[test]
fn each_kind_there_is_or_another_one_instead() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 6]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    with(&mut p, wurm, &[(CounterKind::Keyword(Kw::Flying), 1), (CounterKind::Keyword(Kw::Reach), 1)]);
    let it = p.hand(ME, &["Bribe Taker"])[0];
    p.moves(ME, &["cast Bribe Taker", "then Flying", "then P1P1"]);
    p.run(1);
    let got = (kw(&p, it, Kw::Flying), kw(&p, it, Kw::Reach), counters(&p, it, &CounterKind::P1P1));
    assert_eq!(got, (1, 0, 1), "{}", p.log());
}

#[test]
fn one_dragon_of_each_color_gets_a_counter() {
    let mut p = Position::new();
    let source = p.field(ME, &["Call the Spirit Dragons"])[0];
    let dragon = p.field(ME, &["Shivan Dragon"])[0];
    p.run(1);
    assert_eq!(counters(&p, dragon, &CounterKind::P1P1), 1, "{}", p.log());
    assert_eq!(p.game.card(source).chosen.colors, None);
}

#[test]
fn every_other_creature_gets_a_kind_that_one_has() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 3]);
    let [one, other] = ["Craw Wurm", "Grizzly Bears"].map(|n| p.field(ME, &[n])[0]);
    p.hand(ME, &["Contractual Safeguard"]);
    p.moves(ME, &["main2", "cast Contractual Safeguard", "then Craw Wurm"]);
    p.run(1);
    let all = |id| p.game.snap(id).counters.len();
    assert_eq!((all(one), all(other)), (1, 1), "{}", p.log());
}

#[test]
fn it_gets_a_kind_that_it_does_not_have() {
    let mut p = Position::new();
    let it = p.field(ME, &["Crystalline Giant"])[0];
    p.run(9);
    let all = p.game.snap(it).counters.clone();
    assert_eq!(all.len(), 5, "{all:?} {}", p.log());
    assert!(all.iter().all(|(_, n)| *n == 1), "{all:?}");
}

#[test]
fn each_kind_goes_on_one_of_the_tokens() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Island", "Island"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    with(&mut p, wurm, &[(CounterKind::Keyword(Kw::Flying), 2), (CounterKind::P1P1, 1)]);
    p.hand(ME, &["Exotic Pets"]);
    p.moves(ME, &["cast Exotic Pets"]);
    p.run(1);
    let tokens: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).copied().collect();
    let all: i32 = tokens.iter().flat_map(|id| p.game.snap(*id).counters.clone()).map(|(_, n)| n).sum();
    assert_eq!((tokens.len(), all), (2, 2), "{}", p.log());
}

#[test]
fn how_many_counters_there_were_decides_about_a_card() {
    for (creatures, drawn) in [(1, 0), (2, 1)] {
        let mut p = Position::new();
        p.field(ME, &["Guinan, Ancient Advisor"]);
        p.field(ME, &["Forest"; 5]);
        p.hand(ME, &["Grizzly Bears"; 2][..creatures]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Grizzly Bears"; 2][..creatures]);
        p.moves(ME, &["main2", "use Guinan, Ancient Advisor"]);
        p.run(1);
        assert_eq!(before - p.game.player(ME).library.len(), drawn, "{}", p.log());
    }
}

#[test]
fn the_kind_is_chosen_for_each_of_them() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 5]);
    p.hand(ME, &["Invoke the Ancients"]);
    p.moves(ME, &["cast Invoke the Ancients", "then Reach", "then Trample"]);
    p.run(1);
    let tokens: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).copied().collect();
    let has = |k| tokens.iter().map(|id| kw(&p, *id, k)).sum::<i32>();
    assert_eq!((has(Kw::Reach), has(Kw::Trample), has(Kw::Vigilance)), (1, 1, 0), "{}", p.log());
}

#[test]
fn a_random_number_of_targets_shares_the_counters() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 5]);
    let wurms = p.field(YOU, &["Craw Wurm"; 3]);
    p.hand(ME, &["Orcish Catapult"]);
    p.moves(ME, &["cast Orcish Catapult", "then 3"]);
    p.run(1);
    let all: Vec<i32> = wurms.iter().map(|id| p.game.snap(*id).now.toughness).collect();
    assert_eq!(all.iter().sum::<i32>(), 9, "{all:?} {}", p.log());
}

#[test]
fn counters_are_spread_among_creatures() {
    let mut p = Position::new();
    let from = p.field(ME, &["Forgotten Ancient"])[0];
    with(&mut p, from, &[(CounterKind::P1P1, 3)]);
    let [one, other] = ["Craw Wurm", "Grizzly Bears"].map(|n| p.field(ME, &[n])[0]);
    p.moves(ME, &["then yes", "then Craw Wurm", "then Grizzly Bears", "then 2", "then 1"]);
    p.run(1);
    let on = |id| counters(&p, id, &CounterKind::P1P1);
    assert_eq!((on(from), on(one) + on(other)), (0, 3), "{}", p.log());
}

#[test]
fn as_many_counters_as_were_moved_are_life() {
    let mut p = Position::new();
    p.field(ME, &["Black Panther, Wakandan King", "Forest", "Forest"]);
    let land = p.field(ME, &["Plains"])[0];
    with(&mut p, land, &[(CounterKind::P1P1, 2)]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Black Panther, Wakandan King", "Plains", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((counters(&p, bears, &CounterKind::P1P1), p.life(ME)), (2, 22), "{}", p.log());
}

#[test]
fn a_counter_is_moved_from_the_target_to_the_source() {
    let mut p = Position::new();
    let it = p.field(ME, &["Arcbound Fiend"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    with(&mut p, it, &[(CounterKind::P1P1, 1)]);
    with(&mut p, bears, &[(CounterKind::P1P1, 2)]);
    p.moves(ME, &["Grizzly Bears", "then yes"]);
    p.run(1);
    let on = |id| counters(&p, id, &CounterKind::P1P1);
    assert_eq!((on(it), on(bears)), (2, 1), "{}", p.log());
}

#[test]
fn only_kinds_that_are_not_there_yet_are_moved() {
    let mut p = Position::new();
    let it = p.field(ME, &["Goldberry, River-Daughter"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    with(&mut p, it, &[(CounterKind::P1P1, 1)]);
    with(&mut p, bears, &[(CounterKind::P1P1, 2), (CounterKind::Keyword(Kw::Flying), 2)]);
    p.moves(ME, &["use Goldberry, River-Daughter", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((counters(&p, it, &CounterKind::P1P1), kw(&p, it, Kw::Flying)), (1, 1), "{}", p.log());
    assert_eq!((counters(&p, bears, &CounterKind::P1P1), kw(&p, bears, Kw::Flying)), (2, 1), "{}", p.log());
}

// --- counts ---

#[test]
fn it_costs_less_if_the_spell_targets_something_big() {
    for (mine, countered) in [("Shivan Dragon", false), ("Craw Wurm", false), ("Siege Wurm", true)] {
        let mut p = Position::new();
        let target = p.field(ME, &[mine])[0];
        p.field(YOU, &["Swamp"; 3]);
        p.hand(ME, &["Not of This World"]);
        p.hand(YOU, &["Murder"]);
        p.moves(YOU, &["cast Murder", mine]);
        if countered {
            p.moves(ME, &["respond", "cast Not of This World", "Murder"]);
        }
        p.game.card_mut(target).counters.extend((mine == "Siege Wurm").then_some((CounterKind::P1P1, 2)));
        p.run(2);
        assert_eq!(p.zone(target) == Zone::Battlefield, countered, "{mine} {}", p.log());
    }
}

#[test]
fn there_is_a_token_for_each_toughness_of_what_it_emerged_from() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Adipose Offspring"]);
    p.moves(ME, &["cast Adipose Offspring with Emerge"]);
    p.run(1);
    assert_eq!(named(&p, "w_2_2_alien"), 4, "{}", p.log());
}

#[test]
fn whoever_crewed_it_is_looked_at() {
    for (pilot, drawn) in [("Grizzly Bears", 0), ("Nekrataal", 1)] {
        let mut p = Position::new();
        p.field(ME, &["Adrestia", pilot]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["use Adrestia", "attack Adrestia"]);
        p.run(1);
        assert_eq!(before - p.game.player(ME).library.len(), drawn, "{}", p.log());
    }
}

#[test]
fn mana_of_these_colors_in_the_upkeep_is_power() {
    for (land, power) in [("Swamp", 4), ("Forest", 3)] {
        let mut p = Position::new();
        p.field(ME, &[land]);
        let it = p.field(ME, &["Balduvian Fallen"])[0];
        p.moves(ME, &["then yes", "attack Balduvian Fallen"]);
        p.run(1);
        assert_eq!(p.life(YOU), 20 - power, "{} {}", p.game.snap(it).now.power, p.log());
    }
}

#[test]
fn bushido_of_others_is_added_up() {
    let mut p = Position::new();
    p.field(ME, &["Takeno, Samurai General"]);
    let fumiko = p.field(ME, &["Fumiko the Lowblood"])[0];
    p.field(ME, &["Craw Wurm"]);
    p.run(1);
    assert_eq!(size(&p, fumiko), (3, 2), "{}", p.log());
    let mut p = Position::new();
    p.field(ME, &["Takeno, Samurai General", "Fumiko the Lowblood", "Craw Wurm"]);
    p.moves(ME, &["attack Fumiko the Lowblood", "attack Craw Wurm"]);
    p.run(1);
    // her bushido is two while two creatures attack
    assert_eq!(p.life(YOU), 20 - 5 - 6, "{}", p.log());
}

#[test]
fn as_many_cards_as_the_chosen_creature_is_toxic() {
    for (poison, drawn) in [(2, 0), (3, 1)] {
        let mut p = Position::new();
        p.field(ME, &["Goliath Hatchery"]);
        p.put(ME, Zone::Battlefield, &["g_3_3_phyrexian_beast_toxic"]);
        p.game.player_mut(YOU).counters.push((CounterKind::Named("POISON".into()), poison));
        let before = p.game.player(ME).library.len();
        p.run(1);
        assert_eq!(before - p.game.player(ME).library.len(), drawn, "{}", p.log());
    }
}

#[test]
fn it_comes_back_with_one_counter_less() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 8]);
    p.hand(ME, &["Nine-Lives Familiar", "Murder"]);
    p.moves(ME, &["cast Nine-Lives Familiar", "main2", "cast Murder"]);
    p.run(1);
    let revival = CounterKind::Named("REVIVAL".into());
    let all: Vec<_> = p.game.battlefield.iter().map(|id| counters(&p, *id, &revival)).filter(|n| *n > 0).collect();
    assert_eq!(all, [7], "{}", p.log());
}

#[test]
fn excess_damage_becomes_energy() {
    let mut p = Position::new();
    p.field(ME, &["Overclocked Electromancer"]);
    p.field(YOU, &["Grizzly Bears"]);
    let it = p.game.battlefield[0];
    let damage = size(&p, it).0 * 2;
    p.moves(ME, &["attack Overclocked Electromancer"]);
    p.moves(YOU, &["Grizzly Bears blocks Overclocked Electromancer"]);
    p.run(1);
    assert_eq!(energy(&p), damage - 2, "{}", p.log());
}

#[test]
fn it_is_copied_as_often_as_something_was_sacrificed() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    p.field(ME, &["Grizzly Bears"; 2]);
    p.hand(ME, &["Plumb the Forbidden"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["cast Plumb the Forbidden", "then 2"]);
    p.run(1);
    assert_eq!((before - p.game.player(ME).library.len(), p.life(ME)), (3, 17), "{}", p.log());
}

#[test]
fn it_stays_tapped_for_two_untap_steps() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Telekinesis"]);
    p.moves(ME, &["cast Telekinesis", "Craw Wurm"]);
    for (turns, tapped) in [(2, true), (2, true), (2, false)] {
        p.run(turns);
        assert_eq!(p.game.card(wurm).tapped, tapped, "{}", p.log());
    }
}

#[test]
fn life_that_was_paid_can_be_paid_again_for_a_copy() {
    let mut p = Position::new();
    p.field(ME, &["Verrak, Warped Sengir", "Greed", "Swamp"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["use Greed", "then yes"]);
    p.run(1);
    assert_eq!((before - p.game.player(ME).library.len(), p.life(ME)), (2, 16), "{}", p.log());
}

#[test]
fn a_card_for_each_target_of_the_spell() {
    let mut p = Position::new();
    p.field(ME, &["Voracious Bibliophile", "Forest"]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Giant Growth"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["cast Giant Growth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(before - p.game.player(ME).library.len(), 1, "{}", p.log());
}

#[test]
fn colors_of_the_commander_are_life_in_such_a_game_only() {
    for commanders in [false, true] {
        let mut p = Position::new();
        if commanders {
            p.game.add_commanders(ME, vec![common::rules("Kathril, Aspect Warper")]);
        }
        p.field(ME, &["War Room", "Plains", "Plains", "Plains"]);
        if commanders {
            p.moves(ME, &["use War Room"]);
        }
        let before = p.game.player(ME).library.len();
        p.run(1);
        let drawn = before - p.game.player(ME).library.len();
        let expected = if commanders { (1, 37) } else { (0, 20) };
        assert_eq!((drawn, p.life(ME)), expected, "{}", p.log());
    }
}

#[test]
fn a_spell_that_was_not_countered_can_still_be_free_for_what_the_other_one_cost() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 4]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let opt = p.hand(ME, &["Opt"])[0];
    p.hand(ME, &["Press the Enemy", "Lava Axe"]);
    p.moves(ME, &["cast Press the Enemy", "then cast Opt"]);
    p.run(1);
    // the Axe costs five, which is more than two
    assert_eq!((p.zone(bears), p.zone(opt), p.life(YOU)), (Zone::Hand, Zone::Graveyard, 20), "{}", p.log());
}

#[test]
fn it_rolls_unless_it_comes_from_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.hand(ME, &["\"Name Sticker\" Goblin"]);
    p.moves(ME, &["cast \"Name Sticker\" Goblin"]);
    p.run(1);
    assert!(p.log().contains("rolls"), "{}", p.log());
}

// --- effects with one more condition or place ---

/// How many cards were drawn or taken from a library since then.
fn taken(p: &Position, who: forge_engine::PlayerId, before: usize) -> usize {
    before - p.game.player(who).library.len()
}

#[test]
fn a_chapter_can_have_a_cost() {
    for pays in [false, true] {
        let mut p = Position::new();
        p.field(ME, &["Mountain"; 4]);
        p.hand(ME, &["Summon: G.F. Ifrit", "Craw Wurm"]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Summon: G.F. Ifrit", if pays { "then yes" } else { "then no" }]);
        p.run(1);
        assert_eq!(taken(&p, ME, before), usize::from(pays), "{}", p.log());
    }
}

#[test]
fn an_opponent_chooses_between_piles_in_exile() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    on_top(&mut p, ME, &["Craw Wurm", "Craw Wurm", "Craw Wurm", "Shock", "Shock", "Shock"]);
    p.hand(ME, &["Hostile Negotiations"]);
    p.moves(ME, &["cast Hostile Negotiations"]);
    p.run(1);
    let names = |zone: &[CardId]| zone.iter().map(|id| p.game.name(*id).to_owned()).collect::<Vec<_>>();
    let (hand, grave) = (names(&p.game.player(ME).hand), names(&p.game.player(ME).graveyard));
    assert_eq!((hand.len(), grave.len(), p.life(ME)), (3, 4, 17), "{hand:?} {grave:?} {}", p.log());
    assert!(p.game.player(ME).exile.is_empty(), "{}", p.log());
}

#[test]
fn the_first_remembered_card_is_drawn_instead() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 5]);
    p.hand(ME, &["Parallel Thoughts"]);
    p.moves(ME, &["cast Parallel Thoughts"]);
    p.run(1);
    assert_eq!(p.game.player(ME).exile.len(), 7, "{}", p.log());
    let first = p.game.player(ME).exile[0];
    p.moves(ME, &["then yes"]);
    p.run(2);
    assert_eq!((p.zone(first), p.game.player(ME).exile.len()), (Zone::Hand, 6), "{}", p.log());
}

#[test]
fn it_enters_with_three_counters_for_each_exiled_creature() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Forest", "Island", "Island"]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears"]);
    let it = p.hand(ME, &["Mimeoplasm, Revered One"])[0];
    p.moves(ME, &["cast Mimeoplasm, Revered One", "then 1", "then Craw Wurm"]);
    p.run(1);
    assert_eq!(counters(&p, it, &CounterKind::P1P1), 3, "{}", p.log());
    assert_eq!(p.game.player(ME).exile.len(), 1, "{}", p.log());
}

#[test]
fn only_owners_of_cards_find_another_creature() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 7]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Collision of Realms"]);
    let token = common::rules("g_3_3_beast");
    let token = p.game.place(token, YOU, Zone::Battlefield);
    p.game.card_mut(token).token = true;
    p.moves(ME, &["cast Collision of Realms"]);
    p.run(1);
    assert_eq!((named(&p, "Grizzly Bears"), p.board(YOU).len()), (1, 0), "{}", p.log());
}

#[test]
fn the_conjured_card_is_shuffled_away_at_the_end() {
    let mut p = Position::new();
    p.field(ME, &["Dragonsoul Prodigy", "Island", "Island"]);
    p.hand(ME, &["Dirgur Island Dragon"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["main1", "cast Skimming Strike", "attack Dirgur Island Dragon"]);
    p.run(1);
    assert_eq!((p.life(YOU), named(&p, "Dirgur Island Dragon")), (16, 0), "{}", p.log());
    // one drawn, and both the spell and the conjured card shuffled in
    assert_eq!(p.game.player(ME).library.len(), before - 1 + 2, "{}", p.log());
}

#[test]
fn only_what_would_destroy_your_land_is_countered() {
    for (spell, target, countered) in [("Stone Rain", "Plains", true), ("Shock", "Grizzly Bears", false)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Grizzly Bears"]);
        let plains = p.game.battlefield[0];
        let aura = p.field(ME, &["Equinox"])[0];
        p.game.card_mut(aura).attached_to = Some(plains);
        p.field(YOU, &["Mountain"; 3]);
        let spell_id = p.hand(YOU, &[spell])[0];
        p.moves(YOU, &[&format!("cast {spell}"), target]);
        p.moves(ME, &["respond", "use Plains"]);
        p.run(2);
        let there = p.board(ME).contains(&target);
        assert_eq!((there, p.zone(spell_id)), (countered, Zone::Graveyard), "{}", p.log());
    }
}

#[test]
fn a_countered_creature_is_yours() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 5]);
    p.field(YOU, &["Forest"; 6]);
    p.hand(ME, &["Desertion"]);
    let wurm = p.hand(YOU, &["Craw Wurm"])[0];
    p.moves(YOU, &["cast Craw Wurm"]);
    p.moves(ME, &["respond", "cast Desertion", "Craw Wurm"]);
    p.run(2);
    assert_eq!((p.zone(wurm), p.game.card(wurm).controller), (Zone::Battlefield, ME), "{}", p.log());
}

#[test]
fn there_is_a_token_for_each_countered_spell() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Swamp", "Swamp"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(ME, &["Glen Elendra's Answer"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(YOU, &["cast Shock", "me", "cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Glen Elendra's Answer"]);
    p.run(2);
    assert_eq!((named(&p, "ub_1_1_faerie_flying"), p.life(ME)), (2, 20), "{}", p.log());
}

#[test]
fn blue_spells_cannot_counter_it() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 7]);
    p.field(YOU, &["Island", "Island"]);
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.hand(ME, &["Autumn's Veil"]);
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Autumn's Veil", "main2", "cast Craw Wurm"]);
    // the blue spell resolves all the same
    p.moves(YOU, &["main2", "cast Counterspell", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
}

#[test]
fn each_of_their_spells_is_countered_unless_they_pay() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 3]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(ME, &["Whirlwind Denial"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(YOU, &["cast Shock", "me", "cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Whirlwind Denial"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn damage_to_your_creatures_triggers_twice() {
    for (mine, cards) in [(true, 2), (false, 1)] {
        let mut p = Position::new();
        let (who, other) = if mine { (ME, YOU) } else { (YOU, ME) };
        p.field(ME, &["Wayta, Trainer Prodigy"]);
        p.field(who, &["Ripjaw Raptor"]);
        p.field(ME, &["Mountain"]);
        p.hand(ME, &["Shock"]);
        let _ = other;
        let before = p.game.player(who).library.len();
        p.moves(ME, &["cast Shock", "Ripjaw Raptor"]);
        p.run(1);
        assert_eq!(taken(&p, who, before), cards, "{}", p.log());
    }
}

#[test]
fn what_you_exiled_with_a_counter_can_be_played() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Swamp", "Mountain", "Mountain", "Mountain"]);
    on_top(&mut p, YOU, &["Shock"]);
    p.hand(ME, &["Evelyn, the Covetous"]);
    p.moves(ME, &["cast Evelyn, the Covetous", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn whoever_is_told_to_exile_it_may_play_it() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 3]);
    p.field(YOU, &["Mountain"]);
    on_top(&mut p, ME, &["Shock"]);
    p.hand(ME, &["Vulcan Mind-Meld"]);
    p.moves(ME, &["cast Vulcan Mind-Meld"]);
    p.run(1);
    let exiled = p.game.player(ME).exile[0];
    assert_eq!(p.game.card(exiled).exiled_by, Some(YOU), "{}", p.log());
}

#[test]
fn a_graveyard_is_put_in_another_order() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears", "Shock"]);
    p.hand(ME, &["Fossil Find"]);
    p.moves(ME, &["cast Fossil Find"]);
    p.run(1);
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(ME).graveyard.len()), (1, 3), "{}", p.log());
}

#[test]
fn it_comes_back_with_a_counter_and_the_effect_is_gone() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Semester's End"]);
    p.moves(ME, &["cast Semester's End", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), counters(&p, bears, &CounterKind::P1P1)), (Zone::Battlefield, 1), "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty(), "{}", p.log());
}

#[test]
fn chosen_cards_are_only_moved_later() {
    for (x, place) in [(1, Zone::Hand), (5, Zone::Battlefield)] {
        let mut p = Position::new();
        p.field(ME, &["Forest"; 7][..x + 2]);
        let all = on_top(&mut p, ME, &["Shock", "Grizzly Bears", "Shock"]);
        p.hand(ME, &["Green Sun's Twilight"]);
        let size = p.game.player(ME).library.len();
        let x = format!("then {x}");
        p.moves(ME, &["cast Green Sun's Twilight", &x]);
        p.moves(ME, if place == Zone::Battlefield { &["then Grizzly Bears", "then no"] } else { &[] });
        p.run(1);
        let _ = size;
        assert_eq!((p.zone(all[1]), p.zone(all[0])), (place, Zone::Library), "{}", p.log());
    }
}

#[test]
fn one_of_the_chosen_cards_is_put_onto_the_battlefield() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 6]);
    let all = on_top(&mut p, ME, &["Serra Angel", "Frenzied Raptor", "Nekrataal", "Shock"]);
    p.hand(ME, &["Selective Adaptation"]);
    p.moves(ME, &["cast Selective Adaptation", "then Serra Angel", "then Nekrataal", "then Serra Angel"]);
    p.run(1);
    let zones: Vec<_> = all.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(zones, [Zone::Battlefield, Zone::Graveyard, Zone::Hand, Zone::Graveyard], "{}", p.log());
}

#[test]
fn counters_on_permanents_and_players_make_it_cheaper() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 5]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    with(&mut p, wurm, &[(CounterKind::P1P1, 3)]);
    p.game.player_mut(YOU).counters.push((CounterKind::Named("POISON".into()), 2));
    let it = p.hand(ME, &["Lumbering Megasloth"])[0];
    let total = p.game.card(it).rules.mana_cost.as_ref().map_or(0, |m| m.mana_value());
    assert_eq!(total, 12);
    p.moves(ME, &[]);
    p.run(1);
    assert_eq!(p.zone(it), Zone::Hand);
    p.field(ME, &["Forest"; 2]);
    p.moves(ME, &["cast Lumbering Megasloth"]);
    p.run(2);
    assert_eq!(p.zone(it), Zone::Battlefield, "{}", p.log());
}

#[test]
fn two_cards_with_the_same_name_are_the_cost() {
    let mut p = Position::new();
    p.field(ME, &["Sphinx of the Chimes"]);
    p.hand(ME, &["Craw Wurm", "Shock", "Grizzly Bears", "Shock"]);
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["use Sphinx of the Chimes", "then Shock"]);
    p.run(1);
    assert_eq!((taken(&p, ME, before), p.game.player(ME).graveyard.len()), (4, 2), "{}", p.log());
}

#[test]
fn three_tokens_with_different_names_are_the_cost() {
    for (third, works) in [("c_a_gold_sac", true), ("c_a_clue_draw", false)] {
        let mut p = Position::new();
        p.field(ME, &["Transmutation Font", "Island", "Island", "Island"]);
        for name in ["c_a_blood_draw", "c_a_clue_draw", third] {
            let token = p.game.place(common::rules(name), ME, Zone::Battlefield);
            p.game.card_mut(token).token = true;
        }
        p.put(ME, Zone::Library, &["Bonesplitter"]);
        p.moves(ME, if works { &["main1", "use Transmutation Font #1", "then Bonesplitter"] } else { &[] });
        p.run(1);
        assert_eq!(named(&p, "Bonesplitter"), usize::from(works), "{}", p.log());
    }
}

#[test]
fn creatures_with_such_an_equipment_are_counted() {
    let mut p = Position::new();
    let gear = p.field(ME, &["Starfleet Communicator", "Starfleet Communicator"]);
    let bears = p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    for (gear, bears) in gear.iter().zip(&bears) {
        p.game.card_mut(*gear).attached_to = Some(*bears);
    }
    let before = p.game.player(ME).library.len();
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(taken(&p, ME, before), 1, "{}", p.log());
}

#[test]
fn opponents_cannot_make_you_discard() {
    let mut p = Position::new();
    let walker = p.field(ME, &["Tamiyo, Collector of Tales"])[0];
    with(&mut p, walker, &[(CounterKind::Loyalty, 5)]);
    p.field(YOU, &["Swamp"; 3]);
    let held = p.hand(ME, &["Craw Wurm", "Shock"]);
    p.hand(YOU, &["Mind Rot"]);
    p.moves(YOU, &["cast Mind Rot", "me"]);
    p.run(2);
    assert!(held.iter().all(|id| p.zone(*id) == Zone::Hand), "{}", p.log());
}

#[test]
fn piles_of_this_turn_cost_life() {
    let mut p = Position::new();
    p.field(ME, &["The Celestial Toymaker"]);
    p.moves(ME, &["attack The Celestial Toymaker"]);
    p.run(1);
    // two from the attack and two for the one time that there were piles
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn permanents_are_sacrificed_at_random_until_a_land() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 7]);
    p.field(YOU, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Tyrant of Discord"]);
    p.moves(ME, &["cast Tyrant of Discord"]);
    p.run(1);
    assert!(p.board(YOU).is_empty(), "{}", p.log());
}

#[test]
fn it_copies_the_other_abilities_but_not_itself() {
    let mut p = Position::new();
    p.field(ME, &["Ulalek, Fused Atrocity"]);
    p.field(ME, &["Wastes"; 6]);
    p.hand(ME, &["Thought-Knot Seer"]);
    p.moves(ME, &["cast Thought-Knot Seer", "then yes"]);
    p.run(1);
    assert_eq!(named(&p, "Thought-Knot Seer"), 2, "{}", p.log());
    assert_eq!(p.log().matches("me copies").count(), 1, "{}", p.log());
}

#[test]
fn counters_that_were_paid_draw_a_card() {
    for (ability, cards) in [("use Elspeth Resplendent", 0), ("use Elspeth Resplendent #1", 1)] {
        let mut p = Position::new();
        p.field(ME, &["Way of the Mind Sculptor"]);
        on_top(&mut p, ME, &["Forest", "Grizzly Bears", "Shock", "Shock", "Shock", "Shock", "Shock", "Shock", "Shock"]);
        let walker = p.field(ME, &["Elspeth Resplendent"])[0];
        with(&mut p, walker, &[(CounterKind::Loyalty, 5)]);
        p.moves(ME, &["main1", ability]);
        p.moves(ME, if cards == 1 { &["then Grizzly Bears"] } else { &[] });
        p.run(1);
        let drawn = p.game.player(ME).hand.len();
        assert_eq!(drawn, cards, "{}", p.log());
        if cards == 1 {
            let bears = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Grizzly Bears").copied();
            let shield = CounterKind::Named("SHIELD".into());
            assert_eq!(bears.map(|id| counters(&p, id, &shield)), Some(1), "{}", p.log());
        }
    }
}

#[test]
fn the_place_of_what_is_not_asked_for_does_not_matter() {
    let mut p = Position::new();
    p.field(ME, &["A-Sigil of Myrkul"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"; 4]);
    p.run(1);
    assert_eq!(counters(&p, wurm, &CounterKind::P1P1), 1, "{}", p.log());
}

// --- found by random players ---

#[test]
fn a_spell_on_the_stack_is_kept_from_dealing_damage() {
    let mut p = Position::new();
    p.field(ME, &["Hidden Retreat"]);
    p.hand(ME, &["Forest"]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.moves(ME, &["respond", "use Hidden Retreat"]);
    p.run(2);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn it_is_exiled_if_there_is_no_aura() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    let it = p.put(ME, Zone::Graveyard, &["Evershrike"])[0];
    p.moves(ME, &["use Evershrike", "then 0"]);
    p.run(1);
    assert_eq!(p.zone(it), Zone::Exile, "{}", p.log());
}

#[test]
fn what_was_evoked_is_sacrificed_whoever_gave_it_that() {
    let mut p = Position::new();
    p.field(ME, &["Ashling, the Limitless"]);
    p.field(ME, &["Mountain"; 4]);
    let it = p.hand(ME, &["Flame Spirit"])[0];
    p.moves(ME, &["cast Flame Spirit with Evoke"]);
    p.run(1);
    assert_eq!(p.zone(it), Zone::Graveyard, "{}", p.log());
}

#[test]
fn tribute_is_not_asked_for_without_counters() {
    let mut p = Position::new();
    p.field(ME, &["Solemnity"]);
    p.field(ME, &["Plains"; 5]);
    p.hand(ME, &["Ornitharch"]);
    p.moves(ME, &["cast Ornitharch"]);
    let before = p.board(ME).len();
    p.run(1);
    assert_eq!(p.board(ME).len(), before + 3, "{}", p.log());
}

#[test]
fn legends_of_several_names_go_together() {
    let mut p = Position::new();
    p.field(ME, &["Kodama of the East Tree", "Kodama of the East Tree", "Danny Pink", "Danny Pink"]);
    p.run(1);
    assert_eq!((named(&p, "Kodama of the East Tree"), named(&p, "Danny Pink")), (1, 1), "{}", p.log());
}

#[test]
fn only_a_mode_decides_what_follows() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp"]);
    p.put(YOU, Zone::Graveyard, &["Grizzly Bears"]);
    p.put(ME, Zone::Graveyard, &["Forest", "Shock", "Glory Seeker", "Nekrataal", "Craw Wurm", "Serra Angel"]);
    p.hand(ME, &["Bind to Secrecy"]);
    p.moves(ME, &["cast Bind to Secrecy", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.log().matches("drafts").count(), 1, "{}", p.log());
}

#[test]
fn what_is_discovered_but_cannot_be_cast_goes_into_the_hand() {
    for cast in [true, false] {
        let mut p = Position::new();
        p.field(ME, &["Ellie and Alan, Paleontologists"]);
        p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
        let lancer = on_top(&mut p, ME, &["A-Cobbled Lancer"])[0];
        let moves = ["main1", "use Ellie and Alan, Paleontologists", "then cast A-Cobbled Lancer"];
        p.moves(ME, &moves[..if cast { 3 } else { 2 }]);
        p.run(1);
        // what was not cast is put into the hand, where Java leaves it in exile if a cast was wanted
        assert_eq!(p.zone(lancer), Zone::Hand, "{}", p.log());
        assert_eq!(p.game.java_bug.get().is_some(), cast, "{}", p.log());
    }
}

// --- one card each ---

#[test]
fn only_the_first_card_is_foretold_for_free() {
    let mut p = Position::new();
    p.field(ME, &["Ranar the Ever-Watchful", "Island", "Island"]);
    let cards = p.hand(ME, &["Depart the Realm"; 3]);
    p.moves(ME, &["special Foretell Depart the Realm", "special Foretell Depart the Realm"]);
    p.run(1);
    let exiled = cards.iter().filter(|id| p.zone(**id) == Zone::Exile).count();
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!((exiled, tapped), (2, 2), "{}", p.log());
}

#[test]
fn grist_is_a_creature_wherever_it_is_not_on_the_battlefield() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"]);
    let there = p.put(ME, Zone::Graveyard, &["Grist, the Hunger Tide"])[0];
    let here = p.field(ME, &["Grist, the Hunger Tide"])[0];
    p.game.card_mut(here).counters = vec![(CounterKind::Loyalty, 3)];
    p.hand(ME, &["Raise Dead"]);
    p.moves(ME, &["cast Raise Dead"]);
    p.run(1);
    assert_eq!((p.zone(there), size(&p, there)), (Zone::Hand, (1, 1)), "{}", p.log());
    assert!(!p.game.snap(here).types().is(forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn each_exalted_counter_counts() {
    let mut p = Position::new();
    p.field(ME, &["Emissary of Soulfire"; 2]);
    p.field(ME, &["Grizzly Bears"]);
    p.game.player_mut(ME).counters.push((CounterKind::Named("ENERGY".into()), 4));
    let give = "use Emissary of Soulfire";
    p.moves(ME, &[give, "Grizzly Bears", give, "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn an_ambush_is_free_while_you_are_attacked() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Plains"]);
    p.field(YOU, &["Grizzly Bears"]);
    let cat = p.hand(ME, &["Qasali Ambusher"])[0];
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["cast Qasali Ambusher"]);
    p.run(2);
    assert_eq!(p.zone(cat), Zone::Battlefield, "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened")]
fn an_ambush_needs_both_lands() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Qasali Ambusher"]);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["cast Qasali Ambusher"]);
    p.run(2);
}

#[test]
fn contested_lands_go_to_whoever_deals_damage() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 5]);
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Island"]);
    p.hand(ME, &["Turf War"]);
    p.moves(ME, &["cast Turf War", "then Mountain", "Island", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(named(&p, "Island"), 1, "{}", p.log());
}

#[test]
fn only_mana_of_the_chosen_color_pays_for_the_throne() {
    for (land, drawn) in [("Mountain", true), ("Island", false)] {
        let mut p = Position::new();
        let throne = p.field(ME, &["Throne of Eldraine"])[0];
        p.game.card_mut(throne).chosen.colors = forge_cards::mana::Colors::from_name("R");
        p.field(ME, &[land; 3]);
        let before = p.game.player(ME).hand.len();
        if drawn {
            p.moves(ME, &["use Throne of Eldraine"]);
            p.run(1);
            assert_eq!(p.game.player(ME).hand.len() - before, 2, "{}", p.log());
        } else {
            p.moves(ME, &["use Throne of Eldraine"]);
            let tried = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.run(1)));
            assert!(tried.is_err(), "{}", p.log());
        }
    }
}

#[test]
fn the_first_extra_card_becomes_four() {
    let mut p = Position::new();
    p.field(ME, &["Reed Richards, Smartest Man", "Island", "Island", "Island"]);
    p.run(2);
    let before = p.game.player(ME).hand.len();
    p.hand(ME, &["Divination"]);
    p.moves(ME, &["cast Divination"]);
    p.run(1);
    // the one of the draw step, four for the first of the two, and the second one
    assert_eq!(p.game.player(ME).hand.len() - before, 6, "{}", p.log());
}

#[test]
fn cards_are_exiled_from_another_library_instead_of_drawn() {
    let mut p = Position::new();
    p.field(ME, &["Shared Fate"]);
    let bear = on_top(&mut p, ME, &["Ornithopter"])[0];
    p.moves(YOU, &["cast Ornithopter"]);
    let before = p.game.player(YOU).hand.len();
    p.run(2);
    assert_eq!(p.game.player(YOU).hand.len(), before, "{}", p.log());
    assert_eq!((p.zone(bear), p.game.card(bear).controller), (Zone::Battlefield, YOU), "{}", p.log());
}

#[test]
fn a_room_of_the_players_choice_is_unlocked() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 4]);
    p.field(ME, &["Plains"; 5]);
    on_top(&mut p, ME, &["Forest", "Craw Wurm"]);
    p.hand(ME, &["Experimental Lab", "Ghostly Dancers"]);
    p.moves(ME, &["cast Experimental Lab", "then Craw Wurm", "cast Ghostly Dancers"]);
    p.run(1);
    let manifested = p.game.battlefield.iter().copied().find(|id| size(&p, *id) == (4, 4));
    let manifested = manifested.unwrap_or_else(|| panic!("{}", p.log()));
    assert!(p.game.snap(manifested).now.kws.has(Kw::Trample), "{}", p.log());
    // the Room is fully unlocked now, and the Dancers see themselves do it
    assert_eq!(named(&p, "w_3_1_spirit_flying"), 1, "{}", p.log());
    p.moves(ME, &["attack a face-down card", "then Turn it face up"]);
    p.run(2);
    assert_eq!(p.game.name(manifested), "Craw Wurm", "{}", p.log());
}

#[test]
fn only_a_creature_is_turned_up_after_it_was_shown() {
    for (card, shown) in [("Craw Wurm", true), ("Shock", false)] {
        let mut p = Position::new();
        p.field(ME, &["Hauntwoods Shrieker", "Forest", "Forest"]);
        on_top(&mut p, ME, &[card, card]);
        p.moves(ME, &["attack Hauntwoods Shrieker", "use Hauntwoods Shrieker", "yes"][..if shown { 3 } else { 2 }]);
        p.run(1);
        assert_eq!(named(&p, card) == 1, shown, "{}", p.log());
        assert!(p.log().contains(&format!("reveals {card}")), "{}", p.log());
    }
}

#[test]
fn one_card_for_each_pair_of_colors() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Island", "Swamp", "Mountain", "Forest"]);
    let [helix, other, charm, shock] = [0, 1, 2, 3]
        .map(|i| on_top(&mut p, ME, &[["Lightning Helix", "Lightning Helix", "Naya Charm", "Shock"][i]])[0]);
    p.hand(ME, &["Niv-Mizzet Reborn"]);
    p.moves(ME, &["cast Niv-Mizzet Reborn"]);
    p.run(1);
    let found = [helix, other].iter().filter(|id| p.zone(**id) == Zone::Hand).count();
    assert_eq!((found, p.zone(charm), p.zone(shock)), (1, Zone::Library, Zone::Library), "{}", p.log());
}

#[test]
fn creatures_are_found_with_different_powers() {
    let mut p = Position::new();
    let rip = p.field(ME, &["Rip, Spawn Hunter"])[0];
    p.game.card_mut(rip).tapped = true;
    p.run(2);
    let cards = on_top(&mut p, ME, &["Shock", "Grizzly Bears", "Glory Seeker", "Craw Wurm", "Serra Angel"]);
    let draw = on_top(&mut p, ME, &["Forest"])[0];
    p.moves(ME, &["attack Rip, Spawn Hunter", "then Grizzly Bears", "then Craw Wurm"]);
    p.run(1);
    let found: Vec<_> = cards.iter().map(|id| p.zone(*id) == Zone::Hand).collect();
    assert_eq!(p.zone(draw), Zone::Hand);
    assert_eq!(found, [false, true, false, true, false], "{}", p.log());
}

#[test]
fn it_is_paid_for_three_times_at_most() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 8]);
    p.field(YOU, &["Sol Ring"]);
    p.hand(ME, &["Tranquil Frillback"]);
    p.moves(ME, &["cast Tranquil Frillback", "then 3"]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 6, "{}", p.log());
}

#[test]
fn nobody_has_to_choose_modes() {
    for yes in [true, false] {
        let mut p = Position::new();
        p.field(ME, &["Shadrix Silverquill"]);
        p.moves(ME, &[if yes { "then yes" } else { "then no" }]);
        p.run(1);
        let tokens = [ME, YOU].map(|q| p.board(q).iter().filter(|n| n.contains("inkling")).count());
        assert_eq!(tokens.iter().sum::<usize>(), usize::from(yes), "{}", p.log());
    }
}

#[test]
fn only_black_mana_spent_on_x_is_drained() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Mountain", "Mountain", "Island", "Island"]);
    p.hand(ME, &["Soul Burn"]);
    p.moves(ME, &["cast Soul Burn", "3", "you"]);
    p.run(1);
    // one black mana for the black symbol, the other and both red ones for X, the blue ones for the rest
    assert_eq!((p.life(YOU), p.life(ME)), (17, 21), "{}", p.log());
}

#[test]
fn it_is_protected_from_the_types_there_are_most_of() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Mountain", "Mountain"]);
    p.put(YOU, Zone::Library, &["Grizzly Bears", "Grizzly Bears", "Glory Seeker"]);
    p.field(YOU, &["Grizzly Bears"]);
    let snake = p.hand(ME, &["Banescale Serpent"])[0];
    p.moves(ME, &["cast Banescale Serpent"]);
    p.run(1);
    assert_eq!(p.game.card(snake).chosen.noted_types, ["Bear"], "{}", p.log());
    p.moves(ME, &["attack Banescale Serpent"]);
    p.run(2);
    assert_eq!(p.life(YOU), 15, "{}", p.log());
}

#[test]
fn a_counter_for_each_favored_enemy_that_dies() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Mountain"]);
    let mine = p.field(ME, &["Craw Wurm"])[0];
    p.put(YOU, Zone::Library, &["Grizzly Bears"]);
    p.field(YOU, &["Grizzly Bears", "Glory Seeker"]);
    p.hand(ME, &["Favored Enemy", "Shock"]);
    p.moves(ME, &["cast Favored Enemy", "then Grizzly Bears", "cast Shock", "Glory Seeker"]);
    p.run(1);
    assert_eq!(counters(&p, mine, &CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn turns_since_it_was_foretold_are_counted() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 6]);
    let wolf = p.hand(ME, &["Lupine Harbingers"])[0];
    p.moves(ME, &["special Foretell Lupine Harbingers"]);
    p.run(4);
    p.moves(ME, &["cast Lupine Harbingers with Foretold"]);
    p.run(1);
    // "the number of turns you've begun since it was foretold": the first turn was begun before. Java notes the number
    // for a card without a name, as it is face down by then, and never finds it again: all turns count there (7/7)
    let noted = &p.game.player(ME).noted_numbers;
    assert_eq!((p.zone(wolf), size(&p, wolf)), (Zone::Battlefield, (6, 6)), "{noted:?} {}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("exiled face down")), "{}", p.log());
}

#[test]
fn creature_types_are_noted_once() {
    let mut p = Position::new();
    p.field(ME, &["Volo, Itinerant Scholar", "Volo's Journal"]);
    p.field(ME, &["Forest"; 8]);
    p.hand(ME, &["Grizzly Bears", "Grizzly Bears", "Llanowar Elves"]);
    let before = p.game.player(ME).hand.len();
    let cast = ["cast Grizzly Bears", "cast Grizzly Bears", "cast Llanowar Elves"];
    p.moves(ME, &cast);
    p.moves(ME, &["main2", "use Volo, Itinerant Scholar"]);
    p.run(1);
    // a Bear, and an Elf or a Druid
    assert_eq!(p.game.player(ME).hand.len(), before - 3 + 2, "{}", p.log());
}

#[test]
fn whoever_controls_the_search_gets_what_is_found() {
    let mut p = Position::new();
    p.field(ME, &["Opposition Agent"]);
    p.field(YOU, &["Forest", "Forest"]);
    let found = p.put(YOU, Zone::Library, &["Island"])[0];
    p.hand(YOU, &["Rampant Growth"]);
    p.moves(YOU, &["cast Rampant Growth"]);
    p.moves(ME, &["then Island", "play Island"]);
    p.run(3);
    assert_eq!((p.zone(found), p.game.card(found).controller), (Zone::Battlefield, ME), "{}", p.log());
    assert!(p.game.player(YOU).reigns.is_empty());
}

#[test]
fn the_mana_spent_is_kept_for_later() {
    let mut p = Position::new();
    let land = p.field(ME, &["Jeweled Amulet", "Mountain"])[1];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Jeweled Amulet"]);
    p.run(1);
    p.run(1);
    p.moves(ME, &["mana 1 Jeweled Amulet", "cast Shock", "you"]);
    p.run(1);
    assert!(!p.game.card(land).tapped, "{}", p.log());
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_cauldron_gives_mana_for_what_is_in_it() {
    let mut p = Position::new();
    p.field(ME, &["Ice Cauldron", "Mountain"]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.moves(ME, &["use Ice Cauldron", "1", "then yes", "then Shock"]);
    p.run(1);
    assert_eq!(p.zone(shock), Zone::Exile, "{}", p.log());
    p.moves(ME, &["cast Shock", "you"]);
    p.run(2);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn what_was_milled_for_it_gives_the_mana() {
    let mut p = Position::new();
    p.field(ME, &["Charmed Pendant"]);
    on_top(&mut p, ME, &["Serra Angel"]);
    let seeker = p.hand(ME, &["Glory Seeker"])[0];
    p.moves(ME, &["main1", "use Charmed Pendant", "cast Glory Seeker"]);
    p.run(1);
    assert_eq!(p.zone(seeker), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_name_that_nobody_noted_fits_nothing() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 7]);
    let held = p.hand(ME, &["Aether Searcher", "Craw Wurm"])[1];
    p.moves(ME, &["cast Aether Searcher"]);
    p.run(1);
    assert_eq!((named(&p, "Aether Searcher"), p.zone(held)), (1, Zone::Hand), "{}", p.log());
}

/// Java: `Card.getMarkedColors`.
#[test]
fn spires_make_the_marked_colors_or_colorless() {
    use forge_cards::mana::Colors;
    for (marked, card) in [(Colors::NONE, "Sol Ring"), (Colors(0b10001), "Llanowar Elves")] {
        let mut p = Position::new();
        let land = p.field(ME, &["Cryptic Spires"])[0];
        p.game.card_mut(land).marked = marked;
        let cast = p.hand(ME, &[card])[0];
        p.moves(ME, &[&format!("cast {card}")]);
        p.run(1);
        assert_eq!(p.zone(cast), Zone::Battlefield, "{}", p.log());
    }
}

#[test]
#[should_panic(expected = "never happened")]
fn spires_without_marked_colors_make_no_green() {
    let mut p = Position::new();
    p.field(ME, &["Cryptic Spires"]);
    p.hand(ME, &["Llanowar Elves"]);
    p.moves(ME, &["cast Llanowar Elves"]);
    p.run(1);
}

/// Java: `GameAction.runPreOpeningHandActions`.
#[test]
fn colors_are_marked_before_the_game() {
    let deck = || (String::new(), vec![common::rules("Cryptic Spires"); 20]);
    let mut game = forge_engine::Game::new(common::library(&[]), vec![deck(), deck()], 1, false);
    let simple = || Box::new(forge_engine::agents::Simple::default()) as Box<dyn forge_engine::Agent>;
    game.play(&mut [simple(), simple()], 1).unwrap();
    assert!(game.cards.iter().all(|c| c.marked.count() == 2));
}

#[test]
#[should_panic(expected = "never happened")]
fn paliano_makes_no_mana_outside_a_draft() {
    let mut p = Position::new();
    p.field(ME, &["Paliano, the High City"]);
    p.hand(ME, &["Llanowar Elves"]);
    p.moves(ME, &["cast Llanowar Elves"]);
    p.run(1);
}

// --- what recorded games showed ---

#[test]
fn what_left_does_not_become_a_copy_where_it_is_now() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Plains", "Plains", "Plains", "Plains"]);
    p.field(ME, &["Plains", "Mountain"]);
    let engine = p.hand(ME, &["Protean War Engine"])[0];
    p.moves(ME, &["cast Protean War Engine", "use Protean War Engine", "Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Semester's End"]);
    p.moves(ME, &["respond", "cast Semester's End", "Protean War Engine"]);
    p.run(1);
    assert_eq!((p.zone(engine), p.game.name(engine)), (Zone::Battlefield, "Protean War Engine"), "{}", p.log());
    assert_eq!(counters(&p, engine, &CounterKind::P1P1), 0, "{}", p.log());
}

#[test]
fn a_copy_of_a_card_like_itself_enters_in_its_own_way() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Forest", "Island", "Island", "Island"]);
    p.put(ME, Zone::Graveyard, &["The Mimeoplasm", "Grizzly Bears", "Craw Wurm", "Serra Angel"]);
    let ooze = p.hand(ME, &["The Mimeoplasm"])[0];
    p.moves(ME, &["cast The Mimeoplasm", "yes", "The Mimeoplasm", "Grizzly Bears", "The Mimeoplasm"]);
    p.moves(ME, &["then yes", "Craw Wurm", "Serra Angel", "Craw Wurm"]);
    p.run(1);
    // two counters for the Bears, and four for the Angel on a copy of the Wurm
    assert_eq!((p.game.name(ooze), size(&p, ooze)), ("Craw Wurm", (12, 10)), "{}", p.log());
}

#[test]
fn what_is_gone_still_gives_away_a_counter() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest", "Forest", "Island"]);
    let kit = p.field(ME, &["Agent's Toolkit"])[0];
    p.game.card_mut(kit).counters = vec![(CounterKind::P1P1, 1)];
    let bear = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears", "respond", "respond", "use Agent's Toolkit", "then yes"]);
    p.run(1);
    assert_eq!((p.zone(kit), counters(&p, bear, &CounterKind::P1P1)), (Zone::Graveyard, 1), "{}", p.log());
}

#[test]
fn you_copy_it_once_if_the_offer_is_declined() {
    // "You copy that spell once plus an additional time for each opponent who copied the spell this way." Java's
    // `playerXCount` is nothing at all if no opponent copied it, and the "once" goes with it
    for (answer, copies) in [("then yes", 3), ("then no", 1)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain"; 4]);
        p.hand(ME, &["Shock", "Tempt with Mayhem"]);
        p.moves(ME, &["cast Shock", "you", "cast Tempt with Mayhem"]);
        p.moves(YOU, &[answer]);
        p.run(1);
        assert_eq!(p.log().matches("copies Shock").count(), copies, "{}", p.log());
        assert_eq!(p.game.java_bug.get().is_some(), answer == "then no", "{}", p.log());
    }
}

#[test]
fn an_opponent_chooses_one_of_two_cards_from_outside() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    let cards = p.put(ME, Zone::Sideboard, &["Craw Wurm", "Shock", "Shock"]);
    p.hand(ME, &["Extrapolate the Impossible"]);
    p.moves(ME, &["cast Extrapolate the Impossible", "then Craw Wurm", "Shock"]);
    p.moves(YOU, &["then Shock"]);
    p.run(1);
    let there: Vec<_> = cards.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(there, [Zone::Sideboard, Zone::Hand, Zone::Sideboard], "{}", p.log());
}

#[test]
fn an_opponent_chooses_two_of_four_legends() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    let names = ["Danny Pink", "The Mimeoplasm", "Ranar the Ever-Watchful", "Rip, Spawn Hunter"];
    let outside = p.put(ME, Zone::Sideboard, &names[..2]);
    let library = p.put(ME, Zone::Library, &names[2..]);
    p.hand(ME, &["Turtles Forever"]);
    let picks = names.map(|n| format!("then {n}"));
    p.moves(ME, &["cast Turtles Forever"]);
    p.moves(ME, &picks.each_ref().map(String::as_str));
    p.moves(YOU, &["then Danny Pink", "then Rip, Spawn Hunter"]);
    p.run(1);
    let there: Vec<_> = outside.iter().chain(&library).map(|id| p.zone(*id)).collect();
    assert_eq!(there, [Zone::Hand, Zone::Library, Zone::Library, Zone::Hand], "{}", p.log());
}

/// Java: `Game.forEachCardInGame`, which leaves out the sideboard.
#[test]
fn what_is_in_the_sideboard_prevents_nothing() {
    for zone in [Zone::Battlefield, Zone::Sideboard] {
        let mut p = Position::new();
        let bear = p.field(ME, &["Grizzly Bears"])[0];
        let masako = p.field(YOU, &["Masako the Humorless"])[0];
        p.game.card_mut(masako).tapped = true;
        p.put(ME, zone, &["New Master of Arms"]);
        p.moves(ME, &["attack Grizzly Bears"]);
        p.moves(YOU, &["Masako the Humorless blocks Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(bear) == Zone::Graveyard, zone == Zone::Sideboard, "{}", p.log());
    }
}

/// Java: `MagicStack.hasFizzled` judges each target while all of the others are still there.
#[test]
fn a_target_stays_legal_if_the_one_it_is_compared_with_is_gone() {
    let mut p = Position::new();
    p.field(ME, &["Puca's Mischief", "Viscera Seer", "Grizzly Bears"]);
    p.field(YOU, &["Glory Seeker"]);
    p.moves(ME, &["Grizzly Bears", "Glory Seeker", "respond", "use Viscera Seer", "Grizzly Bears", "then no"]);
    p.run(1);
    assert!(!p.log().contains("no legal target left"), "{}", p.log());
}

#[test]
fn life_can_pay_for_a_large_x() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Mountain"]);
    p.hand(ME, &["Channel", "Blaze"]);
    p.moves(ME, &["cast Channel", "cast Blaze", "then 16", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (4, 4), "{}", p.log());
}

#[test]
fn what_was_milled_gives_the_mana_wherever_it_is() {
    let mut p = Position::new();
    p.field(ME, &["Charmed Pendant", "Tormod's Crypt"]);
    let angel = on_top(&mut p, ME, &["Serra Angel"])[0];
    let seeker = p.hand(ME, &["Glory Seeker"])[0];
    let crypt = ["main1", "use Charmed Pendant", "respond", "use Tormod's Crypt", "me", "cast Glory Seeker"];
    p.moves(ME, &crypt);
    p.run(1);
    assert_eq!((p.zone(seeker), p.zone(angel)), (Zone::Battlefield, Zone::Exile), "{}", p.log());
}

/// Java: `TriggerHandler.resetActiveTriggers` first asks the triggers that it knew. That is so in a recorded game
/// (seed 7420000, game 17).
#[test]
fn a_creature_sees_the_aura_enter_that_takes_its_abilities() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 2]);
    let dancers = p.field(ME, &["Ghostly Dancers"])[0];
    p.hand(ME, &["Heliod's Punishment"]);
    p.moves(ME, &["cast Heliod's Punishment", "Ghostly Dancers"]);
    p.run(1);
    assert!(p.game.card(dancers).rules.triggers.is_empty());
    assert_eq!(p.log().matches("me creates a ").count(), 1, "{}", p.log());
}

/// Java: `GameAction.checkGameOverCondition`.
#[test]
fn everybody_else_has_lost_if_an_effect_wins_the_game() {
    let mut p = Position::new();
    let card = p.field(ME, &["Celestial Convergence"])[0];
    p.game.card_mut(card).counters = vec![(CounterKind::Named("OMEN".into()), 1)];
    p.game.player_mut(YOU).life = 10;
    p.run(1);
    assert_eq!((p.game.player(ME).lost, p.game.player(YOU).lost), (false, true), "{}", p.log());
}

/// Java: `PlaySpellAbility.announceType` asks for the opponent first, and then the graveyard is counted.
#[test]
fn spoils_of_war_counts_the_graveyard_of_the_chosen_opponent() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    let [bears, seeker] = [0, 1].map(|i| p.field(ME, &[["Grizzly Bears", "Glory Seeker"][i]])[0]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
    p.put(YOU, Zone::Graveyard, &["Craw Wurm", "Sol Ring", "Shock", "Glory Seeker"]);
    p.hand(ME, &["Spoils of War"]);
    p.moves(ME, &["cast Spoils of War", "Grizzly Bears", "Glory Seeker"]);
    p.run(1);
    let on = [bears, seeker].map(|id| counters(&p, id, &CounterKind::P1P1));
    assert_eq!((on[0] + on[1], on.iter().all(|n| *n > 0)), (3, true), "{}", p.log());
}
