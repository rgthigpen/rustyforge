//! Attacks and blocks chosen by play-outs (`crates/forge-ai/src/choose.rs`), and the engine's way to play a copy on from the
//! question about them.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::{ME, Position, YOU};
use forge_ai::Ai;
use forge_ai::playout::Config;
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;
use forge_engine::state::{Asking, Midway};
use forge_engine::{Agent, Choice, Decision, Game, Question};

/// Play-outs by counting, not by the clock: the same every time.
fn config(combat: bool) -> Config {
    Config { on: true, horizon: 2, budget: Duration::ZERO, cap: 24, combat, ..Config::default() }
}

#[derive(Default, Debug)]
struct Seen {
    attacks: Vec<usize>,
    blocks: Vec<(String, String)>,
    /// The plans that were on offer: their names, and for the attack how many of the picked are of each kind.
    attack_plans: Vec<(&'static str, Vec<usize>)>,
    block_plans: Vec<(&'static str, forge_ai::block::Blocks)>,
    /// How many questions were searched with play-outs.
    searched: usize,
}

struct Watched {
    ai: Ai,
    seen: Rc<RefCell<Seen>>,
}

impl Agent for Watched {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let mut seen = self.seen.borrow_mut();
        let first_attack = d.question == Question::Attack && matches!(g.asking, Some(Asking::Attack));
        let first_block =
            matches!(d.question, Question::Block(_)) && matches!(g.asking, Some(Asking::Blocks { asked: 0, .. }));
        if first_attack {
            let usual = forge_ai::attack::declare(g, d, &forge_engine::rng::JavaRandom::new(7)).picks;
            seen.attack_plans = forge_ai::choose::attack_plans(g, d, &usual, 5);
        }
        if first_block {
            let usual = forge_ai::block::plan(g, d.player);
            seen.block_plans = forge_ai::choose::block_plans(g, d.player, &usual, 5);
        }
        drop(seen);
        let answer = self.ai.decide(g, d);
        if (first_attack || first_block) && self.ai.found.take().is_some() {
            self.seen.borrow_mut().searched += 1;
        }
        let mut seen = self.seen.borrow_mut();
        match &d.question {
            Question::Attack => seen.attacks.push(answer.len()),
            Question::Block(id) => {
                for a in &answer {
                    if let Choice::Card(att) = d.choices[*a] {
                        seen.blocks.push((g.name(*id).to_owned(), g.name(att).to_owned()));
                    }
                }
            }
            _ => {}
        }
        answer
    }
}

/// Attacks with everything, blocks with the first that it can, and is otherwise the simple player.
struct Charge(Simple);

impl Agent for Charge {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        match &d.question {
            Question::Attack => (0..d.choices.len()).collect(),
            Question::Block(_) if !d.choices.is_empty() => vec![0],
            _ => self.0.decide(g, d),
        }
    }
}

fn charge() -> Box<dyn Agent> {
    Box::new(Charge(Simple::default()))
}

fn ai(combat: bool) -> Ai {
    let mut ai = Ai::new(7);
    ai.planning = false;
    ai.keep_report = true;
    ai.playouts = config(combat);
    ai
}

/// Plays one turn with the AI for me and `others` for you; their turn first if `theirs`.
fn play(p: &mut Position, theirs: bool, combat: bool) -> Seen {
    if theirs {
        p.game.active = YOU;
    }
    let seen = Rc::default();
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Watched { ai: ai(combat), seen: Rc::clone(&seen) }), Box::new(Simple::default())];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
    std::mem::take(&mut *seen.borrow_mut())
}

fn library(p: &mut Position) {
    p.put(ME, Zone::Library, &["Forest"; 40]);
    p.put(YOU, Zone::Library, &["Forest"; 40]);
}

// --- playing a copy on from the question ---

