//! Ways to pay that Forge's AI never or hardly ever chooses. The outcomes are what the Java code does;
//! the rest of paying is checked by `tools/lockstep.sh`.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::PlayerId;
use forge_engine::rules::{CounterKind, Zone};
use forge_engine::state::Mana;

fn with(lands: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, lands);
    p
}

fn tapped(p: &Position, player: PlayerId) -> usize {
    p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.controller == player && c.tapped).count()
}

#[test]
fn a_signet_turns_one_mana_into_two() {
    let mut p = with(&["Island", "Gruul Signet"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Goblin Electromancer", "Raging Goblin"]);
    // {U}{R} cannot come from one Island and a Signet that needs it, but {R} can
    p.moves(ME, &["cast Raging Goblin"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Raging Goblin"), "{}", p.log());
}

#[test]
fn a_pain_land_hurts_only_for_colored_mana() {
    for (card, life) in [("Shock", 19), ("Lotus Petal", 20)] {
        let mut p = with(&["Karplusan Forest"]);
        p.hand(ME, &[card]);
        p.moves(ME, &[&format!("cast {card}"), "you"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{card}\n{}", p.log());
    }
}

#[test]
fn creatures_can_pay_with_convoke() {
    let mut p = with(&["Mountain", "Mountain"]);
    p.field(ME, &["Raging Goblin", "Grizzly Bears"]);
    p.hand(ME, &["Stoke the Flames"]);
    p.moves(ME, &["cast Stoke the Flames", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (16, 4), "{}", p.log());
}

#[test]
fn delve_exiles_instead_of_paying() {
    let mut p = with(&["Swamp", "Swamp"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let grave = p.put(ME, Zone::Graveyard, &["Forest", "Forest", "Forest"]);
    p.hand(ME, &["Murderous Cut"]);
    p.moves(ME, &["cast Murderous Cut", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
    assert!(grave.iter().all(|id| p.zone(*id) == Zone::Exile));
}

#[test]
fn phyrexian_mana_can_be_paid_with_life() {
    let mut p = with(&["Swamp", "Forest"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Dismember"]);
    p.moves(ME, &["cast Dismember", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(ME)), (Zone::Graveyard, 18), "{}", p.log());
}

#[test]
fn multikicker_is_paid_as_often_as_chosen() {
    for (times, counters) in [("0", 0), ("1", 1), ("2", 2)] {
        let mut p = with(&["Island", "Island", "Island", "Island", "Island"]);
        let chalice = p.hand(ME, &["Everflowing Chalice"])[0];
        p.moves(ME, &["cast Everflowing Chalice", times]);
        p.run(1);
        let snap = p.game.snap(chalice);
        assert_eq!(snap.counters(&CounterKind::Named("CHARGE".into())), counters, "{}", p.log());
    }
}

#[test]
fn buyback_returns_the_spell() {
    for (answer, zone) in [("yes", Zone::Hand), ("no", Zone::Graveyard)] {
        let mut p = with(&["Island"; 6]);
        let muse = p.hand(ME, &["Whispers of the Muse"])[0];
        p.moves(ME, &["cast Whispers of the Muse", answer]);
        p.run(1);
        assert_eq!(p.zone(muse), zone, "{answer}\n{}", p.log());
    }
}

#[test]
fn entwine_does_everything() {
    let mut p = with(&["Mountain"; 5]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Barbed Lightning"]);
    p.moves(ME, &["cast Barbed Lightning", "yes", "you"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, 17), "{}", p.log());
}

#[test]
fn prices_change() {
    // two artifacts make Frogmite cost {2}
    let mut p = with(&["Island", "Island", "Gruul Signet", "Lotus Petal"]);
    p.hand(ME, &["Frogmite"]);
    p.moves(ME, &["cast Frogmite"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Frogmite"), "{}", p.log());

    // {R} and one more because of Thalia, less one because of the Electromancer
    let mut p = with(&["Mountain", "Mountain"]);
    p.field(YOU, &["Thalia, Guardian of Thraben"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (18, 2), "{}", p.log());

    // but never less than three with Trinisphere
    let mut p = with(&["Mountain", "Mountain", "Mountain"]);
    p.field(ME, &["Trinisphere", "Goblin Electromancer"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (18, 3), "{}", p.log());
}

#[test]
fn echo_is_paid_once_and_cumulative_upkeep_grows() {
    let mut p = with(&["Forest"]);
    let cat = p.hand(ME, &["Pouncing Jaguar"])[0];
    p.moves(ME, &["cast Pouncing Jaguar", "yes"]);
    p.run(5);
    assert_eq!(p.zone(cat), Zone::Battlefield, "{}", p.log());

    let mut p = with(&["Island", "Island"]);
    let forces = p.field(ME, &["Illusionary Forces"])[0];
    p.moves(ME, &["yes", "yes", "yes"]);
    // {U}, {U}{U}, and then three are too many
    p.run(3);
    assert_eq!(p.zone(forces), Zone::Battlefield, "{}", p.log());
    p.run(2);
    assert_eq!(p.zone(forces), Zone::Graveyard, "{}", p.log());
}

#[test]
fn an_exerted_creature_stays_tapped() {
    let mut p = Position::new();
    let walker = p.field(ME, &["Gust Walker"])[0];
    p.moves(ME, &["attack Gust Walker", "yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    p.run(2);
    assert!(p.game.card(walker).tapped, "{}", p.log());
    p.run(2);
    assert!(!p.game.card(walker).tapped, "{}", p.log());
}

#[test]
fn another_player_can_assist() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.field(YOU, &["Island", "Island", "Island"]);
    p.hand(ME, &["Charging Binox"]);
    // it is offered only if I can pay for it alone, as Forge's AI is
    p.moves(ME, &["play Forest"]);
    p.hand(ME, &["Forest"]);
    p.field(ME, &["Forest", "Forest"]);
    p.moves(ME, &["cast Charging Binox", "you"]);
    p.moves(YOU, &["3"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Charging Binox"), "{}", p.log());
    assert_eq!((tapped(&p, ME), tapped(&p, YOU)), (5, 3), "{}", p.log());
}

#[test]
fn some_lands_enter_untapped_for_life() {
    for (answer, life, is_tapped) in [("yes", 18, 0), ("no", 20, 1)] {
        let mut p = Position::new();
        p.hand(ME, &["Stomping Ground"]);
        p.moves(ME, &["play Stomping Ground", answer]);
        p.run(1);
        assert_eq!((p.life(ME), tapped(&p, ME)), (life, is_tapped), "{}", p.log());
    }
}

#[test]
fn mana_from_odd_places() {
    // Wild Growth adds to what the Forest makes, the Drum taps the Goblin, the Ape is exiled
    let mut p = with(&["Forest", "Springleaf Drum"]);
    p.field(ME, &["Raging Goblin"]);
    let ape = p.hand(ME, &["Wild Growth", "Simian Spirit Guide", "Illusionary Forces"])[1];
    p.moves(ME, &["cast Wild Growth", "Forest"]);
    p.run(1);
    p.moves(ME, &["cast Illusionary Forces"]);
    p.run(2);
    assert!(p.board(ME).contains(&"Illusionary Forces"), "{}", p.log());
    assert_eq!(p.zone(ape), Zone::Exile, "{}", p.log());
}

#[test]
fn artifacts_and_creatures_pay_for_waterbend() {
    let mut p = with(&["Island", "Island", "Lotus Petal"]);
    let bender = p.field(ME, &["Foggy Swamp Vinebender", "Grizzly Bears"])[0];
    p.moves(ME, &["use Foggy Swamp Vinebender"]);
    p.run(1);
    assert_eq!(p.game.snap(bender).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn foraging_takes_cards_or_food() {
    let mut p = with(&["Swamp", "Swamp"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    let grave = p.put(ME, Zone::Graveyard, &["Forest", "Forest", "Forest"]);
    p.hand(ME, &["Feed the Cycle"]);
    p.moves(ME, &["cast Feed the Cycle", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
    assert!(grave.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
}

#[test]
fn unspent_mana_can_stay() {
    for (enchantment, left) in [(None, 0), (Some("Upwelling"), 1)] {
        let mut p = Position::new();
        let forest = p.field(ME, &["Forest"])[0];
        p.field(ME, enchantment.as_slice());
        let mana = Mana { kind: 4, snow: false, source: p.game.snap(forest), spec: None };
        p.game.player_mut(ME).pool.push(mana);
        p.run(1);
        assert_eq!(p.game.player(ME).mana(), [0, 0, 0, 0, left, 0]);
    }
}
