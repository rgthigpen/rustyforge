//! Boards with many equal creatures: they are decided in groups (see `forge_ai::group`), and that has to decide what
//! deciding creature by creature did, on the boards where that can be seen (a few creatures), and be right on the big ones.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{ME, Position, YOU};
use forge_engine::agents::Simple;
use forge_engine::{Agent, Choice, Decision, Game, Question};

/// What a player answered to the questions of combat.
#[derive(Default, Debug, PartialEq, Eq, Clone)]
struct Seen {
    /// The names of what attacked.
    attackers: Vec<String>,
    /// Who blocked what, by name.
    blocks: Vec<(String, String)>,
}

struct Watched<A: Agent> {
    ai: A,
    seen: Rc<RefCell<Seen>>,
}

impl<A: Agent> Agent for Watched<A> {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.ai.decide(g, d);
        let mut seen = self.seen.borrow_mut();
        match &d.question {
            Question::Attack => {
                for a in &answer {
                    if let Choice::Attack(id, _) = d.choices[*a] {
                        seen.attackers.push(g.name(id).to_owned());
                    }
                }
            }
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

    fn concedes(&mut self, g: &Game, p: forge_engine::PlayerId) -> bool {
        self.ai.concedes(g, p)
    }

    fn has_priority(&mut self, g: &Game, p: forge_engine::PlayerId, c: &[Choice]) -> bool {
        self.ai.has_priority(g, p, c)
    }

    fn settled(&mut self, g: &Game, d: &Decision, a: &[usize]) {
        self.ai.settled(g, d, a)
    }
}

/// Attacks with everything it can, blocks with whatever it can, and is otherwise the simple player.
struct Charge(Simple);

impl Agent for Charge {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        match &d.question {
            Question::Attack => {
                let mut seen = std::collections::HashSet::new();
                (0..d.choices.len())
                    .filter(|i| matches!(&d.choices[*i], Choice::Attack(id, _) if seen.insert(*id)))
                    .collect()
            }
            Question::Block(_) if !d.choices.is_empty() => vec![0],
            _ => self.0.decide(g, d),
        }
    }
}

fn simple() -> Box<dyn Agent> {
    Box::new(Simple::default())
}

fn charging() -> Box<dyn Agent> {
    Box::new(Charge(Simple::default()))
}

/// One turn, the first player is the AI under test.
fn play(
    mut p: Position,
    ai: Box<dyn Agent>,
    other: fn() -> Box<dyn Agent>,
    seen: &Rc<RefCell<Seen>>,
    turns: u32,
) -> Seen {
    let mut agents: Vec<Box<dyn Agent>> = vec![ai, other()];
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    std::mem::take(&mut *seen.borrow_mut())
}

fn new_ai(seed: i64) -> forge_ai::Ai {
    forge_ai::Ai::new(seed).unplanned().without_playouts()
}

fn old_ai(seed: i64) -> forge_ai_base::Ai {
    forge_ai_base::Ai::new(seed).unplanned().without_playouts()
}

/// The AI attacks at its own turn.
fn attacks_with(make: &dyn Fn(Rc<RefCell<Seen>>) -> Box<dyn Agent>, mine: &[&str], theirs: &[&str], life: i32) -> Seen {
    let mut p = Position::new();
    p.field(ME, mine);
    p.field(YOU, theirs);
    p.game.player_mut(YOU).life = life;
    let seen = Rc::default();
    play(p, make(Rc::clone(&seen)), simple, &seen, 1)
}

/// The AI is attacked at the other player's turn.
fn blocks_with(make: &dyn Fn(Rc<RefCell<Seen>>) -> Box<dyn Agent>, mine: &[&str], theirs: &[&str], life: i32) -> Seen {
    let mut p = Position::new();
    p.field(ME, mine);
    p.field(YOU, theirs);
    p.game.player_mut(ME).life = life;
    p.game.active = YOU;
    let seen = Rc::default();
    let mut agents: Vec<Box<dyn Agent>> = vec![make(Rc::clone(&seen)), charging()];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("played");
    std::mem::take(&mut *seen.borrow_mut())
}

fn new_player(seen: Rc<RefCell<Seen>>) -> Box<dyn Agent> {
    Box::new(Watched { ai: new_ai(7), seen })
}

