//! A computer player that plays ahead on copies of the game (stage 1).
//!
//! When it has priority it tries each thing it may do on a copy of the game, lets what that puts on the stack resolve,
//! and scores the position (Forge: `SpellAbilityPicker`, `GameStateEvaluator`). It does the best one, or passes if
//! nothing is clearly better than that. Combat (stage 2) is decided in [`attack`], [`block`] and [`fight`]; every other
//! question (stage 3) in [`answer`], or on copies when it comes up while an action is played out: the first choice
//! that an action asks of the player (targets, X, modes, kicker, "may" and "pay or") is tried both ways.
//!
//! - **No peeking:** the copy is stripped of what the player may not know first, see [`hidden`].
//! - **Only real options:** the engine offers what can be done and paid for; nothing else is looked at, and
//!   equal cards (five Goblin tokens, three Mountains) are one question.
//! - **No action only because it is possible:** an action has to make the position better by a margin, and a free
//!   one is not repeated unless that improves it.
//! - **Cost:** at most [`Budget::sims`] copies and [`Budget::time`] for one decision; a position that was looked at
//!   and where it passed is not looked at again until something changes.

pub mod answer;
pub mod attack;
pub mod block;
pub mod eval;
pub mod fight;
pub mod hidden;

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use forge_cards::CoreType;
use forge_engine::agents::Simple;
use forge_engine::decide::{Agent, Choice, Decision, Question};
use forge_engine::rng::JavaRandom;
use forge_engine::rules::Zone;
use forge_engine::state::{CardId, Game, PlayerId};

use crate::eval::DeckStats;

/// How much better than passing an action has to make the position (in the points of [`eval::score`], where a card
/// in hand is worth 5 and a point of life 2).
pub const MARGIN: i64 = 2;

/// Resolutions allowed while looking at the result of one action.
const RESOLUTIONS: usize = 40;

/// Actions in one turn, so that nothing can go on forever.
const MOST_ACTIONS: usize = 120;

/// The most targets for which each is tried.
const MOST_TARGETS: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Copies played on for one decision.
    pub sims: usize,
    /// No new copy is started after this long.
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Self {
        Self { sims: 40, time: Duration::from_millis(300) }
    }
}

/// What the decisions cost, to be read afterwards.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    /// Decisions about priority where something could be done, so a position was looked at or found known.
    pub decisions: u64,
    /// Of those, the ones that looked at copies.
    pub searched: u64,
    pub sims: u64,
    /// The time of the ones that looked at copies.
    pub total: Duration,
    pub longest: Duration,
    /// Actions taken, and passes with something to do.
    pub acted: u64,
    pub passed: u64,
}

impl Metrics {
    pub fn average(&self) -> Duration {
        self.total / u32::try_from(self.searched.max(1)).unwrap_or(u32::MAX)
    }
}

/// What the player can do about priority, and what that is worth: for the tests and for finding out why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The score of passing.
    pub pass: i64,
    /// What each action tried was worth, and the target it was tried with, if it had several.
    pub tried: Vec<(Choice, i64, Option<Choice>)>,
}

/// The first choice that an action asked its player for in a copy, and what was answered.
struct Seen {
    question: Question,
    choices: Vec<Choice>,
    min: usize,
    taken: Vec<usize>,
}

/// What to answer at the first choice of a copy instead of the usual.
#[derive(Clone, Debug)]
enum Pick {
    Usual,
    These(Vec<usize>),
}

/// The questions that are tried both ways: they come up while an action is played, and what it is worth depends on them.
fn varies(q: &Question) -> bool {
    matches!(
        q,
        Question::Target { .. }
            | Question::X
            | Question::Times(_)
            | Question::MoreMana { .. }
            | Question::Mode
            | Question::Extra(_)
            | Question::OneCost
            | Question::Gift
            | Question::PlayAs
            | Question::May(_)
            | Question::PayUnless { .. }
            | Question::PayTrigger(_)
            | Question::Replacement
    )
}

/// Plays like [`answer`] in a copy of the game, except that it answers the first question that is tried both ways
/// with what it has been told to.
struct Probe {
    me: PlayerId,
    inner: Simple,
    memory: answer::Memory,
    pick: Pick,
    seen: Rc<RefCell<Option<Seen>>>,
}

