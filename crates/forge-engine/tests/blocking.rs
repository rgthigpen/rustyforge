//! Effects that change who blocks what, and what has to be blocked how.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::PlayerId;
use forge_engine::state::{Attack, CardId, Combat, Target};

/// I attack with these; I have ten lands of each colour that is asked for.
fn with(lands: &[&str], mine: &[&str], theirs: &[&str]) -> (Position, Vec<CardId>, Vec<CardId>) {
    let mut p = Position::new();
    for land in lands {
        p.field(ME, &[*land; 5]);
        p.field(YOU, &[*land; 5]);
    }
    let (a, b) = (p.field(ME, mine), p.field(YOU, theirs));
    (p, a, b)
}

/// The fight in which the first player's creatures attack the other one, nobody blocking yet.
fn fight(p: &mut Position, attackers: &[CardId], whom: PlayerId) {
    let attack = |(band, id): (usize, &CardId)| Attack {
        attacker: p.game.obj(*id),
        defender: Target::Player(whom),
        band,
        blocked: false,
        blockers: Vec::new(),
    };
    let attacks: Vec<_> = attackers.iter().enumerate().map(attack).collect();
    p.game.combat = Some(Combat { attacks, ..Combat::default() });
}

/// Java: `RemoveFromCombatEffect` with `UnblockCreaturesBlockedOnlyBy`, then `BlockEffect`.
#[test]
fn a_blocker_can_be_made_to_block_something_else() {
    let (mut p, _, theirs) = with(&["Mountain"], &["Grizzly Bears", "Serra Angel"], &["Hill Giant"]);
    p.hand(ME, &["False Orders"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Serra Angel", "cast False Orders", "Serra Angel"]);
    p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
    p.run(1);
    // the Bears are unblocked again and the Giant fights the Angel
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(!p.game.battlefield.contains(&theirs[0]), "{}", p.log());
}

#[test]
fn it_can_block_nothing_instead() {
    let (mut p, _, theirs) = with(&["Mountain"], &["Grizzly Bears"], &["Hill Giant"]);
    p.hand(ME, &["False Orders"]);
    p.moves(ME, &["attack Grizzly Bears", "cast False Orders", "nothing"]);
    p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(p.game.battlefield.contains(&theirs[0]));
}

#[test]
fn what_enters_can_block_everything_at_once() {
    let (mut p, mine, _) = with(&["Plains"], &["Grizzly Bears", "Elite Vanguard", "Hill Giant"], &["Wall of Wood"]);
    p.hand(YOU, &["Noble Ox"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Elite Vanguard", "attack Hill Giant"]);
    p.moves(YOU, &["Wall of Wood blocks Hill Giant", "cast Noble Ox"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert!(p.game.battlefield.contains(&mine[2]));
}

/// Java: `SwitchBlockEffect`, once by the attackers and once by the blockers.
#[test]
fn two_blocks_can_be_switched() {
    let (mut p, mine, theirs) =
        with(&[], &["Grizzly Bears", "Hill Giant", "General Jarkeld"], &["Elite Vanguard", "Craw Wurm"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Hill Giant", "use General Jarkeld", "Grizzly Bears", "Hill Giant"]);
    p.moves(YOU, &["Elite Vanguard blocks Grizzly Bears", "Craw Wurm blocks Hill Giant"]);
    p.run(1);
    let there = |id: &CardId| p.game.battlefield.contains(id);
    // the Wurm kills the Bears, and the Vanguard dies in front of the Giant
    assert_eq!((there(&mine[0]), there(&mine[1])), (false, true), "{}", p.log());
    assert_eq!((there(&theirs[0]), there(&theirs[1])), (false, true), "{}", p.log());

    let (mut p, mine, _) =
        with(&[], &["Grizzly Bears", "Hill Giant", "Sorrow's Path"], &["Elite Vanguard", "Craw Wurm"]);
    p.moves(
        ME,
        &["attack Grizzly Bears", "attack Hill Giant", "then use Sorrow's Path", "Elite Vanguard", "Craw Wurm"],
    );
    p.moves(YOU, &["Elite Vanguard blocks Grizzly Bears", "Craw Wurm blocks Hill Giant"]);
    p.run(1);
    let there = |id: &CardId| p.game.battlefield.contains(id);
    assert!(!there(&mine[0]) && there(&mine[1]) || p.life(ME) == 18, "{}", p.log());
}

#[test]
fn a_switch_needs_blocks_that_are_possible() {
    let (mut p, mine, _) = with(&[], &["Serra Angel", "Hill Giant", "General Jarkeld"], &["Serra Angel", "Craw Wurm"]);
    p.moves(ME, &["attack Serra Angel", "attack Hill Giant", "use General Jarkeld", "Serra Angel", "Hill Giant"]);
    p.moves(YOU, &["Serra Angel blocks Serra Angel", "Craw Wurm blocks Hill Giant"]);
    p.run(1);
    // the Wurm cannot block the Angel, so the Giant still meets the Wurm
    assert!(!p.game.battlefield.contains(&mine[1]), "{}", p.log());
}

/// Java: `SpellAbilityEffect.addToCombat`.
#[test]
fn a_token_can_enter_blocking() {
    let (mut p, mine, _) = with(&["Forest"], &["Grizzly Bears"], &[]);
    p.hand(YOU, &["Flash Foliage"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["cast Flash Foliage"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert!(p.game.battlefield.contains(&mine[0]));
    let (mut p, mine, _) = with(&[], &["Hill Giant"], &["Brimaz, King of Oreskos"]);
    p.moves(ME, &["attack Hill Giant"]);
    p.moves(YOU, &["Brimaz, King of Oreskos blocks Hill Giant"]);
    p.run(1);
    assert!(!p.game.battlefield.contains(&mine[0]), "{}", p.log());
    assert_eq!(p.board(YOU).len(), 2, "{}", p.log());
}

#[test]
fn a_card_can_be_put_onto_the_battlefield_blocking() {
    let (mut p, mine, _) = with(&[], &["Hill Giant"], &["Aetherplasm"]);
    p.hand(YOU, &["Craw Wurm"]);
    p.moves(ME, &["attack Hill Giant"]);
    p.moves(YOU, &["Aetherplasm blocks Hill Giant", "yes", "Craw Wurm"]);
    p.run(1);
    assert!(!p.game.battlefield.contains(&mine[0]), "{}", p.log());
    assert_eq!((p.life(YOU), p.board(YOU)), (20, vec!["Craw Wurm"]));
}

/// Java: `MustBlockEffect` with `Choices$`.
#[test]
fn the_defending_player_chooses_what_has_to_block() {
    let (mut p, _, _) = with(&[], &["Crashing Boars"], &["Grizzly Bears", "Wall of Wood"]);
    p.moves(ME, &["attack Crashing Boars"]);
    p.moves(YOU, &["Wall of Wood"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.board(YOU)), (20, vec!["Grizzly Bears"]), "{}", p.log());
}

#[test]
fn one_creature_can_have_to_block_everything() {
    let (mut p, mine, _) = with(&["Plains"], &["Grizzly Bears", "Elite Vanguard"], &["Wall of Wood"]);
    p.hand(ME, &["Blaze of Glory"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Elite Vanguard", "cast Blaze of Glory"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert!(mine.iter().all(|id| p.game.battlefield.contains(id)));
}

/// Java: `attackerLureSatisfied`.
#[test]
fn some_have_to_be_blocked_by_a_certain_number() {
    // "exactly one", but Java only asks whether somebody who does not block still has to: with two blockers the third
    // has to, and nobody is left to complain about three. Forge itself said so when asked
    for (name, fine) in
        [("Gorm the Great", [false, false, true, true]), ("Nacatl War-Pride", [false, true, false, true])]
    {
        let (mut p, mine, theirs) = with(&[], &[name], &["Grizzly Bears", "Hill Giant", "Craw Wurm"]);
        p.run(0);
        fight(&mut p, &mine, YOU);
        let blocks = |n: usize| theirs.iter().take(n).map(|id| (*id, mine[0])).collect::<Vec<_>>();
        let allowed = [0, 1, 2, 3].map(|n| p.game.refuses_blocks(YOU, &blocks(n)).is_none());
        assert_eq!(allowed, fine, "{name}");
    }
}

#[test]
fn some_have_to_be_blocked_by_all_of_a_kind() {
    let (mut p, mine, theirs) = with(&[], &["Marble Priest"], &["Wall of Wood", "Wall of Wood", "Grizzly Bears"]);
    p.run(0);
    fight(&mut p, &mine, YOU);
    let refused = |ids: &[CardId]| {
        let blocks: Vec<_> = ids.iter().map(|id| (*id, mine[0])).collect();
        p.game.refuses_blocks(YOU, &blocks).is_some()
    };
    assert!(refused(&[]) && refused(&theirs[..1]));
    assert!(!refused(&theirs[..2]) && !refused(&theirs));
}

#[test]
fn some_can_only_be_blocked_by_everybody() {
    let (mut p, mine, theirs) = with(&[], &["Tromokratis"], &["Wall of Wood", "Hill Giant", "Grizzly Bears"]);
    p.run(0);
    fight(&mut p, &mine, YOU);
    let blocks = |n: usize| theirs.iter().take(n).map(|id| (*id, mine[0])).collect::<Vec<_>>();
    let allowed: Vec<_> = (0..=3).map(|n| p.game.refuses_blocks(YOU, &blocks(n)).is_none()).collect();
    assert_eq!(allowed, [true, false, false, true]);
}

#[test]
fn whatever_blocks_can_trigger() {
    let (mut p, _, theirs) = with(&["Plains"], &["Grizzly Bears"], &["Elite Vanguard"]);
    p.hand(YOU, &["Battle Cry"]);
    p.moves(YOU, &["cast Battle Cry", "Elite Vanguard blocks Grizzly Bears"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    let n = p
        .game
        .log
        .iter()
        .flatten()
        .filter(|l| l.detail.as_deref().is_some_and(|d| d.contains("Whenever a creature blocks this turn")))
        .count();
    assert_eq!(n, 1, "{}", p.log());
    assert!(!p.game.battlefield.contains(&theirs[0]));
}

/// Java: `TriggerBlockersDeclared`, which knows the blockers and what they block.
#[test]
fn all_that_block_or_are_blocked_can_be_sacrificed() {
    let (mut p, mine, theirs) = with(&[], &["Wall of Wood", "Tide of War"], &["Wall of Wood", "Ornithopter"]);
    let giant = p.field(ME, &["Hill Giant"])[0];
    p.moves(ME, &["attack Hill Giant"]);
    p.moves(YOU, &["Ornithopter blocks Hill Giant"]);
    p.run(1);
    let there = |id: &CardId| p.game.battlefield.contains(id);
    assert_ne!(there(&giant), there(&theirs[1]), "{}", p.log());
    assert!(there(&mine[0]) && there(&theirs[0]));
}

/// Java: `TriggerAttackerUnblockedOnce`, once for all of them.
#[test]
fn what_nobody_blocks_triggers_once() {
    for (blocks, drawn) in [(&["Wall of Wood blocks Grizzly Bears"][..], 0), (&[][..], 3)] {
        let (mut p, _, theirs) = with(&[], &["Grizzly Bears"], &["Coveted Jewel", "Wall of Wood"]);
        let giant = if drawn > 0 { p.field(ME, &["Hill Giant"]).first().copied() } else { None };
        p.moves(ME, &["attack Grizzly Bears"]);
        if giant.is_some() {
            p.moves(ME, &["attack Hill Giant"]);
        }
        p.moves(YOU, blocks);
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), drawn, "{}", p.log());
        assert_eq!(p.game.card(theirs[0]).controller, if drawn > 0 { ME } else { YOU });
    }
}