/// What two games have to have in common: who has what life, and where each card is.
fn state(g: &Game) -> String {
    let lives: Vec<i32> = g.player_ids().map(|p| g.player(p).life).collect();
    let zones: Vec<String> = g.cards.iter().map(|c| format!("{:?}", c.zone)).collect();
    format!("{lives:?} {zones:?} damage {:?}", g.cards.iter().map(|c| c.damage).collect::<Vec<_>>())
}

/// Takes a copy at the first question about the attack, or the blocks, and plays it on with the answer that is given.
struct Fork {
    inner: Charge,
    copy: Rc<RefCell<Option<Game>>>,
}

impl Agent for Fork {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.inner.decide(g, d);
        let first = matches!(
            (&d.question, &g.asking),
            (Question::Attack, Some(Asking::Attack)) | (Question::Block(_), Some(Asking::Blocks { asked: 0, .. }))
        );
        if first && self.copy.borrow().is_none() {
            let mut copy = g.clone();
            let from = if d.question == Question::Attack {
                Midway::Attack(answer.iter().map(|i| d.choices[*i].clone()).collect())
            } else {
                // the same as `Charge` does for every blocker: the first attacker that it can block
                let plan = g.block_options(d.player).into_iter().map(|(b, open, _)| (b, vec![open[0]])).collect();
                Midway::Blocks(plan)
            };
            let mut io: Vec<Box<dyn Agent>> = vec![charge(), charge()];
            copy.play_out_from(&mut io, from, 0).expect("played on");
            *self.copy.borrow_mut() = Some(copy);
        }
        answer
    }
}

fn forked(theirs: bool, mine: &[&str], yours: &[&str]) -> (Position, Option<Game>) {
    let mut p = Position::new();
    p.field(ME, mine);
    p.field(YOU, yours);
    library(&mut p);
    if theirs {
        p.game.active = YOU;
    }
    let copy = Rc::default();
    let mut agents: Vec<Box<dyn Agent>> = vec![
        if theirs { charge() } else { Box::new(Fork { inner: Charge(Simple::default()), copy: Rc::clone(&copy) }) },
        if theirs { Box::new(Fork { inner: Charge(Simple::default()), copy: Rc::clone(&copy) }) } else { charge() },
    ];
    // the copy is played to the start of the next turn; the game to the same place
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    let copy = copy.borrow_mut().take();
    (p, copy)
}

#[test]
fn a_copy_played_on_from_the_attack_question_is_the_same_game() {
    let (p, copy) = forked(false, &["Grizzly Bears", "Hill Giant", "Savannah Lions"], &["Craw Wurm", "Plain Wall"]);
    let copy = copy.expect("the question was asked");
    assert_eq!(state(&p.game), state(&copy), "{}", p.log());
}

#[test]
fn a_copy_played_on_from_the_block_question_is_the_same_game() {
    // the attackers are theirs; it is the second of the AI's questions that sees blocks already made
    let (p, copy) = forked(true, &["Grizzly Bears", "Hill Giant", "Plain Wall"], &["Craw Wurm", "Savannah Lions"]);
    let copy = copy.expect("the question was asked");
    assert_eq!(state(&p.game), state(&copy), "{}", p.log());
}

// --- the mistakes of the decision log ---

/// Blocks, with the AI at `life`, against these attackers.
fn blocks(life: i32, mine: &[&str], theirs: &[&str], combat: bool) -> Seen {
    let mut p = Position::new();
    p.field(ME, mine);
    p.field(YOU, theirs);
    library(&mut p);
    p.game.player_mut(ME).life = life;
    play(&mut p, true, combat)
}

fn attacks(life: i32, mine: &[&str], theirs: &[&str], combat: bool) -> Seen {
    let mut p = Position::new();
    p.field(ME, mine);
    p.field(YOU, theirs);
    library(&mut p);
    p.game.player_mut(YOU).life = life;
    play(&mut p, false, combat)
}

#[test]
fn a_one_one_does_not_chump_a_big_attacker_at_high_life() {
    for combat in [false, true] {
        let seen = blocks(18, &["Saproling Token"], &["Hill Giant"], combat);
        assert!(seen.blocks.is_empty(), "combat play-outs {combat}: {seen:?}");
    }
}