impl Agent for Probe {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let usual = match answer::choose(g, d, &mut self.memory) {
            Some(a) => a,
            None => self.inner.decide(g, d),
        };
        let few = d.max == 1 && d.min <= 1 && !d.choices.is_empty() && (d.choices.len() > 1 || d.min == 0);
        if d.player == self.me && varies(&d.question) && few && self.seen.borrow().is_none() {
            let taken = match &self.pick {
                Pick::These(a) if d.allows(a) => a.clone(),
                _ => usual,
            };
            *self.seen.borrow_mut() = Some(Seen {
                question: d.question.clone(),
                choices: d.choices.clone(),
                min: d.min,
                taken: taken.clone(),
            });
            return taken;
        }
        usual
    }
}

/// The result of one action in a copy.
struct Run {
    score: i64,
    seen: Option<Seen>,
}

/// The answer to the first choice of an action that was found best, if the same question is asked again.
struct Pin {
    question: Question,
    choices: Vec<Choice>,
    answer: Vec<usize>,
}

pub struct Ai {
    rng: JavaRandom,
    simple: Simple,
    pub budget: Budget,
    metrics: Rc<RefCell<Metrics>>,
    /// The last thing worked out, if asked to keep it.
    pub report: Option<Report>,
    pub keep_report: bool,
    turn: u32,
    /// Free actions taken this turn, and how good the position was afterwards.
    taken: Vec<(CardId, usize, i64)>,
    actions: usize,
    /// The position in which passing was found best, so that it is not looked at again.
    quiet: Option<u64>,
    /// What the first choice of the action just chosen was found best with: for the question that asks it again.
    pin: Option<Pin>,
    /// What it has to remember for the questions outside priority.
    memory: answer::Memory,
    /// Who blocks what in the combat that is being declared.
    blocks: block::Blocks,
    /// The attack that was declared last was all out, so exerting is worth it.
    assault: bool,
    /// What the last attack was like, for the tests.
    pub aggression: u8,
}

impl Ai {
    pub fn new(seed: i64) -> Self {
        Self {
            rng: JavaRandom::new(seed),
            simple: Simple::default(),
            budget: Budget::default(),
            metrics: Rc::default(),
            report: None,
            keep_report: false,
            turn: 0,
            taken: Vec::new(),
            actions: 0,
            quiet: None,
            pin: None,
            memory: answer::Memory::default(),
            blocks: block::Blocks::default(),
            assault: false,
            aggression: 0,
        }
    }

    /// Writes down what decisions cost in `metrics`, which the caller keeps.
    pub fn measured(mut self, metrics: Rc<RefCell<Metrics>>) -> Self {
        self.metrics = metrics;
        self
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics.borrow().clone()
    }

    /// The copy to play ahead in: nothing in it that `me` could not know, and chance of its own.
    fn copy(g: &Game, me: PlayerId, seed: i64) -> Game {
        let mut copy = g.clone();
        copy.log = None;
        copy.guarded = true;
        copy.rng = JavaRandom::new(seed ^ 0x5eed);
        hidden::hide(&mut copy, me, seed);
        copy
    }

    /// Does `choice` (or only lets the stack resolve) in a copy and scores what comes of it.
    fn run(
        &self,
        g: &Game,
        me: PlayerId,
        seed: i64,
        stats: &DeckStats,
        choice: Option<&Choice>,
        pick: &Pick,
    ) -> Option<Run> {
        let mut copy = Self::copy(g, me, seed);
        let seen = Rc::new(RefCell::new(None));
        let mut io: Vec<Box<dyn Agent>> = copy
            .player_ids()
            .map(|p| {
                let probe = Probe {
                    me,
                    inner: Simple::default(),
                    memory: answer::Memory::default(),
                    pick: pick.clone(),
                    seen: Rc::clone(&seen),
                };
                if p == me { Box::new(probe) as Box<dyn Agent> } else { Box::new(Simple::default()) }
            })
            .collect();
        if let Some(choice) = choice
            && !copy.try_action(&mut io, me, choice).ok()?
        {
            return None;
        }
        copy.resolve_stack(&mut io, RESOLUTIONS).ok()?;
        let score = eval::score(&copy, me, stats);
        let seen = seen.borrow_mut().take();
        Some(Run { score, seen })
    }

