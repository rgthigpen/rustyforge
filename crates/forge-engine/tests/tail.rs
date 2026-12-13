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
    let thopter = p.put(ME, Zone::Library, &["Ornithopter"])[0];
    p.moves(ME, &["attack Yotian Courier", "Create a tapped Powerstone token."]);
    p.run(2);
    let modes = &p.game.card(p.game.battlefield[0]).combat_modes;
    assert_eq!((modes[0].len(), modes[1].len()), (1, 0), "{}", p.log());
    p.moves(ME, &["attack Yotian Courier"]);
    p.run(1);
    // the other one: seek a card with mana value 0
    assert_eq!(p.zone(thopter), Zone::Hand, "{}", p.log());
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

/// Java forgets the type as the card enters, as `CardCopyService.copyCard` does not take it along, so this one is
/// 0/0 and dies. That looks like a mistake.
#[test]
fn a_creature_type_can_be_chosen_as_a_cost() {
    let mut p = with(&["Forest", "Forest", "Forest", "Goblin Piker"]);
    p.field(YOU, &["Goblin Piker", "Goblin Piker"]);
    let caller = p.hand(ME, &["Caller of the Hunt"])[0];
    p.moves(ME, &["cast Caller of the Hunt", "Goblin"]);
    p.run(1);
    assert_eq!(p.zone(caller), Zone::Graveyard, "{}", p.log());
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
