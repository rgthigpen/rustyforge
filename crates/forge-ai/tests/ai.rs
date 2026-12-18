//! The AI at work on small positions, made from the test cards of the engine.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{ME, Position, YOU};
use forge_ai::{Ai, hidden};
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;
use forge_engine::{Agent, Choice, Decision, Game};

/// Remembers what the AI picked with priority.
struct Watched {
    ai: Ai,
    picked: Rc<RefCell<Vec<(u32, Choice)>>>,
}

impl Agent for Watched {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.ai.decide(g, d);
        if d.question == forge_engine::Question::Priority {
            self.picked.borrow_mut().push((g.turn, d.choices[answer[0]].clone()));
        }
        answer
    }
}

/// Plays `turns` turns with the AI for me and the simple player for you.
fn play(p: &mut Position, turns: u32) -> Vec<(u32, Choice)> {
    let picked = Rc::default();
    let ai = Ai::new(7);
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Watched { ai, picked: Rc::clone(&picked) }), Box::new(Simple::default())];
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
    let picked = picked.borrow().clone();
    picked
}

#[test]
fn casts_a_creature_it_can_afford_on_an_empty_board() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    play(&mut p, 1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn does_not_pass_with_a_land_and_a_spell_to_play() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain"]);
    let land = p.hand(ME, &["Mountain"])[0];
    let giant = p.hand(ME, &["Hill Giant"])[0];
    play(&mut p, 1);
    assert_eq!(p.zone(land), Zone::Battlefield);
    assert_eq!(p.zone(giant), Zone::Battlefield);
}

#[test]
fn bolts_the_best_creature_and_not_the_face() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let bolt = p.hand(ME, &["Lightning Bolt"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    play(&mut p, 1);
    assert_eq!(p.zone(bolt), Zone::Graveyard);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.life(YOU), 20);
}

#[test]
fn keeps_a_bolt_when_there_is_nothing_worth_it() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let bolt = p.hand(ME, &["Lightning Bolt"])[0];
    play(&mut p, 2);
    assert_eq!(p.zone(bolt), Zone::Hand);
    assert_eq!(p.life(YOU), 20);
}

#[test]
fn bolts_the_face_when_that_wins() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let bolt = p.hand(ME, &["Lightning Bolt"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.game.player_mut(YOU).life = 3;
    play(&mut p, 1);
    assert_eq!(p.zone(bolt), Zone::Graveyard);
    assert!(p.game.winner.is_some(), "{}", p.log());
}

#[test]
fn does_not_swap_lightning_greaves_back_and_forth() {
    let mut p = Position::new();
    p.field(ME, &["Lightning Greaves", "Grizzly Bears", "Hill Giant"]);
    let picked = play(&mut p, 4);
    let equips = picked.iter().filter(|(_, c)| matches!(c, Choice::Activate(..))).count();
    assert_eq!(equips, 1, "equipped {equips} times: {picked:?}");
}

/// What each player's hand and library hold, in order.
fn zones(g: &Game) -> Vec<(Vec<forge_engine::state::CardId>, Vec<forge_engine::state::CardId>)> {
    g.player_ids().map(|p| (g.player(p).hand.clone(), g.player(p).library.clone())).collect()
}

#[test]
fn the_copy_shows_nothing_that_the_player_may_not_know() {
    let setup = |library_first: bool, swap_hidden: bool| {
        let mut p = Position::new();
        p.hand(ME, &["Mountain", "Lightning Bolt"]);
        let yours = p.hand(YOU, &["Grizzly Bears", "Hill Giant"]);
        let mut game = p.game;
        if library_first {
            game.player_mut(ME).library.reverse();
            game.player_mut(YOU).library.reverse();
        }
        if swap_hidden {
            // one of their cards in hand and one in the library change places
            let top = game.player(YOU).library[0];
            let (a, b) = (game.player(YOU).hand.iter().position(|c| *c == yours[0]).expect("held"), 0);
            game.player_mut(YOU).hand[a] = top;
            game.player_mut(YOU).library[b] = yours[0];
            game.card_mut(top).zone = Zone::Hand;
            game.card_mut(yours[0]).zone = Zone::Library;
        }
        game
    };
    let (a, b, c) = (setup(false, false), setup(true, false), setup(false, true));
    // the arrangements are different here ...
    assert_ne!(zones(&a), zones(&b));
    assert_ne!(zones(&a), zones(&c));
    // ... and the same in what the AI plays ahead in
    let seen = |g: &Game| {
        let mut copy = g.clone();
        hidden::hide(&mut copy, ME, 99);
        (zones(&copy), g.player(YOU).hand.len())
    };
    let (sa, sb, sc) = (seen(&a), seen(&b), seen(&c));
    // the AI's own hand is kept
    assert_eq!(sa.0[0].0, a.player(ME).hand);
    assert_eq!(sa.0[1].0.len(), 2);
    assert_eq!(sa, sb);
    assert_eq!(sa, sc);
}

#[test]
fn what_it_decides_does_not_depend_on_what_it_may_not_know() {
    let decide = |reverse: bool| {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Mountain"]);
        p.hand(ME, &["Divination", "Lightning Bolt"]);
        p.hand(YOU, &["Grizzly Bears", "Hill Giant"]);
        if reverse {
            p.game.player_mut(ME).library.reverse();
            p.game.player_mut(YOU).library.reverse();
        }
        let mut ai = Ai::new(3);
        ai.keep_report = true;
        let choices = p.game.priority_choices(ME, false);
        let d =
            Decision { player: ME, question: forge_engine::Question::Priority, source: None, choices, min: 1, max: 1 };
        let answer = ai.decide(&p.game, &d);
        (answer, ai.report.clone())
    };
    assert_eq!(decide(false), decide(true));
}