    /// A number that is the same for positions that are the same as far as what to do goes.
    fn position(g: &Game, me: PlayerId) -> u64 {
        let mut h = DefaultHasher::new();
        let p = g.player(me);
        (g.turn, g.phase as u8, g.active.0, g.stack.len(), g.battlefield.len(), g.combat.is_some()).hash(&mut h);
        (p.hand.len(), p.graveyard.len(), p.exile.len(), p.pool.len(), p.lands_played).hash(&mut h);
        for q in g.alive() {
            g.player(q).life.hash(&mut h);
            g.player(q).hand.len().hash(&mut h);
        }
        for id in &g.battlefield {
            let c = g.card(*id);
            (id.0, c.tapped, c.controller.0, c.now.power, c.now.toughness, c.attached_to.map(|a| a.0)).hash(&mut h);
        }
        h.finish()
    }

    /// Whether an action costs nothing, so that it is only worth it for what it changes.
    fn is_free(g: &Game, c: &Choice) -> bool {
        match c {
            Choice::Activate(id, i) => {
                let a = &g.card(*id).rules.activated[*i];
                a.cost.mana.mana_value() == 0 && a.cost.parts.is_empty() && a.cost.x.is_none()
            }
            Choice::Special(..) => false,
            _ => false,
        }
    }

    /// What equal actions are called: the same card from the same place, so that only one of them is looked at.
    fn kind(g: &Game, c: &Choice) -> Option<(u8, String, usize, bool, i32, i32)> {
        let named = |id: &CardId| g.card(*id);
        Some(match c {
            Choice::PlayLand(id) => (0, named(id).whole.name.clone(), 0, false, 0, 0),
            Choice::PlayLandAs(id, w) => (1, format!("{}{:?}", named(id).whole.name, w.face), 0, false, 0, 0),
            Choice::Cast(id) => (2, named(id).whole.name.clone(), 0, false, 0, 0),
            Choice::CastAs(id, w) => {
                (3, format!("{}{:?}", named(id).whole.name, w.face), w.alt.map_or(0, |a| a + 1), false, 0, 0)
            }
            Choice::Activate(id, i) => {
                let card = named(id);
                (4, card.whole.name.clone(), *i, card.tapped, card.now.power, card.now.toughness)
            }
            Choice::Special(id, s) => (5, format!("{}{s:?}", named(id).whole.name), 0, false, 0, 0),
            _ => return None,
        })
    }

    /// How early to look at an action when there is no time for all: lands, then the dearest spells.
    fn order(g: &Game, c: &Choice) -> (u8, i64) {
        let value = |id: &CardId| g.card(*id).rules.mana_cost.as_ref().map_or(0, |m| i64::from(m.mana_value()));
        match c {
            Choice::PlayLand(_) | Choice::PlayLandAs(..) => (0, 0),
            Choice::Cast(id) | Choice::CastAs(id, _) => (1, -value(id)),
            Choice::Activate(..) => (2, 0),
            _ => (3, 0),
        }
    }

    fn priority(&mut self, g: &Game, d: &Decision) -> usize {
        let started = Instant::now();
        let me = d.player;
        if self.turn != g.turn {
            (self.turn, self.taken, self.actions, self.quiet) = (g.turn, Vec::new(), 0, None);
        }
        let pass = d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0);
        // what is on the stack from this player is left to resolve (Java: `SpellAbilityPicker`)
        if g.stack.last().is_some_and(|s| s.ctx.you == me) {
            return pass;
        }
        let mut seen_kinds = HashSet::new();
        let mut candidates: Vec<&Choice> =
            d.choices.iter().filter(|c| Self::kind(g, c).is_some_and(|k| seen_kinds.insert(k))).collect();
        if candidates.is_empty() || self.actions >= MOST_ACTIONS {
            return pass;
        }
        self.pin = None;
        let here = Self::position(g, me);
        self.metrics.borrow_mut().decisions += 1;
        if self.quiet == Some(here) {
            return pass;
        }
        candidates.sort_by_key(|c| Self::order(g, c));

