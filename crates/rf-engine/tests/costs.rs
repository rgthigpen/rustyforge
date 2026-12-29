//! Ways to pay that Forge's AI never or hardly ever chooses. The outcomes are what the Java code does;
//! the rest of paying is checked by `tools/lockstep.sh`.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use rf_engine::PlayerId;
use rf_engine::rules::{CounterKind, Zone};
use rf_engine::state::Mana;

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
    for (how, zone) in [(" with Buyback", Zone::Hand), ("", Zone::Graveyard)] {
        let mut p = with(&["Island"; 6]);
        let muse = p.hand(ME, &["Whispers of the Muse"])[0];
        p.moves(ME, &[&format!("cast Whispers of the Muse{how}")]);
        p.run(1);
        assert_eq!(p.zone(muse), zone, "{how}\n{}", p.log());
    }
}

#[test]
fn entwine_does_everything() {
    let mut p = with(&["Mountain"; 5]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Barbed Lightning"]);
    p.moves(ME, &["cast Barbed Lightning with Entwine", "you"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, 17), "{}", p.log());
}

/// Entwined, every mode needs its targets (CR 601.2c). Java: `CharmEffect.makeChoices`.
#[test]
fn no_entwine_without_a_target_for_each_mode() {
    let mut p = with(&["Mountain"; 5]);
    p.hand(ME, &["Barbed Lightning"]);
    p.run(1);
    let offered = p.offered.borrow();
    let can = |what: &str| offered.iter().any(|(_, m)| m == what);
    // with a player to target it can be cast, and with no creature around not with entwine
    assert!(can("cast Barbed Lightning") && !can("cast Barbed Lightning with Entwine"), "{offered:?}");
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
        let mana = Mana { kind: 4, snow: false, source: p.game.snap(forest), spec: None, by: ME };
        p.game.player_mut(ME).pool.push(mana);
        p.run(1);
        assert_eq!(p.game.player(ME).mana(), [0, 0, 0, 0, left, 0]);
    }
}

