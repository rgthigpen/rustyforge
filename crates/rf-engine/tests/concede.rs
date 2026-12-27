//! Giving up (rules 104.3a, 800.4a). Java: `Player.concede`, which sets the outcome with no check of what can't lose.

mod common;

use common::{ME, Position, THIRD, YOU};
use rf_engine::Outcome;
use rf_engine::rules::{Phase, Zone};
use rf_engine::state::Reign;

const FOURTH: rf_engine::PlayerId = rf_engine::PlayerId(3);

fn said(p: &Position, line: &str) -> bool {
    p.game.log.as_deref().unwrap_or_default().iter().any(|l| l.to_string() == line)
}

#[test]
fn nobody_concedes_unless_they_say_so() {
    let mut p = Position::new();
    p.run(2);
    assert!(p.game.winner.is_none() && !p.game.player(ME).lost && !p.game.player(YOU).lost, "{}", p.log());
}

#[test]
fn one_of_two_gives_up_and_the_other_wins() {
    let mut p = Position::new();
    p.concedes_when(ME, |_| true);
    assert_eq!(p.run(3), Outcome::Finished(Some(YOU)), "{}", p.log());
    assert!(p.game.player(ME).lost && !p.game.player(YOU).lost);
    assert!(said(&p, "me concedes"), "{}", p.log());
    assert!(!p.log().contains("loses the game"), "{}", p.log());
}

#[test]
fn it_happens_before_anybody_gets_priority() {
    // only after the first priority of the game, and still before the second
    let mut p = Position::new();
    p.concedes_when(YOU, |g| g.stack.is_empty() && g.phase == Phase::Upkeep);
    assert_eq!(p.run(3), Outcome::Finished(Some(ME)), "{}", p.log());
    assert_eq!(p.game.phase, Phase::Upkeep, "{}", p.log());
}

#[test]
fn a_player_who_gives_up_in_the_middle_of_a_game_of_four_takes_everything_of_theirs_along() {
    let mut p = Position::with_players(4);
    p.field(ME, &["Island", "Island", "Island", "Island"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(YOU, &["Mountain"]);
    let theirs = p.field(THIRD, &["Mountain"]);
    let mine = p.hand(ME, &["Control Magic"]);
    p.moves(ME, &["cast Control Magic", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.game.card(wurm).controller, ME, "{}", p.log());
    // in the turn of the third player, who burns the fourth, they answer and give up
    let bolt = p.hand(YOU, &["Lightning Bolt"])[0];
    let shock = p.hand(THIRD, &["Shock"])[0];
    p.moves(THIRD, &["cast Shock", "fourth"]);
    p.moves(YOU, &["respond", "cast Lightning Bolt", "fourth"]);
    p.concedes_when(YOU, |g| g.stack.iter().any(|s| s.ctx.you == YOU));
    p.run(2);
    assert!(p.game.player(YOU).lost && p.game.player(YOU).gone, "{}", p.log());
    assert!(said(&p, "you concedes"), "{}", p.log());
    // what was theirs is gone: the permanents, the spell, and the creature that I had taken
    for id in [wurm, bear, bolt] {
        assert_eq!(p.zone(id), Zone::Nowhere, "{}", p.log());
    }
    assert!(p.game.stack.iter().all(|s| s.ctx.you != YOU), "{}", p.log());
    assert!(p.board(YOU).is_empty());
    // the others go on: my aura is gone with its creature, and the spell of the third resolves
    assert_eq!(p.life(FOURTH), 18, "{}", p.log());
    assert!(!p.board(ME).contains(&"Control Magic"), "{}", p.log());
    assert_eq!(p.zone(mine[0]), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(shock), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.board(THIRD), ["Mountain"]);
    assert_eq!(theirs.len(), 1);
    assert!(p.game.winner.is_none(), "{}", p.log());
    // it goes on without them
    p.run(3);
    assert!(p.game.winner.is_none(), "{}", p.log());
}

#[test]
fn the_last_one_standing_wins() {
    let mut p = Position::with_players(3);
    p.concedes_when(ME, |g| g.turn == 1);
    p.concedes_when(YOU, |g| g.turn == 2);
    assert_eq!(p.run(4), Outcome::Finished(Some(THIRD)), "{}", p.log());
    assert!(p.game.player(ME).lost && p.game.player(YOU).lost && !p.game.player(THIRD).lost);
}

#[test]
fn two_who_give_up_together_leave_the_others_in_the_game() {
    let mut p = Position::with_players(4);
    p.concedes_when(ME, |_| true);
    p.concedes_when(THIRD, |_| true);
    p.run(2);
    assert!(p.game.player(ME).lost && p.game.player(THIRD).lost, "{}", p.log());
    assert!(!p.game.player(YOU).lost && !p.game.player(FOURTH).lost, "{}", p.log());
    assert!(said(&p, "me concedes") && said(&p, "third concedes"), "{}", p.log());
    assert!(p.game.winner.is_none(), "{}", p.log());
}

#[test]
fn everybody_giving_up_at_once_is_a_draw_and_ends() {
    for n in [2, 3, 4] {
        let mut p = Position::with_players(n);
        for i in 0..n as u8 {
            p.concedes_when(rf_engine::PlayerId(i), |_| true);
        }
        assert_eq!(p.run(5), Outcome::Finished(None), "{n}: {}", p.log());
        assert!(p.game.player_ids().all(|q| p.game.player(q).lost));
    }
}

#[test]
fn an_attacker_who_gives_up_takes_the_attack_with_them() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["attack Grizzly Bears at third"]);
    p.concedes_when(ME, |g| g.phase == Phase::DeclareBlockers && g.combat.is_some());
    p.run(1);
    assert!(p.game.player(ME).lost, "{}", p.log());
    assert_eq!(p.life(THIRD), 20, "{}", p.log());
    assert!(p.game.combat.as_ref().is_none_or(|c| c.attacks.is_empty()), "{}", p.log());
    assert!(p.game.winner.is_none(), "{}", p.log());
}

#[test]
fn a_defender_who_gives_up_is_not_hurt_and_the_attack_ends() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["attack Grizzly Bears at third"]);
    p.concedes_when(THIRD, |g| g.phase == Phase::DeclareBlockers && g.combat.is_some());
    p.run(1);
    assert!(p.game.player(THIRD).lost, "{}", p.log());
    assert!(!p.game.player(ME).lost && !p.game.player(YOU).lost, "{}", p.log());
    assert_eq!(p.board(ME), ["Grizzly Bears"], "{}", p.log());
    assert!(p.game.winner.is_none(), "{}", p.log());
}

