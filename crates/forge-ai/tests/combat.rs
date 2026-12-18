//! The AI in combat: who it attacks with, what it blocks, and how it divides damage.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../forge-engine/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::{ME, Position, YOU};
use forge_ai::Ai;
use forge_engine::agents::Simple;
use forge_engine::rules::Zone;
use forge_engine::state::{Attack, CardId, Combat, Obj, PlayerId, Target};
use forge_engine::{Agent, Choice, Decision, Game, Question};

/// What the AI answered to questions of combat: attackers it chose, blockers it chose.
#[derive(Default, Debug)]
struct Seen {
    attacks: Vec<usize>,
    blocks: Vec<(String, String)>,
    aggression: Vec<u8>,
}

struct Watched {
    ai: Ai,
    seen: Rc<RefCell<Seen>>,
}

impl Agent for Watched {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.ai.decide(g, d);
        let mut seen = self.seen.borrow_mut();
        match &d.question {
            Question::Attack => {
                seen.attacks.push(answer.len());
                seen.aggression.push(self.ai.aggression);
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
}

/// Attacks with everything it can, blocks with whatever it can, and is otherwise the simple player.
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

/// Plays `turns` turns with the AI at `me` and `others` (charging or simple) for the rest.
fn play_as(p: &mut Position, me: usize, others: fn() -> Box<dyn Agent>, turns: u32) -> Seen {
    let seen = Rc::default();
    let n = p.game.player_ids().count();
    let mut agents: Vec<Box<dyn Agent>> = (0..n)
        .map(|i| {
            if i == me {
                Box::new(Watched { ai: Ai::new(7).without_playouts().unplanned(), seen: Rc::clone(&seen) })
                    as Box<dyn Agent>
            } else {
                others()
            }
        })
        .collect();
    let until = p.game.turn + turns;
    p.game.resume(&mut agents, until).expect("played");
    p.game.check().expect("a sound game");
    std::mem::take(&mut *seen.borrow_mut())
}

/// Their turn first: the AI only defends.
fn theirs(p: &mut Position) {
    p.game.active = YOU;
}

fn charging() -> Box<dyn Agent> {
    Box::new(Charge(Simple::default()))
}

fn simple() -> Box<dyn Agent> {
    Box::new(Simple::default())
}

fn alive(g: &Game, p: PlayerId) -> bool {
    g.alive().contains(&p)
}

#[test]
fn attacks_with_what_cannot_be_blocked_for_the_win() {
    let mut p = Position::new();
    p.field(ME, &["Serra Angel", "Grizzly Bears"]);
    p.field(YOU, &["Plain Wall"]);
    p.game.player_mut(YOU).life = 4;
    let seen = play_as(&mut p, 0, simple, 1);
    assert!(p.game.winner == Some(Some(ME)), "{seen:?}\n{}", p.log());
}

#[test]
fn attacks_into_a_blocker_that_cannot_hurt_it() {
    let mut p = Position::new();
    let giant = p.field(ME, &["Hill Giant"])[0];
    p.field(YOU, &["Plain Wall"]);
    let seen = play_as(&mut p, 0, simple, 1);
    assert_eq!(seen.attacks, vec![1], "{seen:?}");
    assert_eq!(p.zone(giant), Zone::Battlefield);
}

#[test]
fn does_not_attack_into_a_bigger_blocker_for_nothing() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Hill Giant"]);
    let seen = play_as(&mut p, 0, simple, 1);
    assert_eq!(seen.attacks, vec![0], "{seen:?}");
    assert_eq!(p.zone(bears), Zone::Battlefield);
    assert_eq!(p.life(YOU), 20);
}

#[test]
fn attacks_with_a_bigger_creature_into_a_smaller_blocker() {
    let mut p = Position::new();
    p.field(ME, &["Hill Giant", "Hill Giant"]);
    p.field(YOU, &["Grizzly Bears"]);
    let seen = play_as(&mut p, 0, simple, 1);
    assert!(seen.attacks[0] >= 1, "{seen:?}\n{}", p.log());
}

#[test]
fn first_strike_attacker_goes_into_a_blocker_that_it_kills_first() {
    let mut p = Position::new();
    let knight = p.field(ME, &["Youthful Knight"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let seen = play_as(&mut p, 0, simple, 1);
    assert_eq!(seen.attacks, vec![1], "{seen:?}");
    assert_eq!(p.zone(knight), Zone::Battlefield, "{}", p.log());
    assert!(p.zone(bears) == Zone::Battlefield || p.zone(bears) == Zone::Graveyard);
}

#[test]
fn does_not_attack_into_a_first_striker_that_kills_it() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Youthful Knight"]);
    let seen = play_as(&mut p, 0, simple, 1);
    assert_eq!(seen.attacks, vec![0], "{seen:?}");
}

#[test]
fn does_not_attack_a_lone_creature_into_deathtouch() {
    let mut p = Position::new();
    p.field(ME, &["Hill Giant"]);
    p.field(YOU, &["Typhoid Rats"]);
    let seen = play_as(&mut p, 0, simple, 1);
    assert_eq!(seen.attacks, vec![0], "{seen:?}");
}

#[test]
fn does_not_chump_block_when_life_is_fine() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Hill Giant"]);
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert!(seen.blocks.is_empty(), "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield);
    assert_eq!(p.life(ME), 17);
}

#[test]
fn chump_blocks_to_survive() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Hill Giant"]);
    p.game.player_mut(ME).life = 4;
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert_eq!(seen.blocks.len(), 1, "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(bears), Zone::Graveyard);
    assert_eq!(p.life(ME), 4);
}

#[test]
fn blocks_when_it_kills_the_attacker_and_lives() {
    let mut p = Position::new();
    let giant = p.field(ME, &["Hill Giant"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert_eq!(seen.blocks.len(), 1, "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(giant), Zone::Battlefield);
    assert_eq!(p.zone(bears), Zone::Graveyard);
}

#[test]
fn trades_a_cheap_deathtouch_creature_for_a_big_one() {
    let mut p = Position::new();
    let rats = p.field(ME, &["Typhoid Rats"])[0];
    let giant = p.field(YOU, &["Giant Spider"])[0];
    p.game.player_mut(ME).life = 10;
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert_eq!(seen.blocks.len(), 1, "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(rats), Zone::Graveyard);
}

#[test]
fn does_not_trade_evenly_when_it_has_life_to_spare() {
    let mut p = Position::new();
    p.field(ME, &["Hill Giant"]);
    p.field(YOU, &["Hill Giant"]);
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert!(seen.blocks.is_empty(), "{seen:?}");
    assert_eq!(p.life(ME), 17);
}

#[test]
fn blocks_a_first_striker_only_with_what_survives_it() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Youthful Knight"]);
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    // the knight would kill the bears before they hit
    assert!(seen.blocks.is_empty(), "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield);
}

#[test]
fn double_blocks_to_kill_a_big_attacker() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.game.player_mut(ME).life = 10;
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert_eq!(seen.blocks.len(), 2, "{seen:?}\n{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
}

#[test]
fn divides_trample_damage_with_lethal_to_the_blocker_and_the_rest_to_the_player() {
    let mut p = Position::new();
    p.field(ME, &["Colossal Dreadmaw"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    play_as(&mut p, 0, charging, 1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

/// What the AI answers when `from` is blocked by `blockers` (in this order) and asked how much `to` gets, with `left`
/// damage still to give.
fn assigns(p: &Position, from: CardId, blockers: &[CardId], to: CardId, amounts: Vec<i32>) -> i32 {
    let mut game = p.game.clone();
    let obj = |id: CardId| Obj { id, stay: game.card(id).stay };
    game.combat = Some(Combat {
        attacks: vec![Attack {
            attacker: obj(from),
            defender: Target::Player(YOU),
            band: 0,
            blocked: true,
            blockers: blockers.iter().map(|b| obj(*b)).collect(),
        }],
        ..Combat::default()
    });
    let choices = amounts.iter().copied().map(Choice::Number).collect();
    let d = Decision {
        player: ME,
        question: Question::CombatDamage(from, to),
        source: None,
        choices,
        min: 1,
        max: 1,
        about: None,
    };
    let answer = Ai::new(1).without_playouts().decide(&game, &d);
    amounts[answer[0]]
}

#[test]
fn kills_the_more_valuable_blocker_when_it_cannot_kill_both() {
    let mut p = Position::new();
    let giant = p.field(ME, &["Hill Giant"])[0];
    let rats = p.field(YOU, &["Typhoid Rats"])[0];
    let other = p.field(YOU, &["Hill Giant"])[0];
    // 3 damage: the usual way gives 1 to the rats and 2 to the giant, which kills only the rats
    assert_eq!(assigns(&p, giant, &[rats, other], rats, vec![1, 0, 2, 3]), 0);
    assert_eq!(assigns(&p, giant, &[other], other, vec![3]), 3);
}

#[test]
fn gives_lethal_to_every_blocker_and_the_rest_to_the_player_with_trample() {
    let mut p = Position::new();
    let wurm = p.field(ME, &["Colossal Dreadmaw"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let giant = p.field(YOU, &["Hill Giant"])[0];
    assert_eq!(assigns(&p, wurm, &[bears, giant], bears, vec![2, 0, 1, 3, 4, 5, 6]), 2);
    assert_eq!(assigns(&p, wurm, &[giant], giant, vec![3, 4, 5]), 3);
}

#[test]
fn a_creature_that_has_to_block_blocks() {
    let mut p = Position::new();
    p.field(ME, &["Razorgrass Screen"]);
    p.field(YOU, &["Grizzly Bears"]);
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    assert_eq!(seen.blocks.len(), 1, "{seen:?}\n{}", p.log());
}

#[test]
fn blocks_a_menace_attacker_with_two_or_not_at_all() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.field(YOU, &["Boggart Brute"]);
    p.game.player_mut(ME).life = 10;
    theirs(&mut p);
    let seen = play_as(&mut p, 0, charging, 1);
    // a lone block is not allowed; either both block, or none does and the damage goes through
    assert!(seen.blocks.len() == 2 || seen.blocks.is_empty(), "{seen:?}\n{}", p.log());
    assert!(p.zone(bears[0]) == Zone::Battlefield || p.zone(bears[1]) == Zone::Battlefield);
}

#[test]
fn attacks_the_player_that_it_can_kill_in_a_crowd() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Grizzly Bears"]);
    p.game.player_mut(PlayerId(2)).life = 2;
    play_as(&mut p, 0, simple, 1);
    assert!(!alive(&p.game, PlayerId(2)), "{}", p.log());
    assert_eq!(p.life(YOU), 20);
}
