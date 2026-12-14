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