        let seed = self.rng.below(1 << 30) as i64;
        let stats = DeckStats::of(g, me);
        let mut sims = 1;
        let Some(base) = self.run(g, me, seed, &stats, None, &Pick::Usual) else { return pass };
        let mut report = Report { pass: base.score, tried: Vec::new() };
        // the best so far: its score, where it is in `d.choices`, and what its first choice was found best with
        let mut best: Option<(i64, usize, Option<Pin>)> = None;
        for c in candidates {
            if sims >= self.budget.sims || started.elapsed() > self.budget.time {
                break;
            }
            let index = d.choices.iter().position(|o| o == c).unwrap_or(pass);
            sims += 1;
            let Some(run) = self.run(g, me, seed, &stats, Some(c), &Pick::Usual) else { continue };
            let pin_of = |s: &Seen, answer: &[usize]| Pin {
                question: s.question.clone(),
                choices: s.choices.clone(),
                answer: answer.to_vec(),
            };
            let mut tries = vec![(run.score, run.seen.as_ref().map(|s| pin_of(s, &s.taken)))];
            // a few ways to answer the first choice are each tried, many are left to the usual answer
            if let Some(seen) = &run.seen
                && seen.choices.len() <= MOST_TARGETS
            {
                let mut others: Vec<Vec<usize>> = (0..seen.choices.len()).map(|k| vec![k]).collect();
                if seen.min == 0 {
                    others.push(Vec::new());
                }
                others.retain(|a| *a != seen.taken);
                for other in others {
                    if sims >= self.budget.sims || started.elapsed() > self.budget.time {
                        break;
                    }
                    sims += 1;
                    if let Some(r) = self.run(g, me, seed, &stats, Some(c), &Pick::These(other.clone())) {
                        tries.push((r.score, Some(pin_of(seen, &other))));
                    }
                }
            }
            for (score, pin) in tries {
                if self.keep_report {
                    let shown = pin.as_ref().and_then(|p| p.answer.first().map(|i| p.choices[*i].clone()));
                    report.tried.push((c.clone(), score, shown));
                }
                // what is free has to make a difference, and not the same one again
                let after =
                    self.taken.iter().find(|(id, i, _)| matches!(c, Choice::Activate(a, n) if a == id && n == i));
                let needs = base.score + MARGIN;
                let needs = match after {
                    Some((_, _, last)) if Self::is_free(g, c) => needs.max(last + MARGIN),
                    _ => needs,
                };
                if score >= needs && best.as_ref().is_none_or(|(b, ..)| score > *b) {
                    best = Some((score, index, pin));
                }
            }
        }
        let took = started.elapsed();
        {
            let mut m = self.metrics.borrow_mut();
            m.searched += 1;
            m.sims += sims as u64;
            m.total += took;
            m.longest = m.longest.max(took);
            if best.is_some() { m.acted += 1 } else { m.passed += 1 }
        }
        if self.keep_report {
            self.report = Some(report);
        }
        let Some((score, index, pin)) = best else {
            self.quiet = Some(here);
            return pass;
        };
        self.actions += 1;
        if let Choice::Activate(id, n) = d.choices[index]
            && Self::is_free(g, &d.choices[index])
        {
            self.taken.retain(|(a, i, _)| (*a, *i) != (id, n));
            self.taken.push((id, n, score));
        }
        self.pin = pin;
        index
    }
}

impl Agent for Ai {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        // the answer that the action was found best with, if this is the same question again
        if let Some(pin) = &self.pin
            && d.question == pin.question
            && d.choices == pin.choices
            && d.allows(&pin.answer)
        {
            return self.pin.take().map(|p| p.answer).unwrap_or_default();
        }
        match &d.question {
            Question::Priority => vec![self.priority(g, d)],
            Question::Attack => {
                let attacks = attack::declare(g, d, &self.rng);
                (self.assault, self.aggression) = (attacks.assault, attacks.aggression);
                attacks.picks
            }
            // only worth it when the attack wins, or nothing needs the creature afterwards
            Question::Exert => vec![usize::from(!self.assault)],
            Question::Block(id) => {
                if self.blocks.key != block::key(g, d.player) || !self.blocks.map.contains_key(id) {
                    self.blocks = block::plan(g, d.player);
                }
                block::answer(g, d, *id, &self.blocks)
            }
            Question::CombatDamage(from, to) => match block::damage(g, d, *from, *to) {
                Some(answer) => answer,
                None => self.simple.decide(g, d),
            },
            _ => match answer::choose(g, d, &mut self.memory) {
                Some(answer) => answer,
                None => self.simple.decide(g, d),
            },
        }
    }

    fn settled(&mut self, _: &Game, d: &Decision, _: &[usize]) {
        self.memory.settled(d.player, &d.question);
    }
}

/// How many cards of each kind this player has on the battlefield; for the tests.
pub fn lands(g: &Game, p: PlayerId) -> usize {
    g.battlefield.iter().filter(|id| g.card(**id).controller == p && g.card(**id).rules.is(CoreType::Land)).count()
}

/// Where a card is, for the tests.
pub fn zone(g: &Game, id: CardId) -> Zone {
    g.card(id).zone
}
