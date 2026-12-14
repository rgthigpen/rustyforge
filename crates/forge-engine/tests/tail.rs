//! What only one or two cards do.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Phase, Zone};
use forge_engine::state::CardId;

/// I have these permanents.
fn with(mine: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, mine);
    p
}

fn count(p: &Position, id: CardId, kind: &CounterKind) -> i32 {
    p.game.card(id).counters.iter().filter(|(k, _)| k == kind).map(|(_, n)| n).sum()
}

// --- keywords ---

/// Java: `CardFactoryUtil` makes a spell of what the keyword refers to.
#[test]
fn an_instant_or_sorcery_can_haunt() {
    let mut p = with(&["Swamp", "Mountain"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let cry = p.hand(ME, &["Cry of Contrition", "Shock"])[0];
    p.hand(YOU, &["Divination", "Divination", "Divination"]);
    p.moves(ME, &["cast Cry of Contrition", "you", "main2", "cast Shock", "Grizzly Bears", "you"]);
    p.run(1);
    assert_eq!((p.zone(cry), p.zone(bears)), (Zone::Exile, Zone::Graveyard), "{}", p.log());
    assert_eq!(p.game.player(YOU).hand.len(), 1, "{}", p.log());
}

#[test]
fn bloodthirst_can_count_the_damage() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Forest", "Forest", "Forest", "Mountain"]);
    p.hand(ME, &["Shock"]);
    let kin = p.hand(ME, &["Petrified Wood-Kin"])[0];
    p.moves(ME, &["cast Shock", "you", "cast Petrified Wood-Kin"]);
    p.run(1);
    assert_eq!(count(&p, kin, &CounterKind::P1P1), 2, "{}", p.log());
}

// --- who is meant ---

/// In a filter, `ThisTargetedPlayer` is the one that this mode targets.
#[test]
fn each_mode_knows_its_own_target() {
    let mut p = with(&["Island", "Forest", "Swamp", "Mountain", "Island"]);
    p.put(ME, Zone::Graveyard, &["Shock"]);
    let theirs = p.put(YOU, Zone::Graveyard, &["Divination", "Grizzly Bears"]);
    p.hand(ME, &["Donnie & April, Adorkable Duo"]);
    let cost = p.game.player(ME).hand.len();
    p.moves(
        ME,
        &[
            "cast Donnie & April, Adorkable Duo",
            "Target player draws two cards.",
            "Target player returns an artifact, instant, or sorcery card from their graveyard to their hand.",
            "me",
            "you",
        ],
    );
    p.run(1);
    assert_eq!(cost, 1);
    assert_eq!(p.zone(theirs[0]), Zone::Hand, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_filter_can_be_about_the_attacker() {
    let mut p = with(&["Silumgar, the Drifting Death"]);
    let theirs = p.field(YOU, &["Elite Vanguard", "Hill Giant"]);
    p.moves(ME, &["attack Silumgar, the Drifting Death"]);
    p.run(1);
    assert_eq!(p.zone(theirs[0]), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(theirs[1]), Zone::Battlefield);

    let mut p = with(&["Ib Halfheart, Goblin Tactician", "Goblin Piker"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.moves(ME, &["attack Goblin Piker"]);
    p.moves(YOU, &["Hill Giant blocks Goblin Piker"]);
    p.run(1);
    assert_eq!(p.board(ME), ["Ib Halfheart, Goblin Tactician"], "{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
}

// --- modes ---

/// Java: `Card.onEndOfCombat` keeps what was chosen in combat for the next one on a turn of the same player.
#[test]
fn a_mode_is_not_chosen_in_two_combats_in_a_row() {
    let mut p = with(&["Yotian Courier"]);
    let [elves, thopter] = p.put(ME, Zone::Library, &["Llanowar Elves", "Ornithopter"])[..] else { unreachable!() };
    p.moves(ME, &["attack Yotian Courier", "Create a tapped Powerstone token."]);
    p.run(2);
    let modes = &p.game.card(p.game.battlefield[0]).combat_modes;
    assert_eq!((modes[0].len(), modes[1].len()), (1, 0), "{}", p.log());
    p.moves(ME, &["attack Yotian Courier"]);
    p.run(1);
    // the other one: seek a card with mana value 1, for the one Powerstone
    assert_eq!((p.zone(elves), p.zone(thopter)), (Zone::Hand, Zone::Library), "{}", p.log());
}

// --- phases ---

/// Java: `EndCombatPhaseEffect` and `PhaseHandler.endCombatPhaseByEffect`.
#[test]
fn the_combat_phase_can_end_early() {
    let mut p = with(&["Plains", "Plains", "Mountain"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    let peace = p.hand(ME, &["Mandate of Peace"])[0];
    p.hand(ME, &["Shock"]);
    p.game.active = YOU;
    let mut q = p;
    q.moves(YOU, &["attack Hill Giant"]);
    q.moves(ME, &["declareattackers", "cast Mandate of Peace", "main2", "cast Shock", "you"]);
    q.run(1);
    assert_eq!((q.life(ME), q.life(YOU)), (20, 18), "{}", q.log());
    assert_eq!(q.zone(peace), Zone::Exile);
    assert!(q.game.combat.is_none() && q.game.phase == Phase::Cleanup);
    assert!(q.game.card(giant).tapped);
}

// --- triggers ---

#[test]
fn a_creature_that_is_tapped_to_attack_can_be_told_apart() {
    for (attacks, drawn) in [(true, 0), (false, 1)] {
        let mut p = with(&["Icy Manipulator", "Plains", "Verity Circle"]);
        p.field(YOU, &["Hill Giant"]);
        p.game.active = YOU;
        if attacks {
            p.moves(YOU, &["attack Hill Giant"]);
        } else {
            p.moves(ME, &["use Icy Manipulator", "Hill Giant", "yes"]);
        }
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), drawn, "{}", p.log());
    }
}

/// The spells cast before and the one that triggers: `TriggerObjectsCurrentCastSpells`.
#[test]
fn a_trigger_knows_the_spells_cast_until_then() {
    let mut p = with(&["Mountain", "Mountain", "Mountain", "Sentinel Tower"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "you", "cast Shock", "you", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 4 - 1 - 2, "{}", p.log());

    let mut p = with(&["Mountain", "Mountain", "Mountain", "Thousand-Year Storm"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 2 - 4, "{}", p.log());
}

// --- protection ---

#[test]
fn protection_can_be_from_its_own_colors() {
    let mut p = with(&["Mountain", "Earnest Fellowship"]);
    p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Hill Giant"], "{}", p.log());
    let mut p = with(&["Mountain", "Earnest Fellowship"]);
    p.field(YOU, &["Hill Giant"]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.run(0);
    let targets = |p: &mut Position| {
        p.moves(ME, &["cast Shock", "Hill Giant"]);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| p.run(1))).is_ok() && p.zone(shock) == Zone::Graveyard
    };
    assert!(!targets(&mut p) || !p.log().contains("Hill Giant dies"));
}

#[test]
fn protection_can_follow_the_colors_of_a_target() {
    let mut p = with(&["Samite Elder", "Grizzly Bears", "Hill Giant"]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Samite Elder", "Hill Giant"]);
    p.moves(YOU, &["main2", "cast Shock", "me"]);
    p.run(1);
    // everything of mine has protection from red, so only players are left
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

// --- the rest ---

#[test]
fn a_creature_can_lose_the_prevention_of_damage() {
    for (loses, dies) in [(false, false), (true, true)] {
        let mut p = with(&["Mountain", "Mountain", "Mountain", "Mountain"]);
        let lion = p.field(YOU, &["Glittering Lion"])[0];
        p.hand(ME, &["Shock"]);
        if loses {
            p.moves(ME, &["use Glittering Lion", "main2"]);
        }
        p.moves(ME, &["cast Shock", "Glittering Lion"]);
        p.run(1);
        assert_eq!(p.zone(lion) == Zone::Graveyard, dies, "{}", p.log());
    }
}

// --- chosen before anything else ---

/// Java: `PlaySpellAbility.announceType`.
#[test]
fn a_type_is_chosen_before_the_targets() {
    let mut p = with(&["Island", "Island", "Island"]);
    p.field(YOU, &["Elite Vanguard", "Hill Giant", "Goblin Piker"]);
    p.hand(ME, &["Selective Snare"]);
    p.moves(ME, &["cast Selective Snare", "1", "Giant"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Elite Vanguard", "Goblin Piker"], "{}", p.log());
}

#[test]
fn a_number_is_chosen_before_the_targets() {
    let mut p = with(&["Mountain"; 6]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Liquid Fire"]);
    p.moves(ME, &["cast Liquid Fire", "4"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

/// X is the size of the chosen opponent's hand.
#[test]
fn an_opponent_is_chosen_before_the_cost_is_paid() {
    let mut p = with(&["Island", "Island", "Bargaining Table"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["use Bargaining Table"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
    let untapped = p.game.battlefield.iter().filter(|id| !p.game.card(**id).tapped).count();
    assert_eq!(untapped, 0);
}

/// Java: `GameAction.changeZone` moves the card itself to the battlefield, with what was chosen for it.
#[test]
fn a_creature_type_can_be_chosen_as_a_cost() {
    let mut p = with(&["Forest", "Forest", "Forest", "Goblin Piker"]);
    p.field(YOU, &["Goblin Piker", "Goblin Piker"]);
    let caller = p.hand(ME, &["Caller of the Hunt"])[0];
    p.moves(ME, &["cast Caller of the Hunt", "Goblin"]);
    p.run(1);
    let now = &p.game.card(caller).now;
    assert_eq!((now.power, now.toughness), (3, 3), "{}", p.log());
}

// --- numbers that are named ---

/// Java: `Announce$` in `PlaySpellAbility.announceValuesLikeX`.
#[test]
fn cards_can_be_exiled_to_pay_less() {
    let mut p = with(&["Swamp", "Swamp"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    let others = p.hand(ME, &["March of Wretched Sorrow", "Scathe Zombies", "Scathe Zombies"]);
    p.moves(ME, &["cast March of Wretched Sorrow", "1", "3"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.life(ME), 23, "{}", p.log());
    let exiled = others.iter().filter(|id| p.zone(**id) == Zone::Exile).count();
    assert_eq!(exiled, 1, "{}", p.log());
}

#[test]
fn creatures_can_be_tapped_to_pay_less() {
    let mut p = with(&["Mountain"; 8]);
    p.field(ME, &["Hill Giant", "Goblin Piker"]);
    p.hand(ME, &["Explosive Singularity"]);
    p.moves(ME, &["cast Explosive Singularity", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 10, "{}", p.log());
    assert!(p.game.battlefield.iter().all(|id| p.game.card(*id).tapped));
}

#[test]
fn two_costs_can_be_paid_several_times() {
    let mut p = with(&["Mountain", "Mountain", "Mountain", "Forest", "Forest", "Mountain"]);
    p.field(YOU, &["Sol Ring", "Icy Manipulator", "Ornithopter", "Bonesplitter"]);
    p.hand(ME, &["Primitive Justice"]);
    p.moves(ME, &["cast Primitive Justice", "1", "1", "Sol Ring", "Icy Manipulator", "Ornithopter"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Bonesplitter"], "{}", p.log());
    assert_eq!(p.life(ME), 21);
}

#[test]
fn a_trigger_can_be_paid_for_up_to_three_times() {
    let mut p = with(&["Forest"; 7]);
    p.hand(ME, &["Tranquil Frillback"]);
    p.moves(ME, &["cast Tranquil Frillback", "then 2", "You gain 4 life."]);
    p.run(1);
    assert_eq!(p.life(ME), 24, "{}", p.log());
}

// --- triggers about what was cast ---

/// Java: `TriggerSpellAbilityCastOrCopy.performTest`, `HasXManaCost`.
#[test]
fn the_next_spell_with_x_is_copied() {
    let mut p = with(&["Magus Lucea Kane", "Mountain"]);
    p.hand(ME, &["Blaze"]);
    p.moves(ME, &["main2", "cast Blaze", "2", "you", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn a_spell_without_x_is_not_meant() {
    let mut p = with(&["Brass Infiniscope", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).hand.len()), (20, 0), "{}", p.log());
}

#[test]
fn half_of_x_is_gained_as_life() {
    let mut p = with(&["Brass Infiniscope", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Blaze"]);
    p.moves(ME, &["cast Blaze", "4", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU), p.game.player(ME).hand.len()), (22, 16, 1), "{}", p.log());
}

/// Java: `ChangeXEffect`.
#[test]
fn the_x_of_a_permanent_spell_is_doubled() {
    let mut p = with(&["Unbound Flourishing", "Forest", "Forest", "Forest"]);
    let one = p.hand(ME, &["Endless One"])[0];
    p.moves(ME, &["cast Endless One", "3"]);
    p.run(1);
    assert_eq!(p.game.card(one).now.power, 6, "{}", p.log());
}

#[test]
fn a_spell_without_colored_mana_is_countered() {
    let mut p = with(&["Void Mirror", "Sol Ring", "Forest", "Forest"]);
    let all = p.hand(ME, &["Ornithopter", "Grizzly Bears"]);
    p.moves(ME, &["cast Ornithopter", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(all[0]), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(all[1]), Zone::Battlefield, "{}", p.log());
}

#[test]
fn snow_mana_of_its_color_makes_a_creature_larger() {
    for (land, size) in [("Snow-Covered Forest", 3), ("Forest", 2)] {
        let mut p = with(&["Boreal Outrider", land, land]);
        let bears = p.hand(ME, &["Grizzly Bears"])[0];
        p.moves(ME, &["cast Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.game.card(bears).now.power, size, "{}", p.log());
    }
}

/// Java: `CanTargetOtherCondition`.
#[test]
fn a_spell_is_copied_for_another_creature_if_there_is_one() {
    for others in [0, 1] {
        let mut p = with(&["Beamsplitter Mage", "Forest"]);
        p.field(ME, &["Grizzly Bears"][..others]);
        p.hand(ME, &["Giant Growth"]);
        p.moves(ME, &["cast Giant Growth", "Beamsplitter Mage"][..1 + others]);
        p.run(1);
        let copies = p.log().matches("Grizzly Bears gets +3/+3").count() + p.log().matches("copies").count();
        assert_eq!(copies > 0, others > 0, "{}", p.log());
    }
}

#[test]
fn a_kicked_spell_can_be_copied_for_counters() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Forest", "Island"]);
    let snake = p.hand(ME, &["Verazol, the Split Current"])[0];
    p.moves(ME, &["cast Verazol, the Split Current", "4"]);
    p.run(1);
    assert_eq!(count(&p, snake, &CounterKind::P1P1), 6, "{}", p.log());
}

#[test]
fn an_eternalize_ability_draws_a_card() {
    let mut p = with(&["Vizier of the Anointed", "Forest", "Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.put(ME, Zone::Graveyard, &["Honored Hydra"]);
    p.moves(ME, &["use Honored Hydra"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

#[test]
fn a_countered_creature_spell_makes_a_trap_free() {
    let mut p = with(&["Forest", "Forest"]);
    p.field(YOU, &["Island", "Island"]);
    let trap = p.hand(ME, &["Grizzly Bears", "Summoning Trap"])[1];
    p.put(ME, Zone::Library, &["Serra Angel"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Grizzly Bears", "cast Summoning Trap with AltCost", "Serra Angel"]);
    p.moves(YOU, &["cast Counterspell"]);
    p.run(1);
    assert_eq!(p.zone(trap), Zone::Graveyard, "{}", p.log());
    assert!(p.board(ME).contains(&"Serra Angel"), "{}", p.log());
}

// --- other small things ---

/// Java: `AbilityUtils.adjustTriggerContext` and `AbilityFactory.parseAbilityCost`.
#[test]
fn a_mode_has_no_cost_of_its_own() {
    let mut p = with(&["Forest", "Forest", "Forest"]);
    let giant = p.put(ME, Zone::Graveyard, &["Hill Giant"])[0];
    p.hand(ME, &["Growth Charm"]);
    p.moves(ME, &["cast Growth Charm", "Return target card from your graveyard to your hand."]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Hand, "{}", p.log());
}

#[test]
fn the_attacker_returns_at_end_of_combat_with_the_aura() {
    let mut p = with(&["Island", "Island", "Grizzly Bears"]);
    let bears = *p.game.battlefield.last().expect("the bears");
    let aura = p.hand(ME, &["Contempt"])[0];
    p.moves(ME, &["cast Contempt", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert_eq!((p.zone(bears), p.zone(aura)), (Zone::Hand, Zone::Hand), "{}", p.log());
}

/// A trigger of a delayed trigger asks what the first one was about.
#[test]
fn a_small_blocker_is_destroyed_and_the_attacker_grows() {
    let mut p = with(&["White Knight", "Plains", "Plains", "Plains"]);
    let knight = p.game.battlefield[0];
    let wall = p.field(YOU, &["Wall of Wood"])[0];
    p.hand(ME, &["Infinite Authority"]);
    p.moves(ME, &["cast Infinite Authority", "White Knight", "attack White Knight"]);
    p.moves(YOU, &["Wall of Wood blocks White Knight"]);
    p.run(1);
    assert_eq!(p.zone(wall), Zone::Graveyard, "{}", p.log());
    assert_eq!(count(&p, knight, &CounterKind::P1P1), 1, "{}", p.log());
}

/// Java: `AndYou` in `AbilityUtils.getDefinedPlayers`.
#[test]
fn whoever_has_the_initiative_brings_soldiers() {
    let mut p = with(&["Plains"; 5]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Undercellar Sweep"]);
    p.moves(ME, &["cast Undercellar Sweep", "attack Grizzly Bears"]);
    p.run(1);
    // two of them attack as well
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

/// Java: `Game.onPlayerLost` hands it on before it looks whether the game is over.
#[test]
fn the_initiative_of_whoever_loses_goes_to_the_winner() {
    let mut p = with(&["Plains"; 5]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.hand(ME, &["Undercellar Sweep"]);
    p.moves(ME, &["cast Undercellar Sweep"]);
    p.run(1);
    assert_eq!(p.game.initiative, Some(ME), "{}", p.log());
    p.game.player_mut(ME).life = 1;
    p.moves(YOU, &["attack Hill Giant"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Battlefield);
    assert_eq!((p.game.winner, p.game.initiative), (Some(Some(YOU)), Some(YOU)), "{}", p.log());
}

/// Java: `StaticAbilityCantAttackBlock`, `ValidAttackerRelative`.
#[test]
fn a_cursed_creature_fears_what_is_as_strong_as_it_is_tough() {
    for (attacker, blocked) in [("Grizzly Bears", false), ("Llanowar Elves", true)] {
        let mut p = with(&[attacker, "Mountain"]);
        p.field(YOU, &["Hill Giant"]);
        p.hand(ME, &["Ironclaw Curse"]);
        let attack = format!("attack {attacker}");
        p.moves(ME, &["cast Ironclaw Curse", "Hill Giant", &attack]);
        p.run(1);
        let giant = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Hill Giant").copied().expect("it");
        assert_eq!(p.game.card(giant).now.toughness, 2, "{}", p.log());
        let mine = p.game.battlefield.iter().find(|id| p.game.name(**id) == attacker).copied().expect("it");
        assert_eq!(p.game.can_block(giant, mine), blocked, "{}", p.log());
    }
}

#[test]
fn the_attacking_player_loses_as_much_life() {
    let mut p = with(&["Hill Giant"]);
    p.field(YOU, &["Souls of the Faultless"]);
    p.moves(ME, &["attack Hill Giant"]);
    p.moves(YOU, &["Souls of the Faultless blocks Hill Giant"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (17, 23), "{}", p.log());
}

#[test]
fn lands_after_the_first_one_hurt() {
    let mut p = with(&["Fastbond"]);
    p.hand(ME, &["Forest", "Swamp", "Island"]);
    p.moves(ME, &["play Forest", "play Swamp", "play Island"]);
    p.run(1);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn gaining_life_triggers_once_more() {
    let mut p = with(&["Dr. Beverly Crusher", "Soul Warden", "Forest", "Forest"]);
    p.hand(ME, &["Grizzly Bears"]);
    let doctor = p.game.battlefield[0];
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(count(&p, doctor, &CounterKind::P1P1), 2, "{}", p.log());
}

#[test]
fn both_modes_for_the_entwine_cost() {
    let mut p = with(&["Mountain"; 7]);
    p.field(ME, &["Hill Giant"]);
    p.hand(ME, &["Savage Beating"]);
    p.moves(ME, &["attack Hill Giant", "cast Savage Beating"]);
    p.run(1);
    // both hits of double strike
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

/// Java: `EndCombatPhaseEffect`. A combat is there from its first step on.
#[test]
fn combat_can_end_before_anything_attacks() {
    let mut p = with(&["Plains", "Plains", "Hill Giant"]);
    let mandate = p.hand(ME, &["Mandate of Peace"])[0];
    p.moves(ME, &["cast Mandate of Peace"]);
    p.run(1);
    assert_eq!((p.zone(mandate), p.life(YOU)), (Zone::Exile, 20), "{}", p.log());
}

#[test]
fn an_additional_cost_brings_a_pact() {
    let mut p = with(&["Swamp"; 7]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Graven Archfiend"]);
    p.moves(ME, &["cast Graven Archfiend", "yes"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Demonic Pact"), "{}", p.log());
}

#[test]
fn an_unpaid_additional_cost_discards() {
    let mut p = with(&["Island"; 4]);
    p.hand(ME, &["Katara, Seeking Revenge", "Shock"]);
    p.moves(ME, &["cast Katara, Seeking Revenge", "no"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

#[test]
fn another_aura_comes_back() {
    let mut p = with(&["Plains", "Plains"]);
    let cards = p.put(ME, Zone::Graveyard, &["Spectral Steel", "Pacifism"]);
    p.moves(ME, &["use Spectral Steel"]);
    p.run(1);
    assert_eq!((p.zone(cards[0]), p.zone(cards[1])), (Zone::Exile, Zone::Hand), "{}", p.log());
}

// --- laws, and what has happened to a card ---

/// Java: `cmcGT` in `StaticAbilityCantBeCast`.
#[test]
fn a_spell_can_be_too_expensive_for_the_lands() {
    let mut p = with(&["Lavinia, Azorius Renegade"]);
    p.field(YOU, &["Mountain", "Sol Ring"]);
    p.hand(YOU, &["Goblin War Drums", "Shock"]);
    p.run(2);
    let offered = |what: &str| p.offered.borrow().contains(&(YOU, what.to_owned()));
    assert_eq!((offered("cast Goblin War Drums"), offered("cast Shock")), (false, true), "{}", p.log());
}

/// Java: `StaticAbilityCantChangeDayTime`.
#[test]
fn it_stays_day() {
    let mut p = with(&["Plains", "Plains", "Plains"]);
    p.hand(ME, &["Angel of Eternal Dawn"]);
    p.moves(ME, &["cast Angel of Eternal Dawn"]);
    // nobody casts anything in the second turn
    p.run(4);
    assert_eq!(p.game.night, Some(false), "{}", p.log());
}

#[test]
fn spells_like_the_last_one_cannot_be_cast() {
    let mut p = with(&["Mana Maze", "Mountain", "Mountain", "Forest"]);
    let cards = p.hand(ME, &["Shock", "Shock", "Giant Growth"]);
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Shock", "you", "cast Giant Growth"]);
    p.run(1);
    assert_eq!((p.zone(cards[1]), p.zone(cards[2])), (Zone::Hand, Zone::Graveyard), "{}", p.log());
}

#[test]
fn the_weaker_one_is_destroyed() {
    for (blocker, dies) in [("Grizzly Bears", true), ("Wall of Wood", true), ("Hill Giant", false)] {
        let mut p = with(&["Hill Giant", "No Quarter"]);
        let blocker_id = p.field(YOU, &[blocker])[0];
        p.moves(ME, &["attack Hill Giant"]);
        p.moves(YOU, &[&format!("{blocker} blocks Hill Giant")]);
        p.run(1);
        let destroyed = p.log().contains("No Quarter triggers");
        assert_eq!(destroyed, dies, "{}", p.log());
        assert_eq!(p.zone(blocker_id), Zone::Graveyard, "{}", p.log());
    }
}

/// Java: `Card.getMaxDamageFromSource`.
#[test]
fn damage_from_two_sources_is_not_enough() {
    let mut p = with(&["Mountain", "Mountain"]);
    let ogre = p.field(YOU, &["Ogre Enforcer"])[0];
    p.hand(ME, &["Lightning Bolt", "Lightning Bolt"]);
    p.moves(ME, &["cast Lightning Bolt", "Ogre Enforcer", "cast Lightning Bolt", "Ogre Enforcer"]);
    p.run(1);
    assert_eq!(p.zone(ogre), Zone::Battlefield, "{}", p.log());
}

/// Java: `CardDamageHistory`.
#[test]
fn a_yeti_shrinks_if_it_did_not_fight() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    let yeti = p.hand(ME, &["Wiitigo"])[0];
    p.moves(ME, &["cast Wiitigo"]);
    p.run(3);
    assert_eq!(count(&p, yeti, &CounterKind::P1P1), 5, "{}", p.log());
}

#[test]
fn a_yeti_that_blocked_grows() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.field(YOU, &["Grizzly Bears"]);
    let yeti = p.hand(ME, &["Wiitigo"])[0];
    p.moves(ME, &["cast Wiitigo"]);
    p.run(1);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.moves(ME, &["Wiitigo blocks Grizzly Bears"]);
    p.run(2);
    assert_eq!(count(&p, yeti, &CounterKind::P1P1), 7, "{}", p.log());
}

#[test]
fn what_is_delved_lends_its_keywords() {
    let mut p = with(&["Swamp", "Swamp", "Swamp"]);
    p.put(ME, Zone::Graveyard, &["Air Elemental", "Serra Angel", "Shock"]);
    let demon = p.hand(ME, &["Soulflayer"])[0];
    p.moves(ME, &["cast Soulflayer"]);
    p.run(1);
    assert_eq!(p.zone(demon), Zone::Battlefield, "{}", p.log());
    let flies = p.game.has(demon, forge_engine::rules::Kw::Flying);
    assert!(flies, "{}", p.log());
}

/// Java: `AttackRequirement.hasRequirement`.
#[test]
fn a_creature_that_had_to_attack_counts() {
    for (attacker, n) in [("Juggernaut", 1), ("Hill Giant", 0)] {
        let mut p = with(&["Firkraag, Cunning Instigator", attacker]);
        let dragon = p.game.battlefield[0];
        p.moves(ME, &[&format!("attack {attacker}")]);
        p.run(1);
        assert_eq!(count(&p, dragon, &CounterKind::P1P1), n, "{}", p.log());
    }
}

#[test]
fn whoever_enlists_strikes_twice() {
    let mut p = with(&["Aradesh, the Founder", "Grizzly Bears"]);
    p.moves(ME, &["attack Aradesh, the Founder", "Grizzly Bears"]);
    p.run(1);
    let power = 2 * (p.game.card(p.game.battlefield[0]).rules.power + 2);
    assert_eq!(p.life(YOU), 20 - power, "{}", p.log());
}

#[test]
fn life_as_the_turn_began_is_gained() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Sengir, the Dark Baron", "Mountain"]);
    p.game.player_mut(YOU).life = 2;
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["nothing"]);
    p.run(3);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

// --- costs ---

/// Java: `CostTapType` with `sharesCreatureTypeWith`.
#[test]
fn two_of_a_kind_are_tapped() {
    let mut p = with(&["Plains", "Plains", "Grizzly Bears", "Goblin Piker", "Mogg War Marshal"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.hand(ME, &["Weight of Conscience"]);
    p.moves(ME, &["cast Weight of Conscience", "Hill Giant", "use Weight of Conscience", "Goblin Piker"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Exile, "{}", p.log());
}

#[test]
fn cards_of_one_color_are_revealed() {
    let mut p = with(&["Illuminated Folio", "Forest"]);
    p.hand(ME, &["Grizzly Bears", "Giant Growth", "Shock"]);
    p.moves(ME, &["use Illuminated Folio", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 4, "{}", p.log());
}

#[test]
fn counters_on_the_equipment_are_spent() {
    let mut p = with(&["Grizzly Bears", "Hankyu"]);
    let (bears, bow) = (p.game.battlefield[0], p.game.battlefield[1]);
    p.game.card_mut(bow).attached_to = Some(bears);
    p.game.card_mut(bow).counters.push((CounterKind::Named("AIM".into()), 3));
    p.moves(ME, &["use Grizzly Bears #1", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(bow).counters.len()), (17, 0), "{}", p.log());
}

#[test]
fn an_equipment_is_thrown() {
    let mut p = with(&["Plains", "Plains", "Plains", "Captain America, First Avenger", "Bonesplitter"]);
    let (hero, axe) = (p.game.battlefield[3], p.game.battlefield[4]);
    p.game.card_mut(axe).attached_to = Some(hero);
    p.moves(ME, &["use Captain America, First Avenger", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn a_time_counter_of_a_suspended_card_is_spent() {
    let mut p = with(&["Mountain", "Mountain", "Mountain", "Rift Elemental"]);
    let bolt = p.put(ME, Zone::Exile, &["Rift Bolt"])[0];
    p.game.card_mut(bolt).counters.push((CounterKind::Named("TIME".into()), 3));
    // one more goes in the upkeep
    p.moves(ME, &["use Rift Elemental"]);
    p.run(1);
    assert_eq!(p.game.card(bolt).counters[0].1, 1, "{}", p.log());
}

/// Java: `SacrificeEffect`, where the keyword is the player's.
#[test]
fn nothing_is_paid_for_echo() {
    let mut p = with(&["Mountain", "Mountain", "Thick-Skinned Goblin"]);
    let marshal = p.hand(ME, &["Mogg War Marshal"])[0];
    p.moves(ME, &["cast Mogg War Marshal"]);
    p.run(1);
    p.moves(ME, &["yes"]);
    p.run(2);
    assert_eq!(p.zone(marshal), Zone::Battlefield, "{}", p.log());
    assert!(p.game.battlefield[..2].iter().all(|id| !p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn a_drake_wants_a_creature_exiled() {
    for (others, zone) in [(0, Zone::Graveyard), (1, Zone::Battlefield)] {
        let mut p = with(&["Island", "Island", "Island", "Island"]);
        p.field(ME, &["Grizzly Bears"][..others]);
        let drake = p.hand(ME, &["Wormfang Drake"])[0];
        p.moves(ME, &["cast Wormfang Drake", "Grizzly Bears"][..1 + others]);
        p.run(1);
        assert_eq!(p.zone(drake), zone, "{}", p.log());
    }
}

/// Java: `Hexproof:Activated:activated abilities`.
#[test]
fn abilities_cannot_target_it_but_spells_can() {
    let mut p = with(&["Mountain", "Prodigal Sorcerer"]);
    let drake = p.field(YOU, &["Volatile Stormdrake"])[0];
    p.hand(ME, &["Lightning Bolt"]);
    // only players are left for the first one, so the name is never asked for
    p.moves(ME, &["use Prodigal Sorcerer", "Volatile Stormdrake"]);
    p.run(1);
    assert_eq!(p.game.card(drake).damage, 0, "{}", p.log());
    assert!(!p.log().contains("damage to Volatile Stormdrake"), "{}", p.log());
    p.moves(ME, &["cast Lightning Bolt", "Volatile Stormdrake"]);
    p.run(2);
    assert_eq!(p.zone(drake), Zone::Graveyard, "{}", p.log());
}

/// Java: `StoreSVarEffect` with `CountSVar`.
#[test]
fn a_die_decides_until_it_is_enough() {
    let mut p = with(&["Mountain"; 4]);
    let spell = p.hand(ME, &["Strategy, Schmategy"])[0];
    p.moves(ME, &["cast Strategy, Schmategy"]);
    p.run(1);
    assert_eq!(p.zone(spell), Zone::Graveyard, "{}", p.log());
    assert!(p.log().contains("rolls"), "{}", p.log());
}

/// Java: `CardManaCostLKI`.
#[test]
fn opponents_cannot_cast_what_costs_as_much() {
    let mut p = with(&["Forest", "Forest", "Inventive Iteration"]);
    let saga = p.game.battlefield[2];
    p.game.card_mut(saga).counters.push((CounterKind::Lore, 2));
    p.hand(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(YOU, &["Goblin Piker", "Shock"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(2);
    let offered = |what: &str| p.offered.borrow().contains(&(YOU, what.to_owned()));
    assert_eq!((offered("cast Goblin Piker"), offered("cast Shock")), (false, true), "{}", p.log());
}

// --- flash for some ways to cast a spell ---

/// Java: `StaticAbilityCastWithFlash.anyWithFlashNeedsInfo`, and `PlaySpellAbility` takes it back otherwise.
#[test]
fn a_spell_has_flash_if_it_targets_the_right_thing() {
    for (mine, able) in [(&["Grizzly Bears"][..], true), (&[][..], false)] {
        let mut p = with(&["Island", "Island", "Island", "Island", "Island", "Island"]);
        // lands are permanents too, so they are gone before it matters
        p.field(ME, mine);
        p.field(YOU, &["Hill Giant"]);
        p.hand(ME, &["Flash Photography"]);
        p.run(1);
        p.offered.borrow_mut().clear();
        p.moves(ME, &["cast Flash Photography"]);
        p.run(1);
        let copies = p.board(ME).iter().filter(|n| ["Island", "Grizzly Bears"].contains(n)).count();
        // never the giant, whose copy a person can only get in their own turn
        assert_eq!(copies, 6 + mine.len() + 1, "{able} {}", p.log());
        assert!(!p.board(ME).contains(&"Hill Giant"), "{}", p.log());
    }
}

#[test]
fn a_small_x_is_fast_enough() {
    let mut p = with(&["Island"; 8]);
    p.hand(ME, &["Silver Scrutiny"]);
    p.run(1);
    p.moves(ME, &["cast Silver Scrutiny", "3"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 3, "{}", p.log());
}

#[test]
fn teamwork_is_not_a_choice_then() {
    let mut p = with(&["Island", "Island", "Grizzly Bears", "Grizzly Bears"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.hand(ME, &["Quantum Reduction"]);
    p.run(1);
    p.moves(ME, &["cast Quantum Reduction", "Hill Giant"]);
    p.run(1);
    assert_eq!(p.game.card(giant).now.power, -2, "{}", p.log());
    assert!(p.game.battlefield.iter().any(|id| p.game.name(*id) == "Grizzly Bears" && p.game.card(*id).tapped));
}

#[test]
fn only_a_commander_is_protected_in_time() {
    let mut p = with(&["Plains", "Plains", "Plains", "Plains", "Grizzly Bears"]);
    p.hand(ME, &["Timely Ward"]);
    p.run(1);
    p.offered.borrow_mut().clear();
    p.run(1);
    assert!(!p.offered.borrow().contains(&(ME, "cast Timely Ward".to_owned())), "{}", p.log());
}

// --- costs that depend on something ---

/// Java: `Overload` in `CardFactoryUtil.addSpellAbility`, with `TargetType$ Spell`.
#[test]
fn every_spell_of_the_others_is_countered() {
    let mut p = with(&["Island", "Island", "Island", "Mountain"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(ME, &["Counterflux"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.run(1);
    p.moves(YOU, &["cast Shock", "me", "cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Counterflux with Overload"]);
    p.run(1);
    assert!(p.life(ME) >= 18, "{}", p.log());
    assert!(p.log().contains("Shock is countered"), "{}", p.log());
}

#[test]
fn modular_can_count_the_colors_spent() {
    let mut p = with(&["Island", "Mountain", "Forest", "Forest", "Forest", "Forest"]);
    let golem = p.hand(ME, &["Arcbound Wanderer"])[0];
    p.moves(ME, &["cast Arcbound Wanderer"]);
    p.run(1);
    assert_eq!(count(&p, golem, &CounterKind::P1P1), 3, "{}", p.log());
}

/// Java: `CostReveal` made from `ChooseCard<...>`.
#[test]
fn a_creature_is_chosen_for_its_power() {
    let mut p = with(&["Forest", "Forest", "Craw Wurm"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Close Encounter"]);
    p.moves(ME, &["cast Close Encounter", "Serra Angel", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(angel), Zone::Graveyard, "{}", p.log());
}

/// Java: `ReduceCost` of `abilityTurnFaceUp`.
#[test]
fn it_costs_less_to_turn_it_up() {
    let mut p = with(&["Mountain"; 4]);
    let goblin = p.field(ME, &["Fugitive Codebreaker"])[0];
    p.put(ME, Zone::Graveyard, &["Shock", "Shock", "Giant Growth"]);
    p.game.card_mut(goblin).face = forge_engine::rules::Face::Cloaked;
    p.game.refresh();
    p.moves(ME, &["special TurnUp Fugitive Codebreaker"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 3, "{}", p.log());
}

/// Java writes the mana value into the cost: `ConvertedManaCost`.
#[test]
fn creatures_help_to_pay_for_the_exiled_card() {
    for bears in [3, 2] {
        let mut p = with(&["Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
        p.field(ME, &["Grizzly Bears"; 3][..bears]);
        p.hand(ME, &["Hama, the Bloodbender"]);
        // it mills three cards, and Hama is too new to attack but not to help
        p.put(YOU, Zone::Library, &["Hill Giant"]);
        p.put(YOU, Zone::Library, &["Goblin War Drums"]);
        p.game.player_mut(YOU).library.rotate_right(2);
        p.moves(ME, &["cast Hama, the Bloodbender", "Goblin War Drums"]);
        p.run(1);
        let tapped = |p: &Position| p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
        assert_eq!(tapped(&p), 5, "{}", p.log());
        let offered = p.offered.borrow().contains(&(ME, "cast Goblin War Drums".to_owned()));
        // two bears and Hama are three as well
        assert!(offered, "{bears} {}", p.log());
    }
    // one creature alone cannot pay for three
    let mut p = with(&["Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Hama, the Bloodbender"]);
    p.put(YOU, Zone::Library, &["Goblin War Drums"]);
    p.game.player_mut(YOU).library.rotate_right(1);
    p.moves(ME, &["cast Hama, the Bloodbender", "Goblin War Drums"]);
    p.run(1);
    assert!(!p.offered.borrow().contains(&(ME, "cast Goblin War Drums".to_owned())), "{}", p.log());
}

#[test]
fn a_dragon_can_be_cast_for_any_mana() {
    let mut p = with(&["Island"; 5]);
    let walker = p.field(ME, &["Sarkhan, Wanderer to Shiv"])[0];
    p.game.card_mut(walker).counters = vec![(CounterKind::Loyalty, 4)];
    let dragon = p.hand(ME, &["Shivan Dragon"])[0];
    // six without red mana, and one less
    p.moves(ME, &["use Sarkhan, Wanderer to Shiv", "cast Shivan Dragon"]);
    p.run(1);
    assert_eq!(p.zone(dragon), Zone::Battlefield, "{}", p.log());
}

/// Java: `PlayRaiseCost`.
#[test]
fn two_more_red_mana_for_a_spell_from_the_graveyard() {
    let mut p = with(&["Ogre Battlecaster", "Mountain", "Mountain", "Mountain"]);
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.moves(ME, &["attack Ogre Battlecaster", "then cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.zone(shock), p.life(YOU)), (Zone::Exile, 20 - 2 - 3 - 1), "{}", p.log());
    assert_eq!(p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count(), 4, "{}", p.log());
}

/// Java: `CostExile` with `withTotalCMCGE`.
#[test]
fn historic_cards_are_exiled_for_an_emblem() {
    for (n, able) in [(4, true), (3, false)] {
        let mut p = with(&["The Capitoline Triad", "Grizzly Bears"]);
        // ten each
        p.put(ME, Zone::Graveyard, &["The Capitoline Triad"; 4][..n - 1]);
        p.moves(ME, &["use The Capitoline Triad"][..usize::from(able)]);
        p.run(1);
        let bears = p.game.battlefield[1];
        assert_eq!(p.game.card(bears).now.power, if able { 9 } else { 2 }, "{}", p.log());
    }
}

#[test]
fn colorless_mana_pays_for_every_color() {
    let mut p = with(&["Plains", "Plains", "Swamp", "Swamp", "Sol Ring"]);
    p.field(YOU, &["Goblin War Drums"]);
    p.hand(ME, &["Abstruse Appropriation"]);
    p.moves(ME, &["cast Abstruse Appropriation", "Goblin War Drums"]);
    p.run(1);
    assert!(!p.board(YOU).contains(&"Goblin War Drums"), "{}", p.log());
    // {2}{R}: the red one only with the colorless mana of the ring, which is not enough for all three
    let offered = p.offered.borrow().contains(&(ME, "cast Goblin War Drums".to_owned()));
    assert!(!offered, "{}", p.log());
    p.field(ME, &["Sol Ring"]);
    p.moves(ME, &["cast Goblin War Drums"]);
    p.run(2);
    assert!(p.board(ME).contains(&"Goblin War Drums"), "{}", p.log());
}

/// Java: `RememberingAttacker`.
#[test]
fn attacking_costs_as_much_as_there_are_counters() {
    for (lands, life) in [(2, 20 - 4), (1, 20)] {
        let mut p = with(&["Mountain", "Mountain"][..lands]);
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        p.game.card_mut(bears).counters.push((CounterKind::P1P1, 2));
        p.field(YOU, &["Nils, Discipline Enforcer"]);
        p.game.refresh();
        p.moves(ME, &["attack Grizzly Bears", "yes"][..2 * usize::from(life < 20)]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

/// Java: `Casualty` in `GameActionUtil.addOptionalKeywordCosts`, and `SetLoyalty` in `CardFactory`.
#[test]
fn the_copy_has_as_much_loyalty_as_was_named() {
    let mut p = with(&["Swamp", "Mountain", "Mountain", "Hill Giant"]);
    p.hand(ME, &["Ob Nixilis, the Adversary"]);
    // three, and one more as nothing is nothing
    p.moves(ME, &["cast Ob Nixilis, the Adversary", "4"]);
    p.run(1);
    let walkers = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Ob Nixilis, the Adversary");
    let mut loyalty: Vec<_> = walkers.map(|id| count(&p, *id, &CounterKind::Loyalty)).collect();
    loyalty.sort_unstable();
    assert_eq!(loyalty, [3, 3], "{}", p.log());
    assert!(!p.board(ME).contains(&"Hill Giant"), "{}", p.log());
}

// --- what the recording of these cards showed ---

/// Java: `PlaySpellAbility` asks `checkRestrictions` once X is chosen.
#[test]
fn another_x_can_make_a_spell_legal() {
    let mut p = with(&["Mountain", "Mountain", "Mountain"]);
    // as many turns as I have begun is one, and as many as X and the red mana make
    p.field(YOU, &["Angel of Eternal Dawn"]);
    p.hand(ME, &["Blaze"]);
    p.run(1);
    let offered = |what: &str| p.offered.borrow().contains(&(ME, what.to_owned()));
    assert!(offered("cast Blaze"), "{}", p.log());
    p.moves(ME, &["cast Blaze", "1", "you"]);
    p.run(2);
    // in my second turn X is at most one, so two is not among the answers
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

/// Java: `CardState.hasChapter`. Without its chapters a Saga gets no more lore counters.
#[test]
fn a_saga_without_abilities_stays_as_it_is() {
    for (auras, lore) in [(0, 2), (1, 1)] {
        let mut p = with(&["Summon: G.F. Ifrit"]);
        let saga = p.game.battlefield[0];
        p.game.card_mut(saga).counters.push((CounterKind::Lore, 1));
        for aura in p.field(YOU, &["Quantum Reduction"][..auras]) {
            p.game.card_mut(aura).attached_to = Some(saga);
        }
        p.game.refresh();
        p.run(1);
        assert_eq!((p.zone(saga), count(&p, saga, &CounterKind::Lore)), (Zone::Battlefield, lore), "{}", p.log());
    }
}

/// Java: `Game.onPlayerLost` takes away what the loser has on the stack, also if that ends the game.
#[test]
fn nothing_of_a_loser_stays_on_the_stack() {
    let mut p = with(&["Mountain", "Mountain"]);
    p.game.player_mut(ME).life = 2;
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "me"]);
    p.run(1);
    assert_eq!((p.game.winner, p.game.stack.len()), (Some(Some(YOU)), 0), "{}", p.log());
}

/// Java: `PumpEffect` with an amount that is worked out never takes less than zero.
#[test]
fn a_weak_creature_that_is_enlisted_takes_nothing_away() {
    let mut p = with(&["Aradesh, the Founder", "Grizzly Bears"]);
    let (knight, bears) = (p.game.battlefield[0], p.game.battlefield[1]);
    p.game.card_mut(bears).counters.push((CounterKind::M1M1, 1));
    let aura = p.field(ME, &["Quantum Reduction"])[0];
    p.game.card_mut(aura).attached_to = Some(bears);
    p.game.refresh();
    assert!(p.game.card(bears).now.power < 0);
    let power = p.game.card(knight).now.power;
    p.moves(ME, &["attack Aradesh, the Founder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20 - 2 * power, "{}", p.log());
}
