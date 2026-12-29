//! The AI at work on small positions, made from the test cards of the engine.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../rf-engine/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{ME, Position, YOU};
use rf_ai::{Ai, hidden};
use rf_engine::agents::Simple;
use rf_engine::rules::Zone;
use rf_engine::{Agent, Choice, Decision, Game};

/// Remembers what the AI picked with priority.
struct Watched {
    ai: Ai,
    picked: Rc<RefCell<Vec<(u32, Choice)>>>,
}

impl Agent for Watched {
    fn concedes(&mut self, g: &Game, p: rf_engine::PlayerId) -> bool {
        self.ai.concedes(g, p)
    }

    fn has_priority(&mut self, g: &Game, p: rf_engine::PlayerId, c: &[Choice]) -> bool {
        self.ai.has_priority(g, p, c)
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.ai.decide(g, d);
        if d.question == rf_engine::Question::Priority {
            self.picked.borrow_mut().push((g.turn, d.choices[answer[0]].clone()));
        }
        answer
    }
}

/// Plays `turns` turns with the AI for me and the simple player for you.
fn play(p: &mut Position, turns: u32) -> Vec<(u32, Choice)> {
    let picked = Rc::default();
    let mut ai = Ai::new(7).without_playouts();
    ai.planning = false;
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Watched { ai, picked: Rc::clone(&picked) }), Box::new(Simple::default())];
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
    std::mem::take(&mut *picked.borrow_mut())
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
fn keeps_burn_for_a_player_who_is_not_near_death() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    let axe = p.hand(ME, &["Lava Axe"])[0];
    play(&mut p, 2);
    assert_eq!(p.zone(axe), Zone::Hand, "{}", p.log());
    assert_eq!(p.life(YOU), 20);
}

#[test]
fn burns_the_face_with_a_spell_that_kills() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Lava Axe"]);
    p.game.player_mut(YOU).life = 5;
    play(&mut p, 1);
    assert!(p.game.winner.is_some(), "{}", p.log());
}

/// No single one of them kills, so it has to start without seeing the end.
#[test]
fn burns_out_a_player_who_is_low_with_two_spells() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain"]);
    p.hand(ME, &["Lightning Bolt", "Lightning Bolt"]);
    p.game.player_mut(YOU).life = 6;
    play(&mut p, 1);
    assert!(p.game.winner.is_some(), "{}", p.log());
}

#[test]
fn keeps_removal_when_the_only_creature_is_not_worth_it() {
    for (card, lands) in [("Lightning Bolt", "Mountain"), ("Doom Blade", "Swamp")] {
        let mut p = Position::new();
        p.field(ME, &[lands, lands]);
        let spell = p.hand(ME, &[card])[0];
        let bird = p.field(YOU, &["Ornithopter"])[0];
        play(&mut p, 1);
        assert_eq!(p.zone(spell), Zone::Hand, "{card}\n{}", p.log());
        assert_eq!(p.zone(bird), Zone::Battlefield);
    }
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
fn zones(g: &Game) -> Vec<(Vec<rf_engine::state::CardId>, Vec<rf_engine::state::CardId>)> {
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
        let mut ai = Ai::new(3).without_playouts();
        ai.keep_report = true;
        let choices = p.game.priority_choices(ME, false);
        let d = Decision {
            player: ME,
            question: rf_engine::Question::Priority,
            source: None,
            choices,
            min: 1,
            max: 1,
            about: None,
        };
        let answer = ai.decide(&p.game, &d);
        (answer, ai.report.clone())
    };
    assert_eq!(decide(false), decide(true));
}

/// Every arrangement that `hide` makes for these seeds.
fn hidden_by_seed(g: &Game, seeds: std::ops::Range<i64>) -> Vec<Game> {
    seeds
        .map(|seed| {
            let mut copy = g.clone();
            hidden::hide(&mut copy, ME, seed);
            copy
        })
        .collect()
}

#[test]
fn it_keeps_the_cards_that_were_revealed_to_it() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"]);
    let hand = p.hand(YOU, &["Grizzly Bears", "Shock", "Murder", "Hill Giant"]);
    p.hand(ME, &["Duress"]);
    p.moves(ME, &["cast Duress", "Murder"]);
    p.run(1);
    assert_eq!(p.zone(hand[2]), Zone::Graveyard, "{}", p.log());
    // the three left were shown, the library was not
    for copy in hidden_by_seed(&p.game, 0..8) {
        let mut held = copy.player(YOU).hand.clone();
        held.sort_unstable();
        let mut shown = vec![hand[0], hand[1], hand[3]];
        shown.sort_unstable();
        assert_eq!(held, shown);
    }
    let libraries: Vec<_> = hidden_by_seed(&p.game, 0..8).iter().map(|g| g.player(YOU).library.clone()).collect();
    assert!(libraries.iter().any(|l| *l != libraries[0]), "the library is still hidden");
}

