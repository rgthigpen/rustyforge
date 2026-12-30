//! How the AI votes.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../rf-engine/tests/common/mod.rs"]
mod common;

use common::{ME, Position, YOU};
use rf_ai::Ai;
use rf_engine::decide::Wanted;
use rf_engine::rules::Zone;
use rf_engine::state::{CardId, PlayerId, Voting};
use rf_engine::{Agent, Choice, Decision, Question};

const THIRD: PlayerId = PlayerId(2);

/// How I vote about something of `by`, after these votes.
fn votes(p: &mut Position, by: PlayerId, logic: &str, choices: Vec<Choice>, cast: &[(usize, PlayerId)]) -> usize {
    let cast = cast.iter().map(|(i, who)| (choices[*i].clone(), *who)).collect();
    p.game.voting = Some(Voting { by, logic: Some(logic.to_owned()), cast });
    let question = Question::Choose(Wanted::Vote);
    let d = Decision { player: ME, question, source: None, choices, min: 1, max: 1, about: None };
    let answer = Ai::new(1).decide(&p.game, &d);
    assert!(d.allows(&answer), "{answer:?}");
    answer[0]
}

fn two() -> Vec<Choice> {
    vec![Choice::Mode("First".into()), Choice::Mode("Second".into())]
}

fn cards(ids: &[CardId]) -> Vec<Choice> {
    ids.iter().copied().map(Choice::Card).collect()
}

/// Four players, all of them the AI, and Ada's portal: what is left of it after her upkeep.
fn portal(boards: [usize; 4]) -> (Position, CardId) {
    let mut p = Position::with_players(4);
    for (i, n) in boards.into_iter().enumerate() {
        p.field(PlayerId(i as u8), &vec!["Craw Wurm"; n]);
    }
    let portal = p.field(YOU, &["Coercive Portal"])[0];
    let mut agents: Vec<Box<dyn Agent>> =
        (0..4).map(|i| Box::new(Ai::new(i).unplanned().without_playouts()) as Box<dyn Agent>).collect();
    let until = p.game.turn + 2;
    p.game.resume(&mut agents, until).expect("played");
    (p, portal)
}

#[test]
fn a_portal_does_not_blow_up_a_table_that_is_even() {
    let (p, portal) = portal([2, 2, 2, 2]);
    assert_eq!(p.zone(portal), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_portal_goes_off_when_most_are_far_behind_one_player() {
    let (p, portal) = portal([0, 0, 0, 5]);
    assert_eq!(p.zone(portal), Zone::Graveyard, "{}", p.log());
    assert!(!p.board(THIRD).contains(&"Craw Wurm"));
}

#[test]
fn does_not_vote_for_its_own_card() {
    let mut p = Position::with_players(3);
    let mine = p.field(ME, &["Shivan Dragon"])[0];
    let theirs = p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
    let all = [mine, theirs[0], theirs[1]];
    assert_eq!(votes(&mut p, THIRD, "Judgment", cards(&all), &[]), 2, "the best of the others");
    assert_eq!(votes(&mut p, THIRD, "Judgment", cards(&all), &[(1, THIRD)]), 1, "with the first vote");
    assert_eq!(votes(&mut p, THIRD, "Judgment", cards(&all), &[(0, THIRD)]), 2, "not with it against itself");
    assert_eq!(votes(&mut p, THIRD, "Judgment", cards(&all[..1]), &[]), 0, "nothing else to vote for");
}

#[test]
fn gives_an_opponent_as_little_as_it_can() {
    let mut p = Position::new();
    // an extra turn or three cards
    assert_eq!(votes(&mut p, ME, "Always", two(), &[]), 0);
    assert_eq!(votes(&mut p, YOU, "Always", two(), &[]), 1);
    // a counter or a token
    assert_eq!(votes(&mut p, ME, "StrengthOrNumbers", two(), &[]), 1);
    assert_eq!(votes(&mut p, YOU, "StrengthOrNumbers", two(), &[]), 0);
    // cards that come back to their hand from their graveyard
    let dead = p.put(YOU, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears"]);
    assert_eq!(votes(&mut p, YOU, "Judgment", cards(&dead), &[]), 1);
    assert_eq!(votes(&mut p, YOU, "Judgment", cards(&dead), &[(0, YOU)]), 0, "no second card");
}

#[test]
fn loses_what_it_does_not_have() {
    let mut p = Position::new();
    p.hand(ME, &["Grizzly Bears", "Craw Wurm"]);
    assert_eq!(votes(&mut p, YOU, "DeathOrTaxes", two(), &[]), 0, "no creature to sacrifice");
    assert_eq!(votes(&mut p, YOU, "Torture", two(), &[]), 0);
    p.field(ME, &["Shivan Dragon"]);
    assert_eq!(votes(&mut p, YOU, "DeathOrTaxes", two(), &[]), 1);
    assert_eq!(votes(&mut p, YOU, "Torture", two(), &[]), 1);
    p.game.player_mut(ME).life = 4;
    assert_eq!(votes(&mut p, YOU, "Torture", two(), &[]), 0, "rather a creature than the game");
}

#[test]
fn votes_for_itself_to_draw_and_for_the_strongest_to_be_hurt() {
    let mut p = Position::with_players(4);
    p.field(PlayerId(3), &["Shivan Dragon"]);
    let players = |of: &[u8]| of.iter().map(|i| Choice::Player(PlayerId(*i))).collect::<Vec<_>>();
    assert_eq!(votes(&mut p, YOU, "", players(&[1, 0, 2, 3]), &[]), 1);
    assert_eq!(votes(&mut p, YOU, "", players(&[1, 2, 3]), &[]), 2);
}

#[test]
fn votes_at_random_where_the_card_says_nothing() {
    let p = Position::new();
    let question = Question::Choose(Wanted::Vote);
    let d = Decision { player: ME, question, source: None, choices: two(), min: 1, max: 1, about: None };
    let mut ai = Ai::new(1);
    let all: Vec<_> = (0..20).map(|_| ai.decide(&p.game, &d)).collect();
    assert!(all.contains(&vec![0]) && all.contains(&vec![1]), "{all:?}");
}
