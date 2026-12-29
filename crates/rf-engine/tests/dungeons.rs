//! Dungeons, the initiative and incubating.

mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::{CounterKind, Zone};

const LANDS: &[&str] = &["Plains", "Plains", "Plains", "Swamp", "Swamp"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

/// Java: `VentureEffect.ventureIntoDungeon`. The last room is only left once its ability is gone.
#[test]
fn a_dungeon_is_walked_room_by_room_and_then_completed() {
    let mut p = with_lands();
    p.field(ME, &["Delver", "Dungeon Crawler"]);
    let tunnels = "Mine Tunnels — You gain 100 life.  (Leads to: Temple of Dumathoin)";
    for choice in ["Lost Mine of Phandelver", tunnels, "nothing to choose"] {
        p.moves(ME, &["use Delver", choice]);
        p.run(2);
    }
    // each room once, and one more for the dungeon
    assert_eq!(p.life(ME), 20 + 1 + 100 + 1000 + 1, "{}", p.log());
    assert!(p.game.cards_in(Zone::Command).is_empty());
    assert_eq!(p.game.player(ME).completed.len(), 1);
}

/// Java: `Player.createInitiativeEffect`.
#[test]
fn the_initiative_leads_into_the_undercity_and_can_be_taken() {
    let mut p = with_lands();
    p.hand(ME, &["Claimant"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["cast Claimant"]);
    p.run(1);
    assert_eq!((p.game.initiative, p.life(ME)), (Some(ME), 21), "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    // they enter a dungeon of their own
    assert_eq!((p.game.initiative, p.life(ME), p.life(YOU)), (Some(YOU), 19, 21), "{}", p.log());
    p.run(2);
    // their next room comes with their upkeep
    assert_eq!((p.life(ME), p.life(YOU)), (19, 31), "{}", p.log());
}

#[test]
fn incubators_enter_with_counters_and_can_be_transformed() {
    let mut p = with_lands();
    p.hand(ME, &["Egg Layer"]);
    p.moves(ME, &["cast Egg Layer", "use Incubator Token"]);
    p.run(1);
    let eggs: Vec<_> = p.game.battlefield.iter().copied().filter(|id| p.game.card(*id).token).collect();
    assert_eq!(p.board(ME)[..2], ["Incubator Token", "Phyrexian Token"]);
    let seen: Vec<_> = eggs.iter().map(|id| (p.game.name(*id), p.game.card(*id).now.power)).collect();
    assert_eq!(seen, [("Phyrexian Token", 2), ("Incubator Token", 0)], "{}", p.log());
    assert!(eggs.iter().all(|id| p.game.snap(*id).counters(&CounterKind::P1P1) == 2));
}

// --- copies ---

/// CR 616.1c: it becomes a copy first, and then enters the way that what it copies does.
/// Java: `ReplacementLayer.Copy` comes before `Other`.
#[test]
fn a_clone_enters_like_what_it_copies() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Forest"]);
    p.field(YOU, &["Growing Hydra"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "yes"]);
    p.run(1);
    let card = p.game.card(clone);
    assert_eq!((p.game.name(clone), card.now.power, card.now.toughness), ("Growing Hydra", 3, 3), "{}", p.log());
    assert!(p.game.snap(clone).types().has_subtype("Rogue"));
    // and it stays one
    p.moves(ME, &["use Growing Hydra"]);
    p.run(2);
    assert_eq!((p.game.name(clone), p.life(ME)), ("Growing Hydra", 21), "{}", p.log());
}

/// What the copied card chooses as it enters is chosen for the copy as well.
#[test]
fn a_clone_devours_like_what_it_copies() {
    let mut p = with_lands();
    p.field(ME, &["Island", "Forest", "Grizzly Bears"]);
    p.field(YOU, &["Gorger Wurm"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "yes", "Gorger Wurm", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.game.name(clone), p.game.card(clone).now.power), ("Gorger Wurm", 6), "{}", p.log());
}

/// Java: `CardType.sanisfySubtypes`, which takes away the types that only creatures have.
#[test]
fn a_clone_without_card_types_keeps_only_fitting_subtypes() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    let likeness = p.hand(ME, &["Idle Likeness"])[0];
    p.moves(ME, &["cast Idle Likeness", "yes"]);
    p.run(1);
    let card = p.game.snap(likeness);
    assert_eq!(p.game.name(likeness), "Grizzly Bears", "{}", p.log());
    assert!(!card.types().has_subtype("Bear") && card.types().is(rf_cards::CoreType::Artifact));
}

#[test]
fn a_clone_that_copies_nothing_is_itself() {
    let mut p = with_lands();
    p.field(ME, &["Island"]);
    p.field(YOU, &["Growing Hydra"]);
    let clone = p.hand(ME, &["Body Double"])[0];
    p.moves(ME, &["cast Body Double", "no"]);
    p.run(1);
    assert_eq!(p.zone(clone), Zone::Graveyard, "{}", p.log());
}

/// Java: `SacrificeEffect.removeCandidates` keeps what is the only one of its kind for that kind.
#[test]
fn as_many_kinds_as_possible_are_sacrificed() {
    let mut p = with_lands();
    let iron = p.field(YOU, &["Iron Bear"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Triple Doom"]);
    p.moves(ME, &["cast Triple Doom"]);
    p.run(1);
    assert_eq!((p.zone(iron), p.zone(bear)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    let lands = p.game.battlefield.iter().filter(|id| p.game.card(**id).controller == YOU).count();
    assert_eq!(lands, LANDS.len() - 1);
}

/// Java: `CopySpellAbilityEffect.resetFirstTargetOnCopy` gives the new target to every part of the
/// spell that has targets, not only to the first.
#[test]
fn a_copy_for_each_creature_aims_all_of_the_spell_at_it() {
    let mut p = with_lands();
    let own = p.field(ME, &["Grizzly Bears", "Iron Bear"]);
    let other = p.field(YOU, &["Growing Hydra"])[0];
    p.field(ME, &["Echo Chamber"]);
    p.hand(ME, &["Mixed Blessing"]);
    p.moves(ME, &["cast Mixed Blessing", "Grizzly Bears", "Growing Hydra"]);
    p.run(1);
    let counters = |id| p.game.snap(id).counters(&CounterKind::P1P1);
    let seen = [own[0], own[1], other].map(|id| (counters(id), p.zone(id)));
    // the hydra is hit by its own copy and then by the spell, which is one too many
    let there = Zone::Battlefield;
    assert_eq!(seen, [(1, there), (1, there), (0, Zone::Graveyard)], "{}", p.log());
    let hits = |name: &str| p.log().matches(&format!("Mixed Blessing deals 1 damage to {name}")).count();
    assert_eq!([hits("Grizzly Bears"), hits("Iron Bear"), hits("Growing Hydra")], [0, 1, 2], "{}", p.log());
}

// --- smaller things ---

/// Java: `CardFactoryUtil.addTriggerAbility` and `addStaticAbility` for `Decayed`.
#[test]
fn a_decayed_creature_cannot_block_and_attacks_once() {
    let mut p = with_lands();
    let bear = p.field(ME, &["Rotting Bear"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["attack Rotting Bear"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.life(YOU)), (Zone::Graveyard, 18), "{}", p.log());
}

#[test]
fn living_metal_is_a_creature_in_your_turn() {
    let mut p = with_lands();
    p.field(ME, &["Steel Cart"]);
    p.moves(ME, &["attack Steel Cart"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_permanent_can_have_the_chosen_color() {
    let mut p = with_lands();
    let golem = p.hand(ME, &["Painted Golem"])[0];
    p.moves(ME, &["cast Painted Golem", "red"]);
    p.run(1);
    assert_eq!(p.game.card(golem).rules.colors, rf_cards::mana::Colors::from_name("red").unwrap(), "{}", p.log());
}

/// X is decided when the ability resolves, and what it does knows that number.
#[test]
fn x_in_the_cost_of_a_trigger() {
    let mut p = with_lands();
    p.hand(ME, &["Pious Blast"]);
    p.moves(ME, &["cast Pious Blast", "yes", "3"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
}

/// Java: `BalanceEffect`.
#[test]
fn balance_leaves_everyone_as_much_as_the_one_with_the_least() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    let yours = p.field(YOU, &["Grizzly Bears", "Craw Wurm", "Growing Hydra"]);
    p.hand(ME, &["Even Scales"]);
    let before = p.game.player(YOU).hand.len();
    p.moves(ME, &["cast Even Scales"]);
    p.run(1);
    let left = yours.iter().filter(|id| p.zone(**id) == Zone::Battlefield).count();
    assert_eq!((p.zone(mine), left), (Zone::Battlefield, 1), "{}", p.log());
    assert!(p.game.player(YOU).hand.len() <= before, "{}", p.log());
}

#[test]
fn an_opponent_blights_a_creature_of_their_own() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    let yours = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Creeping Blight"]);
    p.moves(ME, &["cast Creeping Blight"]);
    p.run(1);
    assert_eq!((p.zone(mine), p.zone(yours)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

#[test]
fn an_attacker_can_be_blocked_by_an_effect() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.field(YOU, &["Wall of Mist"]);
    p.moves(ME, &["attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn adamant_wants_three_mana_of_one_color() {
    let mut p = with_lands();
    p.field(ME, &["Plains", "Plains", "Plains"]);
    let paladin = p.hand(ME, &["Loyal Paladin"])[0];
    p.moves(ME, &["cast Loyal Paladin"]);
    p.run(1);
    let spent = p.game.card(paladin).spent.clone();
    let most = (0..5).map(|k| spent.iter().filter(|m| m.kind == k).count()).max();
    let wanted = i32::from(most >= Some(3));
    assert_eq!(p.game.snap(paladin).counters(&CounterKind::P1P1), wanted, "{}", p.log());
}

#[test]
fn a_static_ability_looks_at_the_top_of_the_library() {
    for (top, power) in [("Grizzly Bears", 4), ("Forest", 1)] {
        let mut p = with_lands();
        let oracle = p.field(ME, &["Night Oracle"])[0];
        // more than one, in case one is drawn
        for card in p.put(ME, Zone::Library, &[top, top, top]) {
            let library = &mut p.game.player_mut(ME).library;
            library.retain(|c| *c != card);
            library.insert(0, card);
        }
        p.run(1);
        assert_eq!(p.game.card(oracle).now.power, power);
    }
}

#[test]
fn only_creatures_without_abilities_count_as_such() {
    let mut p = with_lands();
    let field = p.field(ME, &["Plain Pride", "Grizzly Bears", "Growing Hydra"]);
    p.run(1);
    let power = |id| p.game.card(id).now.power;
    assert_eq!((power(field[1]), power(field[2])), (4, 1));
}

/// An activated ability is one, also if it only costs mana. Java: `Card.hasNoAbilities`.
#[test]
fn an_ability_that_costs_only_mana_is_one() {
    let mut p = with_lands();
    let field = p.field(ME, &["Plain Pride", "Flame Spirit"]);
    p.run(1);
    assert_eq!(p.game.card(field[1]).now.power, 2);
}

/// Java: `Trigger.meetsRequirementsOnTriggeredObjects`.
#[test]
fn increment_compares_the_mana_with_power_and_toughness() {
    for (spell, counters) in [("Pious Blast", 0), ("Grizzly Bears", 1)] {
        let mut p = with_lands();
        let cuboid = p.field(ME, &["Growing Cuboid"])[0];
        p.field(ME, &["Forest", "Forest"]);
        p.hand(ME, &[spell]);
        p.moves(ME, &[&format!("cast {spell}")]);
        p.run(1);
        assert_eq!(p.game.snap(cuboid).counters(&CounterKind::P1P1), counters, "{}", p.log());
    }
}

/// Java: `AirbendEffect`. The owner can cast the card for {2}.
#[test]
fn what_was_airbent_can_be_cast_for_two_by_its_owner() {
    let mut p = with_lands();
    p.field(YOU, &["Forest", "Forest"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Gust Away"]);
    p.moves(ME, &["cast Gust Away", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    p.moves(YOU, &["cast Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
}

/// What an `ImmediateTrigger` does can still be about the event that led to it.
#[test]
fn a_reflexive_trigger_knows_who_was_damaged() {
    let mut p = with_lands();
    p.field(ME, &["Piercing Ninja"]);
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    let yours = p.field(YOU, &["Iron Bear"])[0];
    p.moves(ME, &["attack Piercing Ninja", "yes"]);
    p.run(1);
    assert_eq!((p.zone(mine), p.zone(yours)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

/// CR 702.155. Java: `CardFactoryUtil` for `Read ahead`.
#[test]
fn a_saga_that_reads_ahead_skips_chapters() {
    let mut p = with_lands();
    p.hand(ME, &["Hasty Chronicle"]);
    p.moves(ME, &["cast Hasty Chronicle", "2"]);
    p.run(1);
    assert_eq!(p.life(ME), 30, "{}", p.log());
    p.run(2);
    assert_eq!(p.life(ME), 130, "{}", p.log());
}

fn tired_turtle(next: u32) -> Position {
    let mut p = with_lands();
    p.field(ME, &["Tired Turtle"]);
    p.moves(ME, &["attack Tired Turtle"]);
    p.run(next);
    p.moves(ME, &["attack Tired Turtle"]);
    p.run(1);
    p
}

#[test]
fn a_creature_can_remember_the_last_turn_it_attacked_in() {
    let p = tired_turtle(4);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened")]
fn it_cannot_attack_in_the_turn_after_that() {
    tired_turtle(2);
}

#[test]
fn a_condition_can_be_about_the_card_that_moved() {
    for (victim, life) in [("Grizzly Bears", 20), ("Brittle Giant", 21)] {
        let mut p = with_lands();
        p.field(ME, &["Mourning Bear", "Mountain"]);
        p.field(YOU, &[victim]);
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", victim]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

/// Java: `ControlSpellEffect`.
#[test]
fn a_permanent_spell_enters_for_whoever_controls_it() {
    let mut p = with_lands();
    let bear = p.hand(YOU, &["Rotting Bear"])[0];
    p.hand(ME, &["Thieving Fog"]);
    p.run(1);
    p.moves(YOU, &["cast Rotting Bear"]);
    p.moves(ME, &["respond", "cast Thieving Fog", "Rotting Bear"]);
    p.run(1);
    assert_eq!((p.zone(bear), p.game.card(bear).controller), (Zone::Battlefield, ME), "{}", p.log());
}

/// CR 723. Java: `ControlPlayerEffect`.
#[test]
fn a_controlled_player_plays_as_told_for_one_turn() {
    let mut p = with_lands();
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Mind Reins"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Mind Reins", "you"]);
    p.run(1);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert_eq!(p.game.who_decides(YOU), usize::from(ME.0));
    p.run(1);
    assert_eq!(p.game.who_decides(YOU), usize::from(YOU.0));
}

#[test]
fn a_player_with_protection_from_everything_takes_no_damage() {
    let mut p = with_lands();
    p.hand(ME, &["Golden Band"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Golden Band"]);
    p.run(1);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    p.run(1);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(ME), 14, "{}", p.log());
}

/// Java: `PlayerProperty`, `withMore...Than`.
#[test]
fn players_are_compared_by_what_they_control() {
    for (field, life) in [(&["Grizzly Bears"][..], 17), (&[][..], 20)] {
        let mut p = with_lands();
        p.field(YOU, field);
        p.hand(ME, &["Land Envy"]);
        p.moves(ME, &["cast Land Envy"]);
        p.run(1);
        assert_eq!((p.life(ME), p.life(YOU)), (20, life), "{}", p.log());
    }
}

/// CR 702.150.
#[test]
fn compleated_walkers_enter_with_less_loyalty_for_life_paid() {
    for (lands, loyalty, life) in [(&["Swamp", "Swamp"][..], 5, 20), (&["Plains"][..], 3, 18)] {
        let mut p = Position::new();
        p.field(ME, lands);
        let walker = p.hand(ME, &["Fading Walker"])[0];
        p.moves(ME, &["cast Fading Walker"]);
        p.run(1);
        assert_eq!((p.game.snap(walker).counters(&CounterKind::Loyalty), p.life(ME)), (loyalty, life), "{}", p.log());
    }
}

/// All three of them, although only two are what the card asks for: Java loses what comes after a dot there.
/// A recorded game with Voracious Dragon shows it.
#[test]
fn what_was_devoured_can_be_counted() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Iron Bear", "Craw Wurm"]);
    p.hand(ME, &["Hungry Wurm"]);
    p.moves(ME, &["cast Hungry Wurm", "Grizzly Bears", "Iron Bear", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
}

#[test]
fn creatures_that_convoked_a_spell_are_known() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Choir of Helpers"]);
    p.moves(ME, &["cast Choir of Helpers"]);
    p.run(1);
    let grown = bears.iter().filter(|id| p.game.snap(**id).counters(&CounterKind::P1P1) == 1).count();
    assert_eq!(grown, 4, "{}", p.log());
}

/// Java: `ChooseNumberEffect` with `Secretly`.
#[test]
fn numbers_chosen_in_secret_are_compared_afterwards() {
    let mut p = with_lands();
    p.hand(ME, &["Wheel of Guesses"]);
    p.moves(ME, &["cast Wheel of Guesses", "4"]);
    p.moves(YOU, &["7"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (21, 13), "{}", p.log());
}

/// Java: `CountersPutEffect` with `DividedAsYouChoose` and without targets.
#[test]
fn counters_can_be_divided_without_targets() {
    let mut p = with_lands();
    let field = p.field(ME, &["Grizzly Bears", "Iron Bear"]);
    p.hand(ME, &["Scattered Blessing"]);
    p.moves(ME, &["cast Scattered Blessing", "Grizzly Bears", "Iron Bear", "2"]);
    p.run(1);
    let counters = |id| p.game.snap(id).counters(&CounterKind::P1P1);
    assert_eq!((counters(field[0]), counters(field[1])), (2, 3), "{}", p.log());
}

/// Java: `GameEntityCounterTable`. What is remembered is how many there were going to be.
#[test]
fn an_effect_can_stop_at_a_number_of_counters() {
    let mut p = with_lands();
    let toy = p.field(ME, &["Wound Up Toy"])[0];
    p.moves(ME, &["use Wound Up Toy"]);
    p.run(1);
    assert_eq!((p.game.card(toy).now.power, p.life(ME)), (4, 25), "{}", p.log());
}

#[test]
fn a_delayed_trigger_can_remember_the_numbers_of_its_source() {
    let mut p = with_lands();
    p.field(ME, &["Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.hand(YOU, &["Draining Wisdom"]);
    p.moves(ME, &["cast Craw Wurm"]);
    p.moves(YOU, &["respond", "cast Draining Wisdom", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(YOU)), (Zone::Graveyard, 20), "{}", p.log());
    p.run(1);
    assert_eq!(p.life(YOU), 26, "{}", p.log());
}

#[test]
fn being_exiled_is_an_event_of_its_own() {
    let mut p = with_lands();
    let watcher = p.field(ME, &["Exile Watcher"])[0];
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Gust Away"]);
    p.moves(ME, &["cast Gust Away", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.game.snap(watcher).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

/// Java: `LifeExchangeVariantEffect`.
#[test]
fn life_can_be_exchanged_with_toughness() {
    let mut p = with_lands();
    let tree = p.field(ME, &["Tree of Trades"])[0];
    p.moves(ME, &["use Tree of Trades"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.card(tree).now.toughness), (13, 20), "{}", p.log());
}

/// Java: `CardDamageTable.triggerExcessDamage`.
#[test]
fn more_damage_than_needed_is_an_event() {
    let mut p = with_lands();
    p.field(ME, &["Overkill Cheerer", "Mountain"]);
    p.field(YOU, &["Exile Watcher"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Exile Watcher"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

#[test]
fn every_token_that_is_created_is_an_event() {
    let mut p = with_lands();
    p.field(ME, &["Token Counter", "Mountain"]);
    p.hand(ME, &["Krenko's Command"]);
    p.moves(ME, &["cast Krenko's Command"]);
    p.run(1);
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

#[test]
fn getting_energy_and_exhausting_an_ability_are_events() {
    let mut p = with_lands();
    p.field(ME, &["Energy Siphon", "Exhaust Fan"]);
    p.moves(ME, &["use Energy Siphon"]);
    p.run(1);
    assert_eq!(p.life(ME), 33, "{}", p.log());
}

/// Java: `WrappedAbility.resolve`, `ResolvingCheck`.
#[test]
fn a_state_trigger_changes_the_enchantment_once() {
    let mut p = with_lands();
    let hound = p.field(ME, &["Lurking Hound"])[0];
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.run(1);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    let card = p.game.snap(hound);
    assert!(card.types().is(rf_cards::CoreType::Creature), "{}", p.log());
    assert!(!card.types().is(rf_cards::CoreType::Enchantment));
    assert_eq!(p.log().matches("Lurking Hound triggers").count(), 1, "{}", p.log());
}

#[test]
fn x_paid_for_a_trigger_is_known_to_the_trigger_that_it_makes() {
    let mut p = with_lands();
    let pup = p.field(ME, &["Eager Pup"])[0];
    p.hand(ME, &["Rotting Bear"]);
    p.moves(ME, &["cast Rotting Bear", "yes", "3"]);
    p.run(1);
    assert_eq!(p.game.snap(pup).counters(&CounterKind::P1P1), 3, "{}", p.log());
}

#[test]
fn the_top_card_of_another_library_can_be_played_if_something_allows_it() {
    let mut p = with_lands();
    p.field(ME, &["Borrowed Library"]);
    for card in p.put(YOU, Zone::Library, &["Shock"]) {
        let library = &mut p.game.player_mut(YOU).library;
        library.retain(|c| *c != card);
        library.insert(0, card);
    }
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// CR 616.1: what exiles a card instead of its own rule is as good as that, but nothing comes of it.
#[test]
fn its_controller_chooses_why_an_adventure_is_exiled() {
    let silent = "If a card or token would be put into a graveyard from anywhere, exile it instead.";
    for (choice, again) in [("Adventure", true), (silent, false)] {
        let mut p = with_lands();
        p.field(ME, &["Silent Grave", "Grizzly Bears", "Mountain", "Mountain", "Mountain"]);
        let knight = p.hand(ME, &["Rimrock Knight"])[0];
        p.moves(ME, &["cast Boulder Rush", choice]);
        p.run(1);
        assert_eq!(p.zone(knight), Zone::Exile, "{}", p.log());
        assert_eq!(p.game.card(knight).adventurer.is_some(), again, "{}", p.log());
    }
}

#[test]
fn damage_is_prevented_by_what_was_paid_before() {
    for (paid, left) in [("2", 20), ("1", 19), ("0", 18)] {
        let mut p = with_lands();
        p.field(ME, &["Paid Leak"]);
        p.moves(ME, &[paid, "yes"]);
        p.run(1);
        assert_eq!(p.life(ME), left, "{}", p.log());
    }
}

/// CR 614.12: how something enters depends on what it will be.
#[test]
fn the_type_chosen_for_a_card_decides_how_it_enters() {
    for (kind, counters) in [("Bear", 1), ("Elf", 0)] {
        let mut p = with_lands();
        p.field(ME, &["Bear Trainer"]);
        let golem = p.hand(ME, &["Fitting Golem"])[0];
        p.moves(ME, &["cast Fitting Golem", kind]);
        p.run(1);
        assert_eq!(p.game.snap(golem).counters(&CounterKind::P1P1), counters, "{}", p.log());
    }
}

/// Java: `StaticAbilityCantAttackBlock` and `Combat.getDefendingPlayerRelatedTo`.
#[test]
fn the_controller_of_an_attacked_planeswalker_is_the_defending_player() {
    let mut p = with_lands();
    p.field(ME, &["Shy Toad"]);
    let walker = p.field(YOU, &["Fading Walker"])[0];
    p.game.card_mut(walker).counters = vec![(CounterKind::Loyalty, 5)];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["attack Shy Toad at Fading Walker"]);
    p.run(1);
    assert_eq!(p.game.snap(walker).counters(&CounterKind::Loyalty), 3, "{}", p.log());
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

/// CR 605.1a
#[test]
fn a_loyalty_ability_that_makes_mana_uses_the_stack() {
    let mut p = with_lands();
    p.field(ME, &["Jace's Torch"]);
    let walker = p.field(ME, &["Fading Walker"])[0];
    p.game.card_mut(walker).counters = vec![(CounterKind::Loyalty, 5)];
    let torch = |a: &std::sync::Arc<rf_engine::rules::Activated>| a.text.contains("Add {R}");
    p.run(1);
    let rules = &p.game.card(walker).rules;
    assert!(rules.activated.iter().filter(|a| torch(a)).all(|a| a.loyalty && !a.is_mana));
    assert_eq!(rules.activated.iter().filter(|a| torch(a)).count(), 1);
}

/// Both are destroyed, but umbra armor only once, and then at that moment.
#[test]
fn umbra_armor_saves_a_creature_when_everything_is_destroyed() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let umbra = p.hand(ME, &["Hyena Umbra"])[0];
    let other = p.field(ME, &["Jace's Torch"])[0];
    p.hand(ME, &["Great Fall"]);
    p.moves(ME, &["cast Hyena Umbra", "cast Great Fall"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(umbra)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    let gone = &p.game.player(ME).graveyard;
    let at = |id| gone.iter().position(|c| *c == id);
    assert!(at(umbra) < at(other), "{gone:?} {}", p.log());
}

/// Java: `Player.getSearchableLibrary`.
#[test]
fn searching_a_library_can_be_forbidden_or_limited() {
    // where the bears are in the library, and whether they are found
    for (shelves, at, found) in [
        ("Grizzly Bears", 6, true),
        ("Closed Shelves", 0, false),
        ("Short Shelves", 6, false),
        ("Short Shelves", 3, true),
    ] {
        let mut p = with_lands();
        p.field(ME, &["Map Reader"]);
        p.field(YOU, &[shelves, "Nosy Archivist"]);
        let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
        let library = &mut p.game.player_mut(ME).library;
        library.retain(|c| *c != bears);
        library.insert(at, bears);
        p.moves(ME, &["use Map Reader", "Grizzly Bears"]);
        // nothing is drawn in the first turn
        p.run(1);
        assert_eq!(p.zone(bears) == Zone::Hand, found, "{shelves} {at} {}", p.log());
        let searched = shelves != "Closed Shelves";
        assert_eq!(p.life(YOU), 20 + i32::from(searched), "{shelves} {}", p.log());
    }
}

#[test]
fn a_creature_is_tapped_by_whoever_controls_the_effect() {
    let mut p = with_lands();
    p.field(ME, &["Cold Sentry"]);
    let theirs = p.field(YOU, &["Cold Sentry", "Grizzly Bears"]);
    p.hand(ME, &["Freeze"]);
    p.moves(ME, &["cast Freeze", "Grizzly Bears"]);
    p.run(1);
    assert!(p.game.card(theirs[1]).tapped, "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (21, 20), "{}", p.log());
    // nobody taps what attacks
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (21, 20), "{}", p.log());
}

/// The second trigger has an X of its own, which is about the spell: `matchesValidParam` with the cast card.
#[test]
fn triggers_know_how_much_mana_was_spent_on_a_spell() {
    for (card, gained) in [("Great Fall", 0), ("Fitting Golem", 1)] {
        let mut p = with_lands();
        p.field(ME, &["Big Spender"]);
        p.hand(ME, &[card]);
        let cast = format!("cast {card}");
        p.moves(ME, &[&cast]);
        p.run(1);
        assert_eq!(p.life(ME), 20 + gained, "{}", p.log());
    }
}

#[test]
fn an_effect_can_depend_on_how_often_its_ability_was_activated() {
    for (times, there) in [(3, true), (4, false)] {
        let mut p = with_lands();
        let whelp = p.field(ME, &["Hot Whelp"])[0];
        p.moves(ME, &vec!["use Hot Whelp"; times]);
        p.run(1);
        assert_eq!(p.zone(whelp) == Zone::Battlefield, there, "{}", p.log());
    }
}

#[test]
fn a_dragon_counts_if_it_was_shown_or_there_when_the_spell_was_cast() {
    for (field, hand, gained) in [(true, false, 1), (false, true, 1), (false, false, 0)] {
        let mut p = with_lands();
        p.hand(ME, &["Dragon Orator"]);
        if field {
            p.field(ME, &["Hot Whelp"]);
        }
        if hand {
            p.put(ME, Zone::Hand, &["Hot Whelp"]);
        }
        p.moves(ME, &["cast Dragon Orator", "yes"]);
        p.run(1);
        assert_eq!(p.life(ME), 20 + gained, "{field} {hand} {}", p.log());
    }
}

#[test]
fn each_player_chooses_one_of_their_creatures_and_one_of_the_others() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears", "Big Spender", "Cold Sentry"]);
    let theirs = p.field(YOU, &["Fitting Golem", "Shy Toad", "Cold Sentry"]);
    p.hand(ME, &["Mutual Void"]);
    p.moves(ME, &["cast Mutual Void", "Grizzly Bears", "Fitting Golem"]);
    p.moves(YOU, &["Fitting Golem", "Big Spender"]);
    p.run(1);
    let there =
        |ids: &[rf_engine::state::CardId]| ids.iter().map(|id| p.zone(*id) == Zone::Battlefield).collect::<Vec<_>>();
    assert_eq!((there(&mine), there(&theirs)), (vec![false, false, true], vec![false, true, true]), "{}", p.log());
}

#[test]
fn a_creature_to_take_can_be_chosen_without_a_target() {
    let mut p = with_lands();
    let theirs = p.field(YOU, &["Grizzly Bears", "Shy Toad"]);
    p.hand(ME, &["Chosen Thief"]);
    p.moves(ME, &["cast Chosen Thief", "Shy Toad"]);
    p.run(1);
    let who: Vec<_> = theirs.iter().map(|id| p.game.card(*id).controller).collect();
    assert_eq!(who, [YOU, ME], "{}", p.log());
}

#[test]
fn flanking_shrinks_blockers_without_it() {
    for (blocker, dies) in [("Grizzly Bears", true), ("Flanking Knight", false)] {
        let mut p = with_lands();
        let knight = p.field(ME, &["Flanking Knight"])[0];
        let blocks = p.field(YOU, &[blocker])[0];
        p.moves(ME, &["attack Flanking Knight"]);
        let block = format!("{blocker} blocks Flanking Knight");
        p.moves(YOU, &[&block]);
        p.run(1);
        assert_eq!(p.zone(blocks), Zone::Graveyard, "{}", p.log());
        assert_eq!(p.zone(knight) == Zone::Battlefield, dies, "{}", p.log());
    }
}

/// Java: `MagicStack.add`, for abilities that do not use the stack as well.
#[test]
fn a_mana_ability_is_activated_like_any_other() {
    let mut p = Position::new();
    p.field(ME, &["Mana Watcher", "Free Spark"]);
    p.hand(ME, &["Flanking Knight"]);
    p.moves(ME, &["cast Flanking Knight"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

#[test]
fn odd_or_even_is_chosen_for_mana_values() {
    for (choice, gone) in [("odd", [true, false]), ("even", [false, true])] {
        let mut p = with_lands();
        // three and two
        let creatures = p.field(YOU, &["Fitting Golem", "Grizzly Bears"]);
        p.hand(ME, &["Odd Purge"]);
        p.moves(ME, &["cast Odd Purge", choice]);
        p.run(1);
        assert_eq!([0, 1].map(|i| p.zone(creatures[i]) == Zone::Graveyard), gone, "{}", p.log());
    }
}

#[test]
fn who_controlled_something_as_it_entered_is_remembered() {
    let mut p = with_lands();
    p.field(ME, &["Welcoming Dean", "Grizzly Bears"]);
    let golem = p.hand(ME, &["Fitting Golem"])[0];
    p.moves(ME, &["cast Fitting Golem", "main2", "use Welcoming Dean"]);
    p.run(1);
    let with: Vec<_> = p.game.battlefield.iter().filter(|id| !p.game.card(**id).counters.is_empty()).collect();
    assert_eq!(with, [&golem], "{}", p.log());
}

#[test]
fn the_same_counters_go_on_something_else() {
    let mut p = with_lands();
    let mimic = p.field(ME, &["Counter Mimic", "Grizzly Bears"])[0];
    p.hand(ME, &["Two Gifts"]);
    p.moves(ME, &["cast Two Gifts", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.snap(mimic).counters(&CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn excess_damage_is_remembered_for_the_turn() {
    for (blocker, gained) in [("Grizzly Bears", 1), ("Dragon Orator", 1), ("Overkill Brute", 0)] {
        let mut p = with_lands();
        p.field(ME, &["Overkill Brute"]);
        p.field(YOU, &[blocker]);
        p.moves(ME, &["attack Overkill Brute"]);
        let block = format!("{blocker} blocks Overkill Brute");
        p.moves(YOU, &[&block]);
        p.run(1);
        assert_eq!(p.life(ME), 20 + gained, "{}", p.log());
    }
}

#[test]
fn a_permanent_knows_what_was_spent_on_the_spell_it_was() {
    for (card, gained) in [("Fitting Golem", 1), ("Map Reader", 0)] {
        let mut p = with_lands();
        p.field(ME, &["Cheap Cascade"]);
        p.hand(ME, &[card]);
        let cast = format!("cast {card}");
        p.moves(ME, &[&cast]);
        p.run(1);
        assert_eq!(p.life(ME), 20 + gained, "{}", p.log());
    }
}

#[test]
fn a_delayed_trigger_can_wait_for_a_remembered_player() {
    let mut p = with_lands();
    let seed = p.field(ME, &["Titan Seed"])[0];
    p.hand(ME, &["Great Fall"]);
    p.moves(ME, &["cast Great Fall"]);
    p.run(2);
    assert_eq!(p.zone(seed), Zone::Graveyard, "{}", p.log());
    p.run(1);
    assert_eq!(p.zone(seed), Zone::Battlefield, "{}", p.log());
}

/// The only opponent is the defending player, even if nothing attacks any more.
#[test]
fn myriad_knows_whom_a_creature_attacked_that_was_removed_from_combat() {
    let mut p = with_lands();
    p.field(ME, &["Many Faces"]);
    p.field(YOU, &["Still Maze"]);
    p.moves(ME, &["attack Many Faces"]);
    p.moves(YOU, &["respond", "use Still Maze"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Many Faces").count(), 1, "{}", p.log());
}

/// Java: `Count$Random` in `AbilityUtils.xCount` draws again for toughness.
#[test]
fn a_number_at_random_is_drawn_every_time() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..20 {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed);
        let elephant = p.hand(ME, &["Odd Elephant"])[0];
        p.moves(ME, &["cast Odd Elephant"]);
        p.run(1);
        let now = &p.game.card(elephant).now;
        assert!((3..=7).contains(&now.power) && (3..=7).contains(&now.toughness), "{}", p.log());
        seen.insert((now.power, now.toughness));
    }
    assert!(seen.len() > 5 && seen.iter().any(|(power, toughness)| power != toughness), "{seen:?}");
}

/// Java: `TriggerAbilityTriggered`.
#[test]
fn an_ability_that_triggers_can_be_countered_unless_its_controller_pays() {
    for (pays, life) in [("yes", 19), ("no", 20)] {
        let mut p = with_lands();
        p.field(YOU, &["Stern Proctor"]);
        p.hand(ME, &["Welcome Bolt"]);
        p.moves(ME, &["cast Welcome Bolt", "you", pays]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{pays} {}", p.log());
    }
}

#[test]
fn an_ability_that_triggers_can_be_copied_with_its_targets() {
    let mut p = with_lands();
    p.field(ME, &["Echoing Fish"]);
    p.hand(ME, &["Welcome Bolt"]);
    p.moves(ME, &["cast Welcome Bolt", "you", "yes", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 18), "{}", p.log());
}

#[test]
fn only_the_last_chapter_is_the_last_one() {
    let mut p = with_lands();
    p.field(ME, &["Final Page"]);
    p.hand(ME, &["Short Saga"]);
    p.moves(ME, &["cast Short Saga"]);
    p.run(1);
    assert_eq!(p.life(ME), 21, "{}", p.log());
    p.run(2);
    assert_eq!(p.life(ME), 27, "{}", p.log());
}

/// Java: `MakeCardEffect` works out the position again for every card.
#[test]
fn cards_that_are_made_each_get_their_own_place_in_a_library() {
    let mut apart = 0;
    for seed in 0..10 {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed);
        p.hand(ME, &["Desert Maker"]);
        p.moves(ME, &["cast Desert Maker"]);
        p.run(1);
        let library = &p.game.player(ME).library;
        let at: Vec<_> = (0..library.len()).filter(|i| p.game.name(library[*i]) == "Grizzly Bears").collect();
        assert_eq!(at.len(), 3, "{}", p.log());
        apart += usize::from(at[2] - at[0] > 2);
    }
    assert!(apart > 5, "{apart} of 10 are not next to each other");
}

#[test]
fn an_exploited_creature_is_measured_as_it_was() {
    // whose toughness is four, and one that has three
    let mut p = with_lands();
    p.field(ME, &["Many Faces"]);
    let theirs = p.field(YOU, &["Stern Proctor", "Dragon Orator"]);
    p.hand(ME, &["Grim Profaner"]);
    p.moves(ME, &["cast Grim Profaner", "yes", "Many Faces"]);
    p.run(1);
    let there = |i: usize| p.zone(theirs[i]) == Zone::Battlefield;
    assert_eq!((there(0), there(1)), (false, true), "{}", p.log());
}

/// Java: `ChangeTargetsEffect` with `RandomTarget$`, for triggered abilities as well: `MagicStack.add`.
#[test]
fn targets_can_be_chosen_again_at_random() {
    let (mut mine, mut theirs, mut log) = (0, 0, String::new());
    for seed in 0..12 {
        let mut p = with_lands();
        // neighbouring seeds begin alike
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.field(YOU, &["Grip of Doubt"]);
        p.hand(ME, &["Welcome Bolt"]);
        p.moves(ME, &["cast Welcome Bolt", "you"]);
        p.run(1);
        assert_eq!(p.life(ME) + p.life(YOU), 39, "{}", p.log());
        log = p.log();
        mine += 20 - p.life(ME);
        theirs += 20 - p.life(YOU);
    }
    assert!(mine > 1 && theirs > 1, "{mine} {theirs} {log}");
}

#[test]
fn one_target_of_an_ability_can_be_drawn_to_something_else() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer"]);
    let skite = p.field(YOU, &["Lightning Skite"])[0];
    p.moves(ME, &["use Prodigal Sorcerer", "you"]);
    p.moves(YOU, &["respond", "use Lightning Skite"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(skite).damage), (20, 0), "{}", p.log());
    assert!(p.log().contains("deals 1 damage to Lightning Skite"), "{}", p.log());
}

#[test]
fn something_can_add_to_the_copies_of_a_spell() {
    for (staff, life) in [(false, 16), (true, 14)] {
        let mut p = with_lands();
        if staff {
            p.field(ME, &["Second Staff"]);
        }
        p.field(ME, &["Mountain", "Island", "Island"]);
        p.hand(ME, &["Shock", "Twincast"]);
        p.moves(ME, &["cast Shock", "you", "cast Twincast", "you", "you"]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

/// Java: `AbilityKey.CardLKI` of `TriggerChangesZone`.
#[test]
fn a_permanent_knows_where_it_came_from() {
    let mut p = with_lands();
    p.hand(ME, &["Library Homunculus", "Open Library"]);
    p.put(ME, Zone::Library, &["Library Homunculus"]);
    p.moves(ME, &["cast Library Homunculus", "cast Open Library", "Library Homunculus"]);
    p.run(1);
    assert_eq!(p.life(ME), 24, "{}", p.log());
}

#[test]
fn what_enters_counts_what_was_there_before() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Many Faces"]);
    p.field(YOU, &["Grizzly Bears"]);
    let ooze = p.hand(ME, &["Late Ooze"])[0];
    p.moves(ME, &["cast Late Ooze"]);
    p.run(1);
    assert_eq!(p.game.snap(ooze).counters(&CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn a_spell_remembers_the_graveyards_from_when_it_was_cast() {
    let mut p = with_lands();
    p.put(ME, Zone::Graveyard, &["Shock", "Grizzly Bears", "Shock"]);
    p.hand(ME, &["Grave Tally"]);
    p.moves(ME, &["cast Grave Tally"]);
    p.run(1);
    assert_eq!(p.life(ME), 23, "{}", p.log());
}

#[test]
fn a_permanent_knows_that_evidence_was_collected() {
    for (collects, life) in [("yes", 22), ("no", 20)] {
        let mut p = with_lands();
        p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
        p.hand(ME, &["Curious Inspector"]);
        p.moves(ME, &["cast Curious Inspector", collects, "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

#[test]
fn any_number_of_counters_can_be_removed() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let kinds = [(CounterKind::P1P1, 3), (CounterKind::Named("OIL".into()), 2)];
    p.game.card_mut(bears).counters = kinds.to_vec();
    p.hand(ME, &["Counter Shadow"]);
    // a kind that was chosen is not offered again, so the oil is the only one that is left to choose
    p.moves(ME, &["cast Counter Shadow", "P1P1", "2", "1"]);
    p.run(1);
    let left = |kind: &CounterKind| p.game.snap(bears).counters(kind);
    assert_eq!((left(&kinds[0].0), left(&kinds[1].0)), (1, 1), "{}", p.log());
    assert_eq!(p.life(ME), 23, "{}", p.log());
}

#[test]
fn two_creatures_exchange_their_power() {
    let mut p = with_lands();
    let faces = p.field(ME, &["Grizzly Bears"])[0];
    let monk = p.field(YOU, &["Serene Monk"])[0];
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["Serene Monk blocks Grizzly Bears"]);
    p.run(1);
    // two from what had none, and none back
    assert_eq!((p.zone(faces), p.game.card(monk).now.power), (Zone::Graveyard, 0), "{}", p.log());
    assert!(p.log().contains("Serene Monk deals 2 damage"), "{}", p.log());
}

#[test]
fn everything_of_an_opponent_on_the_stack_can_be_countered() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Deep Silence"]);
    p.moves(ME, &["cast Shock", "you", "use Prodigal Sorcerer", "you"]);
    p.moves(YOU, &["respond", "cast Deep Silence"]);
    p.run(1);
    assert!(p.life(YOU) >= 19, "{}", p.log());
    assert!(p.log().contains("is countered"), "{}", p.log());
}

#[test]
fn a_color_can_be_chosen_at_random() {
    let mut p = with_lands();
    let dragon = p.field(ME, &["Random Dragon"])[0];
    p.moves(ME, &["use Random Dragon"]);
    p.run(1);
    assert_eq!(p.game.card(dragon).rules.colors.count(), 1, "{}", p.log());
}

/// Java: `MagicStack.addAllTriggeredAbilitiesToStack` takes the triggers about abilities that triggered
/// last, whoever has them.
#[test]
fn triggers_about_triggers_go_on_the_stack_after_them() {
    let mut p = with_lands();
    p.field(ME, &["Strict Judge"]);
    p.field(YOU, &["Strict Judge"]);
    p.hand(ME, &["Welcome Bolt"]);
    p.moves(ME, &["cast Welcome Bolt", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    let log = p.log();
    let first = |what: &str| log.find(what).unwrap_or_else(|| panic!("{what}: {log}"));
    assert!(first("Welcome Bolt triggers") < first("Strict Judge triggers"), "{log}");
}

/// Java: `MagicStack.hasFizzled`, for a copy of an ability that never got on the stack for lack of a target.
#[test]
fn a_copy_without_the_target_it_needs_does_nothing() {
    let mut p = with_lands();
    p.field(YOU, &["Copying Spawn"]);
    p.hand(ME, &["Spell Catcher"]);
    p.moves(ME, &["cast Spell Catcher"]);
    p.run(1);
    assert!(p.log().contains("you copies Spell Catcher"), "{}", p.log());
    assert!(p.log().contains("has no legal target left"), "{}", p.log());
}

/// Each counter is removed once. Java's `CountersRemoveEffect.removeAnyType` takes one away from what can be chosen and not
/// all of a kind (`Multiset.remove`), so that the kind is offered again and what is said counts again.
#[test]
fn a_kind_of_counter_cannot_be_chosen_again() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(bears).counters = vec![(CounterKind::P1P1, 3)];
    p.hand(ME, &["Counter Shadow"]);
    // three, and not two and one that are not there any more
    p.moves(ME, &["cast Counter Shadow", "3", "2", "1"]);
    p.run(1);
    assert_eq!(p.game.snap(bears).counters(&CounterKind::P1P1), 0, "{}", p.log());
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("offered again")), "{}", p.log());
}

/// Java: `MakeCardEffect` does not sort the players that `getDefinedPlayers` gives it.
#[test]
fn cards_are_made_for_the_first_player_first() {
    let mut p = with_lands();
    p.hand(YOU, &["Sand Harbinger"]);
    p.field(YOU, &["Plains"]);
    p.moves(YOU, &["cast Sand Harbinger"]);
    p.run(2);
    let log = p.log();
    let first = |what: &str| log.find(what).unwrap_or_else(|| panic!("{what}: {log}"));
    assert!(first("me makes a card") < first("you makes a card"), "{log}");
}

/// Turns a card face up with mana from this creature only.
fn face_up_with(agent: &str) -> Position {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", agent]);
    let goat = p.hand(ME, &["Battering Craghorn"])[0];
    p.moves(ME, &["cast Battering Craghorn with FaceDown", "main2", "special TurnUp Battering Craghorn"]);
    p.run(1);
    assert_eq!(p.game.card(goat).now.power, 3, "{}", p.log());
    p
}

/// Java: `AbilityManaPart.meetsManaRestrictions` with `Static.` and what the special action is for.
#[test]
fn mana_can_be_kept_for_special_actions() {
    let p = face_up_with("Sleeper Agent");
    assert!(p.log().contains("face up"), "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened")]
fn mana_for_doors_turns_nothing_face_up() {
    face_up_with("Door Agent");
}

/// Java: `TargetRestrictions.getAllCandidates` goes through the players in the order of the game, so the same
/// random number means the same player in whoever's turn it is.
#[test]
fn players_are_chosen_at_random_in_the_order_of_the_game() {
    let target = |seed: u64, who| {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed as i64 * 7_919_000_011);
        p.field(who, &["Grip of Doubt"]);
        p.game.active = who;
        p.hand(who, &["Welcome Bolt"]);
        p.moves(who, &["cast Welcome Bolt", "you"]);
        p.run(1);
        p.life(ME) < p.life(YOU)
    };
    for seed in 0..8 {
        assert_eq!(target(seed, ME), target(seed, YOU), "{seed}");
    }
}

/// CR 115.5: no ability is its own target. Java's `SpellAbility.canTargetSpellAbility` does not recognize a triggered
/// ability in its wrapper, so that every candidate comes up for some random number there: the ability that changes the
/// target, the triggered ability itself, and what it targets now. Here the triggered ability itself does not.
#[test]
fn a_triggered_ability_cannot_become_its_own_target_by_chance() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.field(ME, &["Prodigal Sorcerer"]);
        p.field(YOU, &["Grip of Doubt"]);
        p.hand(YOU, &["Restless Skite"]);
        p.moves(ME, &["use Prodigal Sorcerer", "you"]);
        p.moves(YOU, &["respond", "cast Restless Skite"]);
        p.run(1);
        for line in p.log().lines().filter(|l| l.starts_with("an ability of Restless Skite now targets")) {
            seen.insert(line.to_owned());
        }
    }
    assert!(!seen.is_empty() && !seen.iter().any(|l| l.ends_with("an ability of Restless Skite")), "{seen:?}");
}

/// Java: `SetChosenMode$` in `ChooseGenericEffect`, and `ChosenMode` in `CardProperty`.
#[test]
fn a_siege_only_has_the_ability_that_was_chosen() {
    for (mode, life) in [("Khans", 21), ("Dragons", 25)] {
        let mut p = with_lands();
        p.hand(ME, &["Small Siege"]);
        p.moves(ME, &["cast Small Siege", mode]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{mode}: {}", p.log());
    }
}

/// Java: `Storied` in `CardFactoryUtil`: three artifacts, legendary permanents or Sagas.
#[test]
fn three_historic_permanents_make_an_enduring_story() {
    for (others, life) in [(&["Ornithopter"][..], 20), (&["Ornithopter", "Ornithopter"][..], 23)] {
        let mut p = with_lands();
        p.field(ME, &["Story Dwarf"]);
        p.field(ME, others);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

#[test]
fn an_enduring_story_stays_for_the_rest_of_the_game() {
    let mut p = with_lands();
    p.field(ME, &["Story Dwarf", "Ornithopter"]);
    let last = p.field(ME, &["Ornithopter"])[0];
    let sleepy = p.field(ME, &["Sleepy Dwarf"])[0];
    p.game.card_mut(sleepy).tapped = true;
    p.run(1);
    assert!(p.game.player(ME).standing.storied && p.game.card(sleepy).tapped, "{}", p.log());
    p.game.card_mut(last).rules = std::sync::Arc::clone(&p.game.card(sleepy).rules);
    p.run(2);
    assert_eq!((p.life(ME), p.game.card(sleepy).tapped), (26, false), "{}", p.log());
}

/// Java: `AtRandom$` in `ChooseCardNameEffect` with `ChooseFromList$`, and `MakeCardEffect` with `ChosenName`.
#[test]
fn a_token_can_be_a_copy_of_one_of_several_cards_at_random() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..30 {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.hand(ME, &["Any Of Three"]);
        p.moves(ME, &["cast Any Of Three"]);
        p.run(1);
        let made: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).collect();
        assert_eq!(made.len(), 1, "{}", p.log());
        seen.insert(p.game.name(*made[0]).to_owned());
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

#[test]
fn an_effect_can_be_chosen_at_random() {
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..20 {
        let mut p = with_lands();
        p.game.rng = rf_engine::rng::JavaRandom::new(seed * 7_919_000_011);
        p.hand(ME, &["Any Of Two Things"]);
        p.moves(ME, &["cast Any Of Two Things"]);
        p.run(1);
        seen.insert(p.life(ME));
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [21, 25]);
}