#[test]
fn a_one_one_does_not_chump_with_walls_at_home() {
    for combat in [false, true] {
        let seen = blocks(18, &["Saproling Token", "Plain Wall"], &["ur_4_4_elemental"], combat);
        assert!(seen.blocks.iter().all(|(b, _)| b != "Saproling Token"), "combat play-outs {combat}: {seen:?}");
    }
}

#[test]
fn a_two_two_does_not_block_what_it_cannot_kill_at_high_life() {
    for combat in [false, true] {
        let seen = blocks(20, &["Grizzly Bears"], &["Amphin Cutthroat"], combat);
        assert!(seen.blocks.is_empty(), "combat play-outs {combat}: {seen:?}");
    }
}

#[test]
fn a_two_one_does_not_attack_into_a_bigger_blocker() {
    for combat in [false, true] {
        let seen = attacks(20, &["Savannah Lions"], &["Amphin Cutthroat"], combat);
        assert_eq!(seen.attacks, vec![0], "combat play-outs {combat}: {seen:?}");
    }
}

#[test]
fn a_four_two_does_not_attack_into_a_bigger_blocker() {
    for combat in [false, true] {
        let seen = attacks(20, &["Brittle Giant"], &["Craw Wurm"], combat);
        assert_eq!(seen.attacks, vec![0], "combat play-outs {combat}: {seen:?}");
    }
}

// --- the plans ---

#[test]
fn equal_attackers_are_one_kind_in_every_plan() {
    let mut p = Position::new();
    p.field(ME, &["Goblin Token", "Goblin Token", "Goblin Token", "Goblin Token", "Grizzly Bears"]);
    p.field(YOU, &["Amphin Cutthroat"]);
    library(&mut p);
    let seen = play(&mut p, false, true);
    let plans = &seen.attack_plans;
    assert!(plans.len() >= 2 && plans.len() <= 5, "{plans:?}");
    assert_eq!(plans[0].0, "default");
    // "three of the four Goblins" is not offered unless it is what the usual attack is
    for (name, picks) in plans.iter().skip(1) {
        assert!(picks.len() != 3 || picks.len() == plans[0].1.len(), "{name}: {picks:?}");
    }
    // no two the same
    let counts: Vec<usize> = plans.iter().map(|(_, p)| p.len()).collect();
    assert!(plans.iter().enumerate().all(|(i, a)| plans.iter().skip(i + 1).all(|b| a.1 != b.1)), "{counts:?}");
    assert_eq!(seen.searched, 1, "{seen:?}");
}

#[test]
fn a_blocker_blocks_one_attacker_and_equal_blocks_are_one_plan() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears", "Plain Wall"]);
    p.field(YOU, &["Goblin Token", "Goblin Token", "Goblin Token", "Craw Wurm"]);
    library(&mut p);
    p.game.player_mut(ME).life = 9;
    let seen = play(&mut p, true, true);
    let plans = &seen.block_plans;
    assert!(plans.len() >= 2 && plans.len() <= 5, "{} plans", plans.len());
    assert_eq!(plans[0].0, "default");
    for (name, plan) in plans {
        for (b, atts) in &plan.map {
            assert!(atts.len() <= 1, "{name}: {b:?} blocks {atts:?}");
        }
    }
    let sig = |b: &forge_ai::block::Blocks| {
        let mut s: Vec<(String, String)> =
            b.map.iter().flat_map(|(x, atts)| atts.iter().map(move |a| (format!("{x:?}"), format!("{a:?}")))).collect();
        s.sort();
        s
    };
    // different plans differ in more than which of equal creatures they use: there are not 3 x 3 x 3 of them
    assert!(plans.len() <= 5);
    assert!(plans.iter().skip(1).all(|(_, b)| sig(b) != sig(&plans[0].1)) || plans[0].1.map.is_empty());
    assert_eq!(seen.searched, 1, "{seen:?}");
}