#[test]
fn it_does_not_keep_what_was_shuffled_away_after_it_saw_it() {
    let make = |shuffled: bool| {
        let mut p = Position::new();
        p.field(YOU, &["Forest", "Forest"]);
        p.hand(YOU, &["Rampant Growth"]);
        // it looked at their library
        for id in p.game.player(YOU).library.clone() {
            p.game.card_mut(id).known = 1;
        }
        if shuffled {
            p.moves(YOU, &["cast Rampant Growth", "Forest"]);
            p.run(2);
        }
        p.game
    };
    let (fixed, shuffled) = (make(false), make(true));
    let layouts =
        |g: &Game| -> Vec<_> { hidden_by_seed(g, 0..8).iter().map(|c| c.player(YOU).library.clone()).collect() };
    // what it saw stays put, whatever the seed
    let kept = layouts(&fixed);
    assert!(kept.iter().all(|l| *l == fixed.player(YOU).library), "a known library is kept in order");
    // after the shuffle it knows nothing of the order
    let after = layouts(&shuffled);
    assert!(after.iter().any(|l| *l != after[0]), "{after:?}");
}

#[test]
fn it_keeps_only_the_known_places_of_its_own_library() {
    let mut p = Position::new();
    let library = p.game.player(ME).library.clone();
    p.game.card_mut(library[0]).known = 1;
    for copy in hidden_by_seed(&p.game, 0..8) {
        assert_eq!(copy.player(ME).library[0], library[0]);
    }
    let tails: Vec<_> = hidden_by_seed(&p.game, 0..8).iter().map(|g| g.player(ME).library.clone()).collect();
    assert!(tails.iter().any(|l| *l != tails[0]));
}

/// Plays `turns` turns of mine with the AI (planning, or not) against the simple player; what it did and how it went.
fn plan_game(planning: bool, turns: u32) -> (Vec<(u32, Choice)>, rf_ai::Metrics, Position) {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain"]);
    p.hand(ME, &["Mountain", "Mountain", "Grizzly Bears", "Hill Giant", "Lightning Bolt", "Mountain"]);
    p.field(YOU, &["Forest"]);
    let metrics = Rc::default();
    let picked = Rc::default();
    let mut ai = Ai::new(7).without_playouts().measured(Rc::clone(&metrics));
    ai.planning = planning;
    // the other player plays as fast as a program, so a plan is waited for
    ai.wait_for_plan = true;
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Watched { ai, picked: Rc::clone(&picked) }), Box::new(Simple::default())];
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
    drop(agents);
    let (picked, metrics) = (std::mem::take(&mut *picked.borrow_mut()), metrics.borrow().clone());
    (picked, metrics, p)
}

#[test]
fn a_plan_made_in_the_background_is_followed_on_the_next_turn() {
    let (with, m, p) = plan_game(true, 6);
    assert!(m.plan_used > 0, "no turn began with a plan: {m:?}\n{}", p.log());
    assert!(m.planned > 0, "no step was taken from a plan: {m:?}");
    let (without, _, q) = plan_game(false, 6);
    // the same things are done, whether it planned or not
    assert_eq!(p.board(ME), q.board(ME), "{}\n----\n{}", p.log(), q.log());
    let acts = |v: &[(u32, Choice)]| v.iter().filter(|(_, c)| *c != Choice::Pass).count();
    assert_eq!(acts(&with), acts(&without));
}

/// A land is played whenever one may be, even under a measure that thinks mana is worth nothing: the measure only
/// says which land (the user's rule).
#[test]
fn plays_a_land_even_when_mana_is_worth_nothing() {
    let rates = rf_ai::life::Rates { mana_short: 0.0, mana_enough: 0.0, color: 0.0, ..rf_ai::life::Rates::default() };
    let mut p = Position::new();
    let land = p.hand(ME, &["Mountain"])[0];
    let mut ai = Ai::new(7).without_playouts().valuing(rf_ai::eval::Eval::Life(rates));
    ai.planning = false;
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(ai), Box::new(Simple::default())];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    assert_eq!(p.zone(land), Zone::Battlefield, "{}", p.log());
}

/// Anyone can start to change the result of a die that lies there. The AI never wants to, and must not begin again and
/// again.
#[test]
fn leaves_the_dice_as_they_are() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest", "Island", "Island", "Island"]);
    p.field(ME, &["Pippa, Duchess of Dice", "Snickering Squirrel"]);
    p.field(YOU, &["Snickering Squirrel"]);
    common::dice(&[4, 3, 5, 2, 6]);
    let picked = play(&mut p, 6);
    assert!(p.board(ME).contains(&"Die Token"), "{}", p.log());
    assert!(picked.len() < 60, "{} choices: {picked:?}", picked.len());
}

/// Casts the first spell it can, and leaves every other question to the AI.
struct Caster(Ai);

impl Agent for Caster {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let cast = d.choices.iter().position(|c| matches!(c, Choice::Cast(_)));
        match (&d.question, cast) {
            (rf_engine::Question::Priority, Some(i)) => vec![i],
            _ => self.0.decide(g, d),
        }
    }
}

/// The cards in its library are hidden from it until it searches there.
#[test]
fn a_search_finds_the_best_card_and_not_the_first() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Forest", "Forest", "Forest", "Forest"]);
    p.hand(ME, &["Diabolic Tutor"]);
    let wurm = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Caster(Ai::new(7).without_playouts())), Box::new(Simple::default())];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    assert_eq!(p.zone(wurm), Zone::Hand, "{}", p.log());
}