#[test]
fn cards_that_pay_with_themselves() {
    // Transmute finds another card with mana value 2
    let mut p = with(&["Island", "Island", "Island"]);
    let (mixture, bear) = (p.hand(ME, &["Muddle the Mixture"])[0], p.put(ME, Zone::Library, &["Grizzly Bears"])[0]);
    p.moves(ME, &["use Muddle the Mixture", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(mixture), p.zone(bear)), (Zone::Graveyard, Zone::Hand), "{}", p.log());

    // Reinforce is paid by discarding, scavenge by exiling from the graveyard
    let mut p = with(&["Forest", "Forest", "Forest", "Forest"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let triad = p.hand(ME, &["Hunting Triad"])[0];
    let head = p.put(ME, Zone::Graveyard, &["Slitherhead"])[0];
    p.moves(ME, &["use Hunting Triad", "use Slitherhead"]);
    p.run(1);
    assert_eq!((p.zone(triad), p.zone(head)), (Zone::Graveyard, Zone::Exile), "{}", p.log());
    assert_eq!(p.game.snap(bear).counters(&CounterKind::P1P1), 4, "{}", p.log());
}

#[test]
fn each_mode_beyond_the_first_costs_more() {
    let alliance = |lands: &[&str]| {
        let mut p = with(lands);
        p.field(ME, &["Grizzly Bears"]);
        p.hand(ME, &["Blessed Alliance"]);
        p.moves(
            ME,
            &["cast Blessed Alliance", "Target player gains 4 life.", "Untap up to two target creatures.", "me"],
        );
        p.run(1);
        (p.life(ME), tapped(&p, ME))
    };
    assert_eq!(alliance(&["Plains"; 4]), (24, 4));
    // it is taken back if the second mode turns out to be too expensive
    assert_eq!(alliance(&["Plains"; 3]).0, 20);
}

#[test]
fn modes_have_prices_of_their_own() {
    for (mode, paid) in [("2", 1), ("4", 4)] {
        let mut p = with(&["Mountain"; 5]);
        p.field(YOU, &["Craw Wurm"]);
        p.hand(ME, &["Thunder Magic"]);
        let mode = format!("CARDNAME deals {mode} damage to target creature.");
        p.moves(ME, &["cast Thunder Magic", &mode]);
        p.run(1);
        assert_eq!(tapped(&p, ME), paid, "{}", p.log());
    }
}

#[test]
fn counters_can_come_from_any_permanent() {
    let mut p = with(&["Power Conduit", "Dreadship Reef"]);
    let reef = p.game.battlefield[1];
    let storage = CounterKind::Named("STORAGE".into());
    p.game.card_mut(reef).counters.push((storage.clone(), 2));
    p.moves(ME, &["use Power Conduit"]);
    p.run(1);
    assert_eq!(p.game.snap(reef).counters(&storage), 1, "{}", p.log());
}

#[test]
fn one_of_several_additional_costs() {
    // without a Dragon only the mana is left
    for (lands, dead) in [(&["Swamp"][..], false), (&["Swamp", "Swamp"][..], true)] {
        let mut p = with(lands);
        let bear = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Caustic Exhale"]);
        if dead {
            p.moves(ME, &["cast Caustic Exhale"]);
        }
        p.run(1);
        assert_eq!(p.zone(bear) == Zone::Graveyard, dead, "{}", p.log());
    }
}

#[test]
fn mana_abilities_with_other_costs() {
    // the Ironworks sacrifices artifacts, itself included, as often as necessary
    let mut p = with(&["Krark-Clan Ironworks", "Lotus Petal", "Gruul Signet"]);
    p.hand(ME, &["Frogmite", "Krark-Clan Ironworks"]);
    p.moves(ME, &["cast Krark-Clan Ironworks"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Krark-Clan Ironworks"), "{}", p.log());

    // Bog Witch needs {B} and a card to discard
    let mut p = with(&["Swamp", "Swamp"]);
    p.field(ME, &["Bog Witch"]);
    p.hand(ME, &["Murderous Cut", "Forest"]);
    p.put(ME, Zone::Graveyard, &["Forest"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Murderous Cut", "Grizzly Bears", "Forest"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
}

#[test]
fn storage_lands_make_as_much_as_chosen() {
    let mut p = with(&["Dreadship Reef", "Swamp", "Island"]);
    let reef = p.game.battlefield[0];
    let storage = CounterKind::Named("STORAGE".into());
    p.game.card_mut(reef).counters.push((storage.clone(), 4));
    p.hand(ME, &["Illusionary Forces"]);
    p.moves(ME, &["cast Illusionary Forces"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Illusionary Forces"), "{}", p.log());
    assert!(p.game.snap(reef).counters(&storage) < 4, "{}", p.log());
}

#[test]
fn what_a_filter_leaves_over_pays_for_the_rest() {
    // the Battery has to make {U}{U}{U}, one for the Signet and two that are left with its {R}{G}
    let mut p = with(&["Blue Mana Battery", "Gruul Signet"]);
    let battery = p.game.battlefield[0];
    p.game.card_mut(battery).counters.push((CounterKind::Named("CHARGE".into()), 2));
    p.hand(ME, &["Illusionary Forces"]);
    p.moves(ME, &["cast Illusionary Forces"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Illusionary Forces"), "{}", p.log());
}

#[test]
fn mana_like_that_of_other_cards() {
    // the Pool can make {R} because the Mountain can, so that two can be cast
    let mut p = with(&["Reflecting Pool", "Mountain"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());

    // the Grafstone makes {G} because of the Bears and nothing else
    let mut p = with(&["Corrupted Grafstone"]);
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
    let hand = p.hand(ME, &["Pouncing Jaguar", "Shock"]);
    p.moves(ME, &["cast Pouncing Jaguar"]);
    p.run(1);
    assert_eq!((p.zone(hand[0]), p.zone(hand[1])), (Zone::Battlefield, Zone::Hand), "{}", p.log());
}

#[test]
fn a_land_sacrificed_for_mana_was_still_tapped_for_it() {
    // {B}{G} from the Crevice, which is gone by then, and two more from the Festival
    let mut p = with(&["Geothermal Crevice", "Market Festival"]);
    let (crevice, festival) = (p.game.battlefield[0], p.game.battlefield[1]);
    p.game.card_mut(festival).attached_to = Some(crevice);
    p.hand(ME, &["Illusionary Forces"]);
    p.moves(ME, &["cast Illusionary Forces"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Illusionary Forces"), "{}", p.log());
    assert_eq!((p.zone(crevice), p.zone(festival)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
}

#[test]
fn cards_exiled_to_pay_for_a_spell_stay_with_the_permanent() {
    let mut p = with(&["Island", "Island"]);
    let grave = p.put(ME, Zone::Graveyard, &["Shock", "Forest", "Forest", "Forest"]);
    p.hand(ME, &["Ethereal Forager"]);
    p.moves(ME, &["cast Ethereal Forager", "attack Ethereal Forager", "yes", "Shock"]);
    p.run(3);
    assert_eq!((p.zone(grave[0]), p.zone(grave[1])), (Zone::Hand, Zone::Exile), "{}", p.log());
}

#[test]
fn mana_for_abilities_pays_for_mana_abilities_too() {
    // {C}{C} twice from the Trilobite: one for the Egg's {B}, two for the rest
    let mut p = with(&["Cryptic Trilobite", "Golden Egg", "Forsworn Paladin"]);
    let (trilobite, paladin) = (p.game.battlefield[0], p.game.battlefield[2]);
    p.game.card_mut(trilobite).counters.push((CounterKind::P1P1, 2));
    p.moves(ME, &["use Forsworn Paladin", "Forsworn Paladin"]);
    p.run(1);
    assert!(p.log().contains("activates Forsworn Paladin"), "{}", p.log());
    assert!(!p.board(ME).contains(&"Golden Egg"), "{}", p.log());
    assert_eq!(p.zone(paladin), Zone::Battlefield);
}

#[test]
fn equipping_can_cost_less_for_the_target() {
    // {4}, less {1} for each color of what is equipped, which is only known once that is chosen
    let mut p = with(&["Forest", "Forest", "Forest", "Dragonfire Blade", "Grizzly Bears"]);
    p.moves(ME, &["use Dragonfire Blade", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 3, "{}", p.log());
}

#[test]
fn echo_is_due_again_after_a_change_of_control() {
    let mut p = with(&["Island", "Island", "Island", "Island"]);
    let jaguar = p.field(YOU, &["Pouncing Jaguar"])[0];
    p.game.card_mut(jaguar).new_since_upkeep = false;
    p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Pouncing Jaguar"]);
    p.run(1);
    assert_eq!(p.game.card(jaguar).controller, ME, "{}", p.log());
    // nothing makes {G} for it at the next upkeep
    p.run(2);
    assert_eq!(p.zone(jaguar), Zone::Graveyard, "{}", p.log());
}

#[test]
fn ward_does_not_counter_what_special_mana_protects() {
    // nobody can pay for the ward, but Boseiju's mana keeps the spell from being countered
    for (land, dies) in [("Swamp", false), ("Boseiju, Who Shelters All", true)] {
        let mut p = with(&["Swamp", land]);
        let giant = p.field(YOU, &["Warded Bear"])[0];
        p.hand(ME, &["Bitter Word"]);
        p.moves(ME, &["cast Bitter Word", "Warded Bear"]);
        p.run(1);
        assert_eq!(p.zone(giant) == Zone::Graveyard, dies, "{}", p.log());
    }
}

#[test]
fn some_abilities_are_for_anyone() {
    let mut p = with(&["Forest", "Forest", "Forest"]);
    let hydra = p.field(YOU, &["Feral Hydra"])[0];
    p.game.card_mut(hydra).counters.push((CounterKind::P1P1, 1));
    p.moves(ME, &["use Feral Hydra"]);
    p.run(1);
    assert_eq!((p.game.snap(hydra).counters(&CounterKind::P1P1), tapped(&p, ME)), (2, 3), "{}", p.log());
}

#[test]
fn other_ways_to_cast_cost_less_or_more_too() {
    // flashback for {4}{R}, less {1} from the Electromancer
    let mut p = with(&["Mountain"; 4]);
    p.field(ME, &["Goblin Electromancer"]);
    let bolt = p.put(ME, Zone::Graveyard, &["Firebolt"])[0];
    p.moves(ME, &["cast Firebolt with Flashback", "you"]);
    p.run(1);
    assert_eq!((p.zone(bolt), p.life(YOU)), (Zone::Exile, 18), "{}", p.log());
}

#[test]
fn effects_change_costs_like_permanents_do() {
    // {2}{R}{R}, less {1} for the one Wizard, but only for the next spell
    let mut p = with(&["Mountain"; 6]);
    p.field(ME, &["Kaza, Roil Chaser"]);
    p.hand(ME, &["Stoke the Flames", "Stoke the Flames"]);
    p.moves(ME, &["use Kaza, Roil Chaser", "main2", "cast Stoke the Flames", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (16, 4), "{}", p.log());
}

#[test]
fn an_additional_cost_can_be_one_of_two() {
    // behold a Dragon, or pay {1}
    for (cost, lands) in [("Behold<1/Dragon>", 1), ("1", 2)] {
        let mut p = with(&["Swamp", "Swamp"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Caustic Exhale", "Astral Dragon"]);
        p.moves(ME, &["cast Caustic Exhale", cost, "Grizzly Bears"]);
        p.run(1);
        assert_eq!((p.zone(bears), tapped(&p, ME)), (Zone::Graveyard, lands), "{}", p.log());
    }
}

#[test]
fn every_other_player_can_gain_life_for_a_spell() {
    let mut p = with(&["Forest"]);
    p.hand(ME, &["Skyshroud Cutter"]);
    p.moves(ME, &["cast Skyshroud Cutter with AltCost"]);
    p.run(1);
    assert_eq!((p.life(YOU), tapped(&p, ME)), (25, 0), "{}", p.log());
    assert!(p.board(ME).contains(&"Skyshroud Cutter"));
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
fn spectacle_works_from_exile() {
    // exiled by a trigger as it deals damage, and then cast for {R} instead of {2}{R}
    let mut p = with(&["Mountain", "Lightning, Security Sergeant"]);
    let spell = p.put(ME, Zone::Library, &["Light Up the Stage"])[0];
    let library = &mut p.game.player_mut(ME).library;
    library.retain(|id| *id != spell);
    library.insert(0, spell);
    let moves = ["attack Lightning, Security Sergeant", "main2", "cast Light Up the Stage with Spectacle"];
    p.moves(ME, &moves);
    p.run(1);
    assert_eq!((p.zone(spell), tapped(&p, ME)), (Zone::Graveyard, 2), "{}", p.log());
}

#[test]
fn what_a_permission_costs_is_lost_with_a_choice_of_costs() {
    // Forge asks for no sacrifice then, whoever casts the spell; see `spell_costs`
    for (spell, left) in [("Caustic Exhale", true), ("Shock", false)] {
        let mut p = with(&["Swamp", "Swamp", "Mountain", "Into the Pit"]);
        p.field(YOU, &["Grizzly Bears"]);
        let card = p.put(ME, Zone::Library, &[spell])[0];
        let library = &mut p.game.player_mut(ME).library;
        library.retain(|id| *id != card);
        library.insert(0, card);
        p.moves(ME, &[&format!("cast {spell}"), "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(card), Zone::Graveyard, "{}", p.log());
        assert_eq!(p.board(ME).contains(&"Into the Pit"), left, "{}", p.log());
    }
}