fn old_player(seen: Rc<RefCell<Seen>>) -> Box<dyn Agent> {
    Box::new(Watched { ai: old_ai(7), seen })
}

const POOL: [&str; 14] = [
    "Grizzly Bears",
    "Hill Giant",
    "Serra Angel",
    "Typhoid Rats",
    "Giant Spider",
    "Youthful Knight",
    "Colossal Dreadmaw",
    "Plain Wall",
    "Llanowar Elves",
    "Goblin Token",
    "Air Elemental",
    "Wall of Wood",
    "Savannah Lions",
    "Fencing Ace",
];

/// Creatures that are worth different amounts to the AI, so that there is no tie between different kinds to break
/// (which of two kinds that are worth the same is taken first is arbitrary, and the order that they are listed in
/// decides it; grouped, a kind comes first as a whole).
const DISTINCT: [&str; 7] = [
    "Grizzly Bears",
    "Hill Giant",
    "Serra Angel",
    "Typhoid Rats",
    "Youthful Knight",
    "Llanowar Elves",
    "Air Elemental",
];

/// A board of a few creatures, from a number. Equal creatures are common: that is the point.
fn board(seed: &mut u64, most: usize, pool: &[&'static str]) -> Vec<&'static str> {
    let mut next = |n: usize| {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % n as u64) as usize
    };
    // few kinds, so that there are several of each
    let kinds: Vec<&str> = (0..1 + next(3)).map(|_| pool[next(pool.len())]).collect();
    (0..1 + next(most)).map(|_| kinds[next(kinds.len())]).collect()
}

fn sorted(mut s: Seen) -> Seen {
    s.attackers.sort();
    s.blocks.sort();
    s
}

#[test]
fn small_boards_are_decided_as_before() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let (mut same, mut different) = (0, Vec::new());
    let (mut attacked, mut blocked) = (0, 0);
    for case in 0..250 {
        let (mine, theirs) = (board(&mut seed, 6, &POOL), board(&mut seed, 6, &POOL));
        let life = [20, 20, 8, 3][case % 4];
        for defends in [false, true] {
            let go = |make: &dyn Fn(Rc<RefCell<Seen>>) -> Box<dyn Agent>| {
                let seen = if defends {
                    blocks_with(make, &mine, &theirs, life)
                } else {
                    attacks_with(make, &mine, &theirs, life)
                };
                sorted(seen)
            };
            let (new, old) = (go(&new_player), go(&old_player));
            if new == old {
                same += 1;
                attacked += usize::from(!new.attackers.is_empty());
                blocked += usize::from(!new.blocks.is_empty());
            } else {
                different.push(format!(
                    "{} {mine:?} against {theirs:?}, life {life}:\n  new {new:?}\n  old {old:?}",
                    if defends { "blocking" } else { "attacking" }
                ));
            }
        }
    }
    assert!(attacked > 40 && blocked > 40, "too little happened: {attacked} attacks, {blocked} blocks");
    assert!(different.is_empty(), "{same} the same, {} different:\n{}", different.len(), different.join("\n"));
}

/// Bigger boards: the same, as long as equal-looking different creatures are not interleaved (there is one kind of
/// each strength here, so that how ties are broken does not show).
#[test]
fn bigger_boards_are_decided_as_before() {
    let mut seed = 0x1234_5678_9abc_def1_u64;
    let (mut same, mut different) = (0, Vec::new());
    for case in 0..300 {
        let (mine, theirs) = (board(&mut seed, 24, &DISTINCT), board(&mut seed, 24, &DISTINCT));
        let life = [20, 12, 5][case % 3];
        for defends in [false, true] {
            let go = |make: &dyn Fn(Rc<RefCell<Seen>>) -> Box<dyn Agent>| {
                let seen = if defends {
                    blocks_with(make, &mine, &theirs, life)
                } else {
                    attacks_with(make, &mine, &theirs, life)
                };
                sorted(seen)
            };
            let (new, old) = (go(&new_player), go(&old_player));
            if new == old {
                same += 1;
            } else {
                different.push(format!(
                    "{} {mine:?} against {theirs:?}, life {life}:\n  new {new:?}\n  old {old:?}",
                    if defends { "blocking" } else { "attacking" }
                ));
            }
        }
    }
    assert!(different.is_empty(), "{same} the same, {} different:\n{}", different.len(), different.join("\n"));
}

