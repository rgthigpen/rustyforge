//! Mana that is made, spent or lost in unusual ways, and costs that Forge's AI hardly ever pays.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use rf_cards::CoreType;
use rf_engine::PlayerId;
use rf_engine::rules::{CounterKind, Zone};
use rf_engine::state::Mana;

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
    p.game.player_mut(ME).pool.push(Mana { kind: 4, snow: false, source, spec: None, by: ME });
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

fn attach(p: &mut Position, what: &str, to: &str) -> (rf_engine::state::CardId, rf_engine::state::CardId) {
    let find = |p: &Position, name: &str| *p.game.battlefield.iter().find(|id| p.game.name(**id) == name).unwrap();
    let (what, to) = (find(p, what), find(p, to));
    p.game.card_mut(what).attached_to = Some(to);
    (what, to)
}

#[test]
fn a_creature_pays_with_the_equipment_that_gives_the_ability() {
    let mut p = with(&["Leonin Bola", "Grizzly Bears"]);
    let goblin = p.field(YOU, &["Raging Goblin"])[0];
    let (bola, bears) = attach(&mut p, "Leonin Bola", "Grizzly Bears");
    p.moves(ME, &["use Grizzly Bears", "Raging Goblin"]);
    p.run(1);
    assert_eq!(p.game.card(bola).attached_to, None, "{}", p.log());
    assert!(p.game.card(goblin).tapped && p.game.card(bears).tapped);

    let mut p = with(&["Plains", "Plains", "Plains", "Deconstruction Hammer", "Grizzly Bears"]);
    let signet = p.field(YOU, &["Gruul Signet"])[0];
    let (hammer, bears) = attach(&mut p, "Deconstruction Hammer", "Grizzly Bears");
    p.moves(ME, &["use Grizzly Bears", "Gruul Signet"]);
    p.run(1);
    assert_eq!((p.zone(hammer), p.zone(signet)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield);
}

#[test]
fn a_cost_can_be_the_mana_cost_of_a_card() {
    for (pays, zone, lands) in [("yes", Zone::Battlefield, 2), ("no", Zone::Graveyard, 0)] {
        let mut p = with(&["Forest", "Forest", "Forest", "Grizzly Bears"]);
        p.field(YOU, &["Essence Leak"]);
        let (_, bears) = attach(&mut p, "Essence Leak", "Grizzly Bears");
        p.moves(ME, &[pays]);
        p.run(1);
        assert_eq!((p.zone(bears), tapped(&p, ME)), (zone, lands), "{}", p.log());
    }
}

#[test]
fn x_can_be_the_mana_value_of_what_is_exiled() {
    let mut p = with(&["Grizzly Bears"]);
    p.hand(ME, &["Blazing Shoal", "Stoke the Flames", "Shock"]);
    let moves = ["attack Grizzly Bears", "cast Blazing Shoal with AltCost", "4", "Grizzly Bears"];
    p.moves(ME, &moves);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert_eq!(p.game.player(ME).exile.len(), 1);
}

#[test]
fn some_spells_only_take_mana_from_creatures() {
    let mut p = with(&["Forest", "Forest", "Orochi Sustainer", "Orochi Sustainer"]);
    p.hand(ME, &["Myr Superion"]);
    p.moves(ME, &["cast Myr Superion"]);
    p.run(1);
    let lands = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Forest" && p.game.card(**id).tapped);
    assert_eq!((lands.count(), tapped(&p, ME)), (0, 2), "{}", p.log());
}

#[test]
fn triggers_can_be_limited_to_phases() {
    // it only flies if it was crewed in a main phase
    for (when, flies) in [("main1", true), ("upkeep", false)] {
        let mut p = with(&["Mighty Servant of Leuk-o", "Canyon Vaulter", "Grizzly Bears"]);
        let servant = p.game.battlefield[0];
        let mut moves = vec!["use Mighty Servant of Leuk-o", "Canyon Vaulter", "Grizzly Bears"];
        if when == "main1" {
            moves.insert(0, when);
        }
        moves.push("attack Mighty Servant of Leuk-o");
        p.moves(ME, &moves);
        p.run(1);
        let known = p.log().contains("saddles a Mount or crews a Vehicle");
        assert_eq!(known, flies, "{}", p.log());
        assert_eq!((p.life(YOU), p.zone(servant)), (14, Zone::Battlefield));
    }
}

#[test]
fn a_spell_can_cost_less_in_a_phase() {
    for (when, lands) in [("main1", 5), ("end", 3)] {
        let mut p = with(&["Plains", "Swamp", "Swamp", "Swamp", "Swamp"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Closing Statement"]);
        p.moves(ME, &[when, "cast Closing Statement", "Grizzly Bears"]);
        p.run(1);
        assert_eq!((p.zone(bears), tapped(&p, ME)), (Zone::Graveyard, lands), "{}", p.log());
    }
}

#[test]
fn a_spell_knows_whether_its_other_cost_was_paid() {
    // black or green ones, or any
    for (cast, card) in [("cast Graveyard Dig", "Grizzly Bears"), ("cast Graveyard Dig with AltCost", "Raging Goblin")]
    {
        let mut p = with(&["Swamp"; 4]);
        let cards = p.put(ME, Zone::Graveyard, &["Grizzly Bears", "Raging Goblin"]);
        p.hand(ME, &["Graveyard Dig"]);
        p.moves(ME, &[cast, card]);
        p.run(1);
        let back = cards.iter().filter(|id| p.zone(**id) == Zone::Hand).map(|id| p.game.name(*id)).collect::<Vec<_>>();
        assert_eq!(back, [card], "{}", p.log());
    }
}

#[test]
fn attacking_can_cost_a_permanent() {
    for (pays, life) in [("yes", 16), ("no", 20)] {
        let mut p = with(&["Floodtide Serpent", "Glorious Anthem"]);
        p.moves(ME, &["attack Floodtide Serpent", pays]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
        assert_eq!(p.board(ME).contains(&"Glorious Anthem"), pays == "no");
    }
}

#[test]
fn splicing_can_cost_cards() {
    let mut p = with(&["Island", "Swamp"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.put(ME, Zone::Graveyard, &["Forest"; 4]);
    p.hand(ME, &["Reach Through Mists", "Horobi's Whisper"]);
    p.moves(ME, &["cast Reach Through Mists", "Horobi's Whisper", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.player(ME).exile.len()), (Zone::Graveyard, 4), "{}", p.log());
    assert_eq!(tapped(&p, ME), 1);
}

#[test]
fn lands_can_make_more_of_a_chosen_color() {
    // {5} from five lands, and then one Forest is enough for two green mana
    let mut p = with(&["Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Forest"]);
    p.hand(ME, &["Gauntlet of Power", "Grizzly Bears"]);
    p.moves(ME, &["cast Gauntlet of Power", "green", "cast Grizzly Bears"]);
    p.run(1);
    let bears = *p.game.battlefield.last().unwrap();
    assert_eq!(
        (p.game.name(bears), p.game.snap(bears).now.power, tapped(&p, ME)),
        ("Grizzly Bears", 3, 6),
        "{}",
        p.log()
    );
}

#[test]
fn a_new_card_is_still_known_after_it_returned() {
    let mut p = with(&["Swamp", "Swamp", "Mountain"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Presumed Dead", "Shock"]);
    p.moves(ME, &["cast Presumed Dead", "Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert!(p.game.card(bears).marks.suspected, "{}", p.log());
}

#[test]
fn what_was_a_creature_for_a_while_is_none_in_the_graveyard() {
    for (dies, life) in [("Mutavault", 20), ("Grizzly Bears", 21)] {
        let mut p = with(&["Mutavault", "Grizzly Bears", "Mountain", "Mountain"]);
        p.field(YOU, &["Profane Memento"]);
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["use Mutavault", "main2", "cast Shock", dies]);
        p.run(1);
        assert!(!p.board(ME).contains(&dies), "{}", p.log());
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn equipment_that_becomes_a_creature_again_comes_off() {
    let mut p = with(&["Lizard Blades", "Grizzly Bears", "Mountain", "Mountain", "Island", "Island"]);
    let blades = p.game.battlefield[0];
    p.hand(ME, &["Karn's Touch"]);
    p.moves(ME, &["use Lizard Blades", "Grizzly Bears", "main2", "cast Karn's Touch", "Lizard Blades"]);
    p.run(1);
    assert!(p.log().contains("casts Karn's Touch targeting Lizard Blades"), "{}", p.log());
    assert_eq!(p.game.card(blades).attached_to, None, "{}", p.log());
}

#[test]
fn the_top_card_of_another_library_can_be_cast() {
    // with mana of any color
    let mut p = with(&["Forest", "Xanathar, Guild Kingpin"]);
    let spell = p.put(YOU, Zone::Library, &["Shock"])[0];
    let library = &mut p.game.player_mut(YOU).library;
    library.retain(|id| *id != spell);
    library.insert(0, spell);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(spell)), (18, Zone::Graveyard), "{}", p.log());
}

#[test]
fn two_cards_can_offer_the_same_extra_cost() {
    // Silver Knight costs {W}{W}
    let mut p = with(&["Defiler of Faith", "Defiler of Faith"]);
    p.hand(ME, &["Silver Knight"]);
    p.moves(ME, &["cast Silver Knight", "yes", "yes"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Silver Knight"), "{}", p.log());
    assert_eq!(p.life(ME), 16);
}

#[test]
fn the_x_of_a_triggered_ability_is_known_to_what_it_leads_to() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Wildborn Preserver"]);
    let preserver = *p.game.battlefield.last().unwrap();
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "yes", "2"]);
    p.run(1);
    assert_eq!(p.game.snap(preserver).now.power, 4, "{}", p.log());
}

#[test]
fn an_ability_knows_what_gave_it() {
    // it deals the damage, and then returns to the hand
    let mut p = with(&["Razor Boomerang", "Grizzly Bears"]);
    let (boomerang, _) = attach(&mut p, "Razor Boomerang", "Grizzly Bears");
    p.moves(ME, &["use Grizzly Bears", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(boomerang)), (19, Zone::Hand), "{}", p.log());

    // it is gone by then
    let mut p = with(&["Mountain", "Ninja's Kunai", "Grizzly Bears"]);
    let (kunai, _) = attach(&mut p, "Ninja's Kunai", "Grizzly Bears");
    p.moves(ME, &["use Grizzly Bears", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(kunai)), (17, Zone::Graveyard), "{}", p.log());
    assert!(p.log().contains("Ninja's Kunai deals 3 damage"), "{}", p.log());
}

#[test]
fn an_additional_upkeep_comes_after_this_one() {
    // it only triggers in the untap step, and resolves in the upkeep
    let mut p = with(&["The Ninth Doctor", "Xanathar, Guild Kingpin"]);
    let doctor = p.game.battlefield[0];
    p.game.card_mut(doctor).tapped = true;
    p.run(1);
    assert_eq!(p.log().matches("Guild Kingpin triggers").count(), 2, "{}", p.log());
}

#[test]
fn each_giver_gives_its_own_ability() {
    let mut p = with(&["Nettlevine Blight", "Nettlevine Blight", "Forest", "Island"]);
    let cards = p.game.battlefield.clone();
    for id in &cards[..2] {
        p.game.card_mut(*id).attached_to = Some(cards[2]);
    }
    p.run(1);
    // the ability on top sacrifices the Forest and moves its Blight. The other one falls off, so the
    // second ability has nothing to attach any more
    assert_eq!(p.zone(cards[2]), Zone::Graveyard, "{}", p.log());
    assert_eq!((p.zone(cards[0]), p.game.card(cards[1]).attached_to), (Zone::Graveyard, Some(cards[3])), "{}", p.log());
}

#[test]
fn a_copy_knows_what_the_spell_was_cast_for() {
    let mut p = with(&["Swamp", "Swamp", "Mountain", "Mountain"]);
    p.field(YOU, &["Grizzly Bears", "Raging Goblin"]);
    p.put(YOU, Zone::Library, &["Forest"; 4]);
    p.hand(ME, &["Baleful Mastery", "Reverberate"]);
    let moves = ["cast Baleful Mastery with AltCost", "Grizzly Bears", "respond", "cast Reverberate", "Raging Goblin"];
    p.moves(ME, &moves);
    let before = p.game.player(YOU).hand.len();
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), before + 2, "{}", p.log());
}

#[test]
fn a_mana_ability_that_sacrifices_is_not_used_when_the_cost_is_paid_without_it() {
    // 6BB with Phyrexian Tower out: {C} from the Tower pays for generic mana, and nothing is sacrificed for {B}{B}
    // the Tower is first in the order the planner tries sources, and the Graves make {B} just as well
    let mut p = with(&[
        "Phyrexian Tower",
        "Watery Grave",
        "Watery Grave",
        "Karplusan Forest",
        "Karplusan Forest",
        "Karplusan Forest",
        "Karplusan Forest",
        "Karplusan Forest",
    ]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Eight Mana Brute"]);
    p.moves(ME, &["cast Eight Mana Brute"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert!(p.board(ME).contains(&"Eight Mana Brute"), "{}", p.log());
}
