//! Mana that is made, spent or lost in unusual ways, and costs that Forge's AI hardly ever pays.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_cards::CoreType;
use forge_engine::PlayerId;
use forge_engine::rules::{CounterKind, Zone};
use forge_engine::state::Mana;

fn with(cards: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, cards);
    p
}

fn tapped(p: &Position, player: PlayerId) -> usize {
    p.game.battlefield.iter().map(|id| p.game.card(*id)).filter(|c| c.controller == player && c.tapped).count()
}

#[test]
fn lands_can_make_more_mana() {
    let mut p = with(&["Forest", "Forest", "Mana Reflection"]);
    p.hand(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 2, "{}", p.log());
}

#[test]
fn lands_can_make_other_mana() {
    let mut p = with(&["Forest", "Forest"]);
    let contamination = p.field(YOU, &["Contamination"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Bitter Word", "Grizzly Bears"]);
    p.moves(ME, &["cast Bitter Word", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), tapped(&p, ME)), (Zone::Graveyard, 2), "{}", p.log());
    assert_eq!(p.zone(contamination), Zone::Battlefield);
}

#[test]
fn mana_can_be_spent_as_if_it_had_any_color() {
    let mut p = with(&["Chromatic Orrery"]);
    p.hand(ME, &["Stoke the Flames"]);
    p.moves(ME, &["cast Stoke the Flames", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (16, 1), "{}", p.log());
}

#[test]
fn mana_can_stay_and_become_colorless() {
    let mut p = with(&["Forest", "Kruphix, God of Horizons"]);
    let source = p.game.snap(p.game.battlefield[0]);
    p.game.player_mut(ME).pool.push(Mana { kind: 4, snow: false, source, spec: None });
    p.run(1);
    let kinds: Vec<_> = p.game.player(ME).pool.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [5], "{}", p.log());
}

#[test]
fn firebending_pays_for_spells_in_combat() {
    let mut p = with(&["Firebending Student"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["attack Firebending Student", "cast Shock", "you"]);
    p.run(1);
    // 2 from Shock, and prowess makes the student 2/3
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    assert!(p.game.player(ME).pool.is_empty());
}

#[test]
fn x_is_chosen_when_a_trigger_is_paid_for() {
    let mut p = with(&["Flameblast Dragon", "Mountain", "Mountain", "Mountain", "Mountain"]);
    p.moves(ME, &["attack Flameblast Dragon", "you", "yes", "2"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (13, 4), "{}", p.log());
}

#[test]
fn some_costs_are_paid_without_asking() {
    let mut p = with(&["Forest", "Forest", "Grave Peril"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert!(!p.board(ME).contains(&"Grave Peril"), "{}", p.log());
    assert!(!p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn a_cost_can_be_paid_several_times() {
    let mut p = with(&["Plains"; 7]);
    p.hand(ME, &["Intrepid Adversary"]);
    p.moves(ME, &["cast Intrepid Adversary", "yes", "2"]);
    p.run(1);
    let id = *p.game.battlefield.iter().find(|id| p.game.name(**id) == "Intrepid Adversary").unwrap();
    assert_eq!(p.game.snap(id).counters(&CounterKind::Named("VALOR".into())), 2, "{}", p.log());
    assert_eq!((p.game.snap(id).now.power, tapped(&p, ME)), (5, 6), "{}", p.log());
}

#[test]
fn counters_removed_for_a_cost_are_counted() {
    let mut p = Position::new();
    let hydra = p.field(ME, &["Molten Hydra"])[0];
    p.game.card_mut(hydra).counters.push((CounterKind::P1P1, 3));
    p.moves(ME, &["use Molten Hydra", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    assert_eq!(p.game.snap(hydra).counters(&CounterKind::P1P1), 0);
}

#[test]
fn life_can_replace_mana_of_one_color() {
    for (pays, life) in [("yes", 18), ("no", 20)] {
        let mut p = with(&["Forest", "Forest", "Defiler of Vigor"]);
        p.hand(ME, &["Grizzly Bears"]);
        p.moves(ME, &["cast Grizzly Bears", pays]);
        p.run(1);
        let lands = if pays == "yes" { 1 } else { 2 };
        assert_eq!((p.life(ME), tapped(&p, ME)), (life, lands), "{}", p.log());
    }
}

#[test]
fn an_offering_takes_its_mana_cost_off() {
    // {6}{G}{G} less {1}{G}, and in the turn of another player
    let mut p = with(&["Forest"; 6]);
    let snake = p.field(ME, &["Orochi Sustainer"])[0];
    p.hand(ME, &["Patron of the Orochi"]);
    p.run(1);
    p.moves(ME, &["cast Patron of the Orochi with Offering", "Orochi Sustainer"]);
    p.run(1);
    assert_eq!((p.zone(snake), tapped(&p, ME)), (Zone::Graveyard, 6), "{}", p.log());
    assert!(p.board(ME).contains(&"Patron of the Orochi"));
}

#[test]
fn emerge_takes_the_mana_value_off() {
    // {5}{U} less 2
    let mut p = with(&["Island"; 4]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Wretched Gryff"]);
    p.moves(ME, &["cast Wretched Gryff with Emerge", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 4, "{}", p.log());
    assert!(p.board(ME).contains(&"Wretched Gryff") && !p.board(ME).contains(&"Grizzly Bears"));
}

#[test]
fn a_reconfigured_creature_is_only_an_equipment() {
    let mut p = with(&["Mountain"; 4]);
    let blades = p.field(ME, &["Lizard Blades"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Lizard Blades", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    assert_eq!(p.game.card(blades).attached_to, Some(bears));
    assert!(!p.game.card(blades).rules.is(CoreType::Creature));
    p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
    p.hand(YOU, &["Bitter Word"]);
    p.moves(YOU, &["cast Bitter Word", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(blades).attached_to), (Zone::Graveyard, None), "{}", p.log());
    assert!(p.game.card(blades).rules.is(CoreType::Creature));
    assert!(p.game.cards_in(Zone::Command).is_empty());
}

#[test]
fn mana_notices_what_it_is_spent_on() {
    for (card, life) in [("Scaled Nurturer", 22), ("Grizzly Bears", 20)] {
        let mut p = with(&["Forest", "Scaled Nurturer"]);
        p.hand(ME, &[card]);
        p.moves(ME, &[&format!("cast {card}")]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

#[test]
fn a_color_is_chosen_for_the_mana_it_makes() {
    // devotion to green is 2, and to every other color nothing
    let mut p = with(&["Nyx Lotus", "Defiler of Vigor"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "no"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn life_can_be_the_whole_cost() {
    let mut p = with(&["Bolas's Citadel"]);
    p.put(ME, Zone::Library, &["Grizzly Bears"]);
    let top = p.game.player(ME).library.len() - 1;
    p.game.player_mut(ME).library.swap(0, top);
    p.run(0);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn only_the_first_spell_costs_less() {
    let mut p = with(&["Conduit of Ruin", "Forest", "Forest", "Forest"]);
    p.hand(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 3, "{}", p.log());
}

#[test]
fn what_a_trigger_was_paid_with_is_known() {
    let mut p = with(&["Mountain"; 5]);
    p.hand(ME, &["U.S.S. Enterprise-C, Time-Tossed", "Forest", "Island", "Swamp"]);
    p.moves(ME, &["cast U.S.S. Enterprise-C, Time-Tossed", "yes"]);
    p.run(1);
    assert_eq!((p.game.player(ME).drawn, p.game.player(ME).graveyard.len()), (3, 3), "{}", p.log());
}

#[test]
fn what_happens_as_something_enters_can_cost_something() {
    for (pays, power) in [("yes", 9), ("no", 5)] {
        let mut p = with(&["Mountain"; 6]);
        p.put(YOU, Zone::Exile, &["Forest", "Island"]);
        p.hand(ME, &["Ulamog's Despoiler"]);
        p.moves(ME, &["cast Ulamog's Despoiler", pays]);
        p.run(1);
        let id = *p.game.battlefield.last().unwrap();
        assert_eq!(p.game.snap(id).now.power, power, "{}", p.log());
        assert_eq!(p.game.player(YOU).exile.is_empty(), pays == "yes");
    }
}

#[test]
fn the_back_of_a_card_can_enter_attached() {
    let mut p = with(&["Swamp", "Swamp", "Vengeful Strangler"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Bitter Word"]);
    p.moves(ME, &["cast Bitter Word", "Vengeful Strangler", "Grizzly Bears"]);
    p.run(1);
    let grasp = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Strangling Grasp").copied();
    assert_eq!(grasp.and_then(|id| p.game.card(id).attached_to), Some(bears), "{}", p.log());
}

#[test]
fn what_spells_are_given_makes_them_cost_less() {
    // affinity for artifacts, with two of them
    let mut p = with(&["Mountain", "Mountain", "Sami, Wildcat Captain", "Gruul Signet", "Gruul Signet"]);
    p.hand(ME, &["Stoke the Flames"]);
    p.moves(ME, &["cast Stoke the Flames", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (16, 2), "{}", p.log());
}

#[test]
fn a_permanent_that_is_gone_pays_with_the_counters_it_had() {
    let mut p = with(&["Plains", "Plains", "Magnanimous Magistrate", "Grizzly Bears"]);
    let magistrate = p.game.battlefield[2];
    p.game.card_mut(magistrate).counters.push((CounterKind::Named("REPR".into()), 5));
    let source = p.game.snap(magistrate);
    assert_eq!(source.counters(&CounterKind::Named("REPR".into())), 5);
    // both die together
    for id in [magistrate, p.game.battlefield[3]] {
        p.game.card_mut(id).damage = 10;
    }
    p.moves(ME, &["yes"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}