#[test]
fn a_big_blocker_blocks_one_of_many_equal_attackers_never_the_group() {
    for elves in [3, 6, 40] {
        let attackers = vec!["Llanowar Elves"; elves];
        let seen = blocks_with(&new_player, &["Air Elemental"], &attackers, 20);
        // one blocker blocks one attacker: which of the Elves does not matter, and not all of them
        assert_eq!(seen.blocks, vec![("Air Elemental".to_owned(), "Llanowar Elves".to_owned())], "{elves} Elves");
        let old = sorted(blocks_with(&old_player, &["Air Elemental"], &attackers, 20));
        assert_eq!(sorted(seen), old);
    }
}

#[test]
fn the_big_attacker_is_a_kind_of_its_own() {
    let mut p = Position::new();
    let elves = p.field(YOU, &["Llanowar Elves"; 5]);
    let big = p.field(YOU, &["Colossal Dreadmaw"])[0];
    let kinds = forge_ai::group::kinds(&p.game, &[elves.clone(), vec![big]].concat(), |_| ());
    let sizes: Vec<usize> = kinds.iter().map(Vec::len).collect();
    assert_eq!(sizes, vec![5, 1]);
    // one that is hurt, or bigger, or tapped, is not like the others
    p.game.card_mut(elves[1]).damage = 1;
    p.game.card_mut(elves[3]).tapped = true;
    let kinds = forge_ai::group::kinds(&p.game, &[elves.clone(), vec![big]].concat(), |_| ());
    let sizes: Vec<usize> = kinds.iter().map(Vec::len).collect();
    assert_eq!(sizes, vec![3, 1, 1, 1]);
    // the same attacks, but not at the same player, are two kinds
    let kinds = forge_ai::group::kinds(&p.game, &elves, |id| usize::from(id == elves[0]));
    assert_eq!(kinds.len(), 4);
}

#[test]
fn with_the_big_one_among_many_small_ones_the_blocks_stay_apart() {
    // the Dreadmaw can only be chump blocked by one creature at a time, and the Elves are blocked by what kills them
    let mut attackers = vec!["Llanowar Elves"; 8];
    attackers.push("Colossal Dreadmaw");
    let mine = ["Air Elemental", "Air Elemental", "Serra Angel", "Grizzly Bears", "Grizzly Bears"];
    for life in [20, 6] {
        let new = blocks_with(&new_player, &mine, &attackers, life);
        let old = blocks_with(&old_player, &mine, &attackers, life);
        // a blocker blocks one attacker
        let blockers = new.blocks.len();
        assert!(blockers <= mine.len(), "{new:?}");
        assert_eq!(sorted(new), sorted(old), "life {life}");
    }
}

#[test]
fn the_sizes_of_an_attack_by_kind_are_as_before() {
    // 12 Elves and 3 Bears against Giants: how many of each go depends on how many the next attack needs at home
    let mine: Vec<&str> = [vec!["Llanowar Elves"; 12], vec!["Grizzly Bears"; 3]].concat();
    let theirs = vec!["Hill Giant"; 8];
    for life in [20, 12, 8] {
        let new = sorted(attacks_with(&new_player, &mine, &theirs, life));
        let old = sorted(attacks_with(&old_player, &mine, &theirs, life));
        assert_eq!(new, old, "life {life}");
        let count = |s: &Seen, name: &str| s.attackers.iter().filter(|n| *n == name).count();
        assert!(count(&new, "Llanowar Elves") <= 12 && count(&new, "Grizzly Bears") <= 3);
    }
}

#[test]
fn a_crowded_board_is_decided_quickly() {
    let crowd = vec!["Llanowar Elves"; 200];
    let started = std::time::Instant::now();
    let attacked = attacks_with(&new_player, &crowd, &crowd, 20);
    let blocked = blocks_with(&new_player, &crowd, &crowd, 20);
    // each of the two takes about a hundredth of a second when optimized, and a second at the very most in a debug build
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    assert!(attacked.attackers.len() <= 200 && blocked.blocks.len() <= 200);
}