#[test]
fn in_a_game_of_two_the_attacker_and_the_defender_can_give_up_too() {
    for (quits, wins) in [(ME, YOU), (YOU, ME)] {
        let mut p = Position::new();
        p.field(ME, &["Grizzly Bears"]);
        p.moves(ME, &["attack Grizzly Bears"]);
        p.concedes_when(quits, |g| g.phase == Phase::DeclareBlockers && g.combat.is_some());
        assert_eq!(p.run(1), Outcome::Finished(Some(wins)), "{}", p.log());
        assert_eq!(p.life(YOU), 20, "{}", p.log());
    }
}

#[test]
fn nothing_that_can_not_lose_stops_it() {
    // Platinum Angel: you can't lose the game and your opponents can't win
    let mut p = Position::new();
    p.field(YOU, &["Platinum Angel"]);
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    assert!(!p.game.player(YOU).lost, "{}", p.log());
    p.concedes_when(YOU, |_| true);
    assert_eq!(p.run(1), Outcome::Finished(Some(ME)), "{}", p.log());
    assert!(p.game.player(YOU).lost, "{}", p.log());
    // the owner of the angel gives up as well
    let mut p = Position::with_players(3);
    p.field(ME, &["Platinum Angel"]);
    p.concedes_when(ME, |_| true);
    p.run(1);
    assert!(p.game.player(ME).lost, "{}", p.log());
    assert!(!p.game.player(YOU).lost && !p.game.player(THIRD).lost);
}

#[test]
fn only_the_one_who_plays_gives_up_not_the_one_who_controls() {
    let mut p = Position::with_players(3);
    // I decide for you in your turn. Asking my agent about you would be refused by the test agent
    p.game.player_mut(YOU).reigns.push(Reign { by: ME, combat: false, begun: true, for_good: false });
    p.concedes_when(YOU, |g| g.active == YOU);
    p.run(2);
    assert!(p.game.player(YOU).lost && !p.game.player(ME).lost, "{}", p.log());
    // and the other way round: they can give up while somebody else decides for them
    let mut p = Position::with_players(3);
    p.game.player_mut(THIRD).reigns.push(Reign { by: ME, combat: false, begun: true, for_good: false });
    p.concedes_when(THIRD, |_| true);
    p.run(1);
    assert!(p.game.player(THIRD).lost && !p.game.player(ME).lost, "{}", p.log());
}
