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
pub mod choose;
pub mod decisions;
pub mod eval;
pub mod fight;
pub mod group;
pub mod hidden;
pub mod life;
pub mod number;
pub mod plan;
pub mod planes;
pub mod playout;
pub mod prof;
pub mod vote;

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rf_cards::CoreType;
use rf_engine::agents::Simple;
use rf_engine::decide::{Agent, Choice, Decision, Question, Wanted};
use rf_engine::rng::JavaRandom;
use rf_engine::rules::{Phase, Zone};
use rf_engine::state::{Asking, CardId, Game, Midway, PlayerId};

use crate::eval::{DeckStats, Eval};
use crate::plan::{Plan, Planner};

/// What equal actions are called, see [`Ai::kind`].
pub type Kind = (u8, String, usize, bool, i32, i32);

/// How much better than passing an action has to make the position (in the points of [`eval::score`], where a card
/// in hand is worth 5 and a point of life 2). See [`Eval::margin`].
pub const MARGIN: i64 = 2;

/// Resolutions allowed while looking at the result of one action.
const RESOLUTIONS: usize = 40;
/// How many more resolutions a turn may have in a copy that is played on. No real turn comes near it: it is for loops,
/// which would take a second each before the engine ends them.
const IMAGINED_TURN: u32 = 200;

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
    /// The time that planning a turn may take, in the background; no new way to begin the turn is tried after that.
    pub plan_time: Duration,
    /// How many other first actions than the usual one are tried when planning a turn.
    pub plan_options: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self { sims: 40, time: Duration::from_millis(300), plan_time: Duration::from_millis(2500), plan_options: 4 }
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
    /// Decisions on its own turn with something to do, and how long they took, waiting for a plan left out.
    pub own: u64,
    pub own_total: Duration,
    pub own_longest: Duration,
    /// Of those, the ones that took the next step of a plan without looking at copies, and the ones that looked
    /// only at the new actions next to it.
    pub planned: u64,
    pub weighed: u64,
    /// Turns that began with a plan that fitted, and turns that began without one.
    pub plan_used: u64,
    pub plan_missed: u64,
    /// Time that was spent waiting for a plan (only if asked to), not counted in the above.
    pub waited: Duration,
    /// What the background thread did (written when the player is dropped).
    pub plan: plan::PlanStats,
    /// Decisions that were played out, the play-outs, and the time of those decisions.
    pub played_out: u64,
    pub playouts: u64,
    pub playout_total: Duration,
    /// Of those decisions, the ones where another option than the one-ply choice won.
    pub playout_changed: u64,
    /// Attacks and blocks that were chosen by play-outs, the time of those decisions (the longest of them), and the
    /// ones where another plan than the usual one won.
    pub combat: u64,
    pub combat_total: Duration,
    pub combat_longest: Duration,
    pub combat_changed: u64,
    /// For each plan that was played out: how often it was among the options, and how often it won.
    pub combat_plans: std::collections::BTreeMap<&'static str, (u64, u64)>,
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
            None if d.question == Question::Choose(Wanted::Vote) => {
                vote::vote(g, d, &JavaRandom::new(i64::from(g.turn)))
            }
            None if d.question == Question::Choose(Wanted::Number) => {
                number::name(g, d, &JavaRandom::new(i64::from(g.turn)))
            }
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
    /// An opponent is dead in the copy.
    kills: bool,
    seen: Option<Seen>,
}

/// The answer to the first choice of an action that was found best, if the same question is asked again.
#[derive(Clone, Debug)]
pub struct Pin {
    pub(crate) question: Question,
    pub(crate) choices: Vec<Choice>,
    pub(crate) answer: Vec<usize>,
}

/// The plan that the player is following this turn.
struct Following {
    plan: Plan,
    cursor: usize,
    turn: i32,
}

/// What a plan says about a decision.
enum Consult {
    /// Not planned: decide as usual.
    Normal,
    /// Do this, as planned.
    Take(usize, Option<Pin>),
    /// Nothing to do yet or any more.
    Pass,
    /// Look only at these (the plan's next step, if it is among them, and what is new).
    Only(Vec<usize>, Option<usize>),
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
    /// Whether its decisions go to the log of [`decisions`]: not those of an imagined game, see `plan::rollout`.
    logged: bool,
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
    /// Plans its next turn in the background (the default).
    pub planning: bool,
    /// Waits for a plan that is being made when its turn begins, which does not count as the time of a decision: only
    /// to find out what planning is worth when the others play as fast as a program, not as a person.
    pub wait_for_plan: bool,
    planner: Option<Planner>,
    following: Option<Following>,
    /// What the planner was last asked for: the stamp of the table and the turn.
    watched: Option<(u64, i32)>,
    asked: Instant,
    /// The turn that has no plan, so that it is not looked for again.
    declined: i32,
    /// Time spent waiting in the decision that is being made.
    waiting: Duration,
    /// Plays options out to the end of a few turns, see [`playout`]. On by default (3 turns, 300 ms a decision).
    pub playouts: playout::Config,
    /// How a position is valued, for the one-ply look and for where play-outs stop.
    pub eval: Eval,
    /// What the last search of play-outs found, if asked to keep it (for the tests).
    pub found: Option<playout::Found>,
    /// For the decision log: what a game is called.
    game: i64,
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
            logged: true,
            pin: None,
            memory: answer::Memory::default(),
            blocks: block::Blocks::default(),
            assault: false,
            aggression: 0,
            planning: false,
            wait_for_plan: false,
            planner: None,
            following: None,
            watched: None,
            asked: Instant::now(),
            declined: -1,
            waiting: Duration::ZERO,
            playouts: playout::Config::default(),
            eval: Eval::default(),
            found: None,
            game: seed,
        }
    }

    /// Values positions with `eval`, play-outs included.
    pub fn valuing(mut self, eval: Eval) -> Self {
        self.eval = eval;
        self.playouts.eval = eval;
        self
    }

    /// Writes down what decisions cost in `metrics`, which the caller keeps.
    pub fn measured(mut self, metrics: Rc<RefCell<Metrics>>) -> Self {
        self.metrics = metrics;
        self
    }

    /// Without planning ahead: decides only when asked, as before stage 4.
    pub fn unplanned(mut self) -> Self {
        self.planning = false;
        self
    }

    /// Without play-outs: decides by looking at the table as it is, as before they came in.
    pub fn without_playouts(mut self) -> Self {
        self.playouts.on = false;
        self
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics.borrow().clone()
    }

    /// The copy to play ahead in: nothing in it that `me` could not know, and chance of its own.
    pub(crate) fn copy(g: &Game, me: PlayerId, seed: i64) -> Game {
        let _t = prof::span("copy (clone+hide)");
        let mut copy = g.clone();
        copy.log = None;
        copy.guarded = true;
        copy.longest_turn = copy.resolved + IMAGINED_TURN;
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
        if let Some(choice) = choice {
            let _t = prof::span("try_action");
            if !copy.try_action(&mut io, me, choice).ok()? {
                return None;
            }
        }
        {
            let _t = prof::span("resolve_stack");
            copy.resolve_stack(&mut io, RESOLUTIONS).ok()?;
        }
        let _t = prof::span("eval::score");
        let score = self.eval.score(&copy, me, stats);
        let seen = seen.borrow_mut().take();
        let kills = copy.winner == Some(Some(me))
            || (!copy.player(me).lost
                && copy.player_ids().any(|p| p != me && (copy.player(p).lost || copy.player(p).life <= 0)));
        Some(Run { score, kills, seen })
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
    pub(crate) fn kind(g: &Game, c: &Choice) -> Option<Kind> {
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
    pub(crate) fn order(g: &Game, c: &Choice) -> (u8, i64) {
        // the planner asks about a turn that was played on a copy: the card can be a token that only exists there
        let value = |id: &CardId| {
            let card = g.cards.get(id.0 as usize);
            card.and_then(|c| c.rules.mana_cost.as_ref()).map_or(0, |m| i64::from(m.mana_value()))
        };
        match c {
            Choice::PlayLand(_) | Choice::PlayLandAs(..) => (0, 0),
            Choice::Cast(id) | Choice::CastAs(id, _) => (1, -value(id)),
            Choice::Activate(..) => (2, 0),
            _ => (3, 0),
        }
    }

    /// The land to play, if one may be played now: the one that makes the position best, played whether or not that is
    /// better than passing.
    fn land_to_play(&mut self, g: &Game, d: &Decision, candidates: &[&Choice]) -> Option<usize> {
        let lands: Vec<&Choice> =
            candidates.iter().copied().filter(|c| matches!(c, Choice::PlayLand(_) | Choice::PlayLandAs(..))).collect();
        let me = d.player;
        let mut best: Option<(i64, usize, Option<Pin>)> = None;
        if lands.len() == 1 {
            best = Some((0, d.choices.iter().position(|o| o == lands[0])?, None));
        } else if !lands.is_empty() {
            let seed = self.rng.below(1 << 30) as i64;
            let stats = DeckStats::of(g, me);
            for c in lands {
                let Some(index) = d.choices.iter().position(|o| o == c) else { continue };
                let Some(run) = self.run(g, me, seed, &stats, Some(c), &Pick::Usual) else { continue };
                let pin = run.seen.as_ref().map(|s| Pin {
                    question: s.question.clone(),
                    choices: s.choices.clone(),
                    answer: s.taken.clone(),
                });
                if best.as_ref().is_none_or(|(b, ..)| run.score > *b) {
                    best = Some((run.score, index, pin));
                }
            }
        }
        let (_, index, pin) = best?;
        self.actions += 1;
        self.pin = pin;
        self.metrics.borrow_mut().decisions += 1;
        Some(index)
    }

    /// What to do with priority. The planar die is only rolled when there is nothing else to do. Java:
    /// `AiController.chooseSpellAbilityToPlay`.
    fn priority(&mut self, g: &Game, d: &Decision) -> usize {
        let index = self.priority_usual(g, d);
        let rolls = d.choices.iter().position(|c| matches!(c, Choice::Activate(id, i) if g.rolls_planar_die(*id, *i)));
        match rolls {
            Some(roll)
                if d.choices[index] == Choice::Pass && g.stack.is_empty() && planes::wants_to_roll(g, d.player) =>
            {
                roll
            }
            _ => index,
        }
    }

    fn priority_usual(&mut self, g: &Game, d: &Decision) -> usize {
        let _t = prof::span("priority (all)");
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
        let die = |c: &Choice| matches!(c, Choice::Activate(id, i) if g.rolls_planar_die(*id, *i));
        let mut candidates: Vec<&Choice> =
            d.choices.iter().filter(|c| !die(c) && Self::kind(g, c).is_some_and(|k| seen_kinds.insert(k))).collect();
        // every way of acting, before a plan narrows them down: a land is played from these
        let all = candidates.clone();
        if candidates.is_empty() || self.actions >= MOST_ACTIONS {
            return pass;
        }
        self.pin = None;
        let here = Self::position(g, me);
        self.metrics.borrow_mut().decisions += 1;
        // what the plan for this turn says, if there is one
        let mut step: Option<usize> = None;
        let mut only = false;
        if self.planning && g.active == me && g.stack.is_empty() {
            match self.consult(g, d, &candidates) {
                Consult::Normal => {}
                Consult::Pass => return self.land_to_play(g, d, &all).unwrap_or(pass),
                Consult::Take(index, pin) => {
                    self.actions += 1;
                    self.pin = pin;
                    self.metrics.borrow_mut().planned += 1;
                    return index;
                }
                Consult::Only(these, next) => {
                    candidates = these.iter().map(|i| &d.choices[*i]).collect();
                    (step, only) = (next, true);
                    self.metrics.borrow_mut().weighed += 1;
                }
            }
        }
        // a land is always played when one may be: the measure only says which one (the user's rule, whatever the
        // measure thinks a land is worth)
        if let Some(index) = self.land_to_play(g, d, &all) {
            if step == Some(index)
                && let Some(f) = self.following.as_mut()
            {
                f.cursor += 1;
            }
            return index;
        }
        if self.quiet == Some(here) {
            return pass;
        }
        candidates.sort_by_key(|c| Self::order(g, c));

        let seed = self.rng.below(1 << 30) as i64;
        let stats = {
            let _t = prof::span("DeckStats::of");
            DeckStats::of(g, me)
        };
        let mut sims = 1;
        let Some(base) = self.run(g, me, seed, &stats, None, &Pick::Usual) else { return pass };
        let mut report = Report { pass: base.score, tried: Vec::new() };
        let logging = self.logged && decisions::on();
        // for the log: what each way of acting was worth, and whether it kills an opponent
        let mut shown: Vec<(usize, i64, bool, Option<Choice>)> = Vec::new();
        // the best so far: its score, where it is in `d.choices`, and what its first choice was found best with
        let mut best: Option<(i64, usize, Option<Pin>)> = None;
        // every way of acting that was found clearly better than passing, for the play-outs
        let mut eligible: Vec<(i64, usize, Option<Pin>)> = Vec::new();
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
            let mut tries = vec![(run.score, run.seen.as_ref().map(|s| pin_of(s, &s.taken)), run.kills)];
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
                        tries.push((r.score, Some(pin_of(seen, &other)), r.kills));
                    }
                }
            }
            for (score, pin, kills) in tries {
                if logging {
                    shown.push((
                        index,
                        score,
                        kills,
                        pin.as_ref().and_then(|p| p.answer.first().map(|i| p.choices[*i].clone())),
                    ));
                }
                if self.keep_report {
                    let shown = pin.as_ref().and_then(|p| p.answer.first().map(|i| p.choices[*i].clone()));
                    report.tried.push((c.clone(), score, shown));
                }
                // what is free has to make a difference, and not the same one again
                let after =
                    self.taken.iter().find(|(id, i, _)| matches!(c, Choice::Activate(a, n) if a == id && n == i));
                let needs = base.score + self.eval.margin();
                let needs = match after {
                    Some((_, _, last)) if Self::is_free(g, c) => needs.max(last + self.eval.margin()),
                    _ => needs,
                };
                if score >= needs {
                    if self.playouts.on {
                        eligible.push((score, index, pin.clone()));
                    }
                    if best.as_ref().is_none_or(|(b, ..)| score > *b) {
                        best = Some((score, index, pin));
                    }
                }
            }
        }
        if self.playouts.on && !eligible.is_empty() {
            let seed = self.rng.below(1 << 30) as i64;
            let chosen = self.play_out(g, me, &stats, &d.choices, &eligible, pass, seed);
            if let Some(chosen) = chosen {
                let was = best.as_ref().map(|(_, i, _)| *i);
                best = chosen.map(|k| {
                    let (score, index, pin) = eligible[k].clone();
                    (score, index, pin)
                });
                if best.as_ref().map(|(_, i, _)| *i) != was {
                    self.metrics.borrow_mut().playout_changed += 1;
                }
            }
        }
        if only {
            // what was weighed is not new any more
            let seen: Vec<Kind> = d.choices.iter().filter_map(|c| Self::kind(g, c)).collect();
            if let Some(f) = self.following.as_mut() {
                f.plan.known.extend(seen);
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
        if logging {
            self.log_priority(g, d, &base, &shown, best.as_ref().map(|(_, i, _)| *i));
        }
        let Some((score, index, pin)) = best else {
            self.quiet = Some(here);
            return pass;
        };
        self.actions += 1;
        if step == Some(index)
            && let Some(f) = self.following.as_mut()
        {
            f.cursor += 1;
        }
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

impl Ai {
    /// What a choice is, in a few words.
    fn name(g: &Game, c: &Choice) -> String {
        // an option's target can be a token that only exists in the copy of the game where the option was tried
        let n =
            |id: &CardId| g.cards.get(id.0 as usize).map_or_else(|| "a new token".to_owned(), |c| c.whole.name.clone());
        match c {
            Choice::Pass => "pass".to_owned(),
            Choice::PlayLand(id) | Choice::PlayLandAs(id, _) => format!("play land {}", n(id)),
            Choice::Cast(id) | Choice::CastAs(id, _) => format!("cast {}", n(id)),
            Choice::Activate(id, i) => format!("activate {} #{i}", n(id)),
            Choice::Card(id) => n(id),
            other => format!("{other:?}"),
        }
    }

    /// Whether this player holds an instant, or a card with flash, that the mana at hand pays for.
    fn holds_instant(g: &Game, me: PlayerId) -> bool {
        let mana = g.player(me).pool.len() as i64
            + g.battlefield
                .iter()
                .filter(|id| g.card(**id).controller == me && !g.card(**id).tapped)
                .map(|id| eval::mana_made(&g.card(*id).rules).0.max(0))
                .sum::<i64>();
        g.player(me).hand.iter().any(|id| {
            let w = &g.card(*id).whole;
            let mv = w.mana_cost.as_ref().map_or(0, |m| i64::from(m.mana_value()));
            (w.is(CoreType::Instant) || w.kws.has(rf_engine::rules::Kw::Flash)) && mv <= mana
        })
    }

    /// Writes the decision about priority to the log, with what was tried and the flags that it trips.
    fn log_priority(
        &self,
        g: &Game,
        d: &Decision,
        base: &Run,
        shown: &[(usize, i64, bool, Option<Choice>)],
        chosen: Option<usize>,
    ) {
        let Some((n, sampled)) = decisions::look() else { return };
        let me = d.player;
        let unit = if matches!(self.eval, Eval::Life(_)) { 100.0 } else { 1.0 };
        let mut body = String::from(
            "options (one-ply gain over passing, play-out chance to win):
",
        );
        let found = self.found.as_ref();
        let chance = |k: usize| -> String {
            match found.and_then(|f| f.values.get(k)) {
                Some((v, runs)) if runs > &0 => format!(", play-out {v:.2} (x{runs})"),
                _ => String::new(),
            }
        };
        let pass = d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0);
        let _ = std::fmt::Write::write_fmt(
            &mut body,
            format_args!("  {}pass{}\n", if chosen.is_none() { "* " } else { "  " }, chance(0)),
        );
        for (index, score, kills, aim) in shown {
            let target = aim.as_ref().map(|a| format!(" -> {}", Self::name(g, a))).unwrap_or_default();
            let _ = std::fmt::Write::write_fmt(
                &mut body,
                format_args!(
                    "  {}{}{target}: {:+.2}{}{}\n",
                    if chosen == Some(*index) { "* " } else { "  " },
                    Self::name(g, &d.choices[*index]),
                    (*score - base.score) as f64 / unit,
                    if *kills { ", kills an opponent" } else { "" },
                    String::new(),
                ),
            );
        }
        let _ = pass;
        let mut flags: Vec<&str> = Vec::new();
        let main = matches!(g.phase, Phase::Main1 | Phase::Main2);
        if chosen.is_none()
            && g.active == me
            && main
            && g.stack.is_empty()
            && d.choices.iter().any(|c| {
                matches!(c, Choice::Cast(id) | Choice::CastAs(id, _)
                    if !g.card(*id).whole.is(CoreType::Instant) && !g.card(*id).whole.kws.has(rf_engine::rules::Kw::Flash))
            })
            && !Self::holds_instant(g, me)
        {
            flags.push(decisions::PASSED);
        }
        let chosen_kills = chosen.is_some_and(|i| shown.iter().any(|(j, _, k, _)| *j == i && *k));
        if !chosen_kills && shown.iter().any(|(_, _, k, _)| *k) {
            flags.push(decisions::MISSED_LETHAL);
        }
        let _ = body.is_empty();
        decisions::write("priority", self.game, g, me, n, sampled, &flags, &body);
    }

    /// Writes an attack to the log; flags the attackers that walk into a blocker that kills them and survives.
    fn log_attack(&self, g: &Game, d: &Decision, picks: &[usize], assault: bool, aggression: u8) {
        let Some((n, sampled)) = decisions::look() else { return };
        if picks.is_empty() && !sampled {
            return;
        }
        let me = d.player;
        let mut body = String::from("attackers:\n");
        let mut bad = 0;
        for i in picks {
            let Choice::Attack(id, target) = &d.choices[*i] else { continue };
            let a = g.card(*id);
            let foe = match target {
                rf_engine::state::Target::Player(p) => Some(*p),
                _ => None,
            };
            let kw = |k: rf_engine::rules::Kw| a.now.kws.has(k);
            let safe = kw(rf_engine::rules::Kw::FirstStrike)
                || kw(rf_engine::rules::Kw::Deathtouch)
                || kw(rf_engine::rules::Kw::Indestructible)
                || kw(rf_engine::rules::Kw::Menace)
                || kw(rf_engine::rules::Kw::Unblockable);
            let flier = kw(rf_engine::rules::Kw::Flying);
            let trap = !assault
                && !safe
                && g.battlefield.iter().any(|b| {
                    let c = g.card(*b);
                    c.rules.is(CoreType::Creature)
                        && Some(c.controller) == foe.or(Some(c.controller)).filter(|f| *f != me)
                        && !c.tapped
                        && !c.now.kws.has(rf_engine::rules::Kw::CantBlock)
                        && (!flier
                            || c.now.kws.has(rf_engine::rules::Kw::Flying)
                            || c.now.kws.has(rf_engine::rules::Kw::Reach))
                        && decisions::kills(g, *b, *id)
                        && !decisions::kills(g, *id, *b)
                });
            bad += usize::from(trap);
            let _ = std::fmt::Write::write_fmt(
                &mut body,
                format_args!(
                    "  {} {}/{}{}\n",
                    a.whole.name,
                    a.now.power,
                    a.now.toughness,
                    if trap { "  <- meets a blocker that kills it" } else { "" }
                ),
            );
        }
        let _ =
            std::fmt::Write::write_fmt(&mut body, format_args!("all out: {}, aggression {}\n", assault, aggression));
        let flags: Vec<&str> = if bad > 0 { vec![decisions::BAD_ATTACK] } else { Vec::new() };
        decisions::write("attack", self.game, g, me, n, sampled, &flags, &body);
    }

    /// Writes a block to the log; flags a chump block at high life.
    fn log_block(&self, g: &Game, d: &Decision, blocker: CardId, picks: &[usize]) {
        if picks.is_empty() && !decisions::on() {
            return;
        }
        let Some((n, sampled)) = decisions::look() else { return };
        if picks.is_empty() && !sampled {
            return;
        }
        let me = d.player;
        let b = g.card(blocker);
        let mut body = String::new();
        let mut chump = false;
        for i in picks {
            let Choice::Card(att) = &d.choices[*i] else { continue };
            let a = g.card(*att);
            let dies = decisions::kills(g, *att, blocker);
            let kills = decisions::kills(g, blocker, *att);
            chump |= dies && !kills && g.player(me).life > decisions::HIGH_LIFE;
            let _ = std::fmt::Write::write_fmt(
                &mut body,
                format_args!(
                    "{} {}/{} blocks {} {}/{}{}\n",
                    b.whole.name,
                    b.now.power,
                    b.now.toughness,
                    a.whole.name,
                    a.now.power,
                    a.now.toughness,
                    if dies && !kills { " (dies, does not kill it)" } else { "" }
                ),
            );
        }
        if picks.is_empty() {
            body = format!("{} {}/{} does not block\n", b.whole.name, b.now.power, b.now.toughness);
        }
        let flags: Vec<&str> = if chump { vec![decisions::CHUMP] } else { Vec::new() };
        decisions::write("block", self.game, g, me, n, sampled, &flags, &body);
    }

    /// Plays out whole plans for the attack, and says which wins; `usual` is what the heuristics picked, which stands
    /// unless another plan is better by [`playout::Config::combat_edge`]. Nothing is searched if the attack wins this
    /// turn anyway, if there is only one plan, or if this is not the first time that the question is asked.
    fn choose_attack(&mut self, g: &Game, d: &Decision, usual: Vec<usize>, assault: bool) -> Vec<usize> {
        let cfg = self.playouts;
        if !cfg.on || !cfg.combat || assault || !matches!(g.asking, Some(Asking::Attack)) || d.player != g.active {
            return usual;
        }
        let started = Instant::now();
        let plans = choose::attack_plans(g, d, &usual, cfg.combat_options);
        if plans.len() < 2 {
            return usual;
        }
        let opts: Vec<playout::Opt> = plans
            .iter()
            .map(|(_, picks)| playout::Opt {
                choice: None,
                pin: None,
                order: Vec::new(),
                midway: Some(Midway::Attack(picks.iter().filter_map(|i| d.choices.get(*i).cloned()).collect())),
            })
            .collect();
        let won = self.search_plans(g, d.player, &opts, started, plans.iter().map(|(n, _)| *n));
        match won {
            Some(i) => plans[i].1.clone(),
            None => usual,
        }
    }

    /// Replaces the blocks that were planned by the plan that wins the play-outs, under the same rules.
    fn choose_blocks(&mut self, g: &Game, me: PlayerId) {
        let started = Instant::now();
        let plans = choose::block_plans(g, me, &self.blocks, self.playouts.combat_options);
        if plans.len() < 2 {
            return;
        }
        let opts: Vec<playout::Opt> = plans
            .iter()
            .map(|(_, plan)| {
                let mut blocks: Vec<(CardId, Vec<CardId>)> =
                    plan.map.iter().filter(|(_, a)| !a.is_empty()).map(|(b, a)| (*b, a.clone())).collect();
                blocks.sort();
                playout::Opt { choice: None, pin: None, order: Vec::new(), midway: Some(Midway::Blocks(blocks)) }
            })
            .collect();
        if let Some(i) = self.search_plans(g, me, &opts, started, plans.iter().map(|(n, _)| *n)) {
            self.blocks = plans[i].1.clone();
        }
    }

    /// Plays the plans out (the first one is the usual) and says which one wins, if the search got far enough.
    fn search_plans(
        &mut self,
        g: &Game,
        me: PlayerId,
        opts: &[playout::Opt],
        started: Instant,
        names: impl Iterator<Item = &'static str>,
    ) -> Option<usize> {
        let seed = self.rng.below(1 << 30) as i64;
        let stats = DeckStats::of(g, me);
        let cfg = playout::Config { cap: self.playouts.cap.max(opts.len() * 4), ..self.playouts };
        let found = {
            let _t = prof::span("playouts (combat)");
            playout::search_with(g, me, &stats, opts, &cfg, seed, playout::Stand::Default, cfg.combat_edge)
        };
        let best = found.best;
        let mut m = self.metrics.borrow_mut();
        m.combat += 1;
        m.playouts += found.values.iter().map(|(_, n)| *n as u64).sum::<u64>();
        let took = started.elapsed();
        m.combat_total += took;
        m.combat_longest = m.combat_longest.max(took);
        for (i, name) in names.enumerate() {
            let e = m.combat_plans.entry(name).or_default();
            e.0 += 1;
            e.1 += u64::from(best == Some(i));
        }
        m.combat_changed += u64::from(best.is_some_and(|i| i != 0));
        drop(m);
        if self.keep_report {
            self.found = Some(found);
        }
        best
    }

    /// Plays out passing and the best of the actions that were found better than that. `Some(None)`: pass is best;
    /// `Some(Some(k))`: `eligible[k]`; `None`: nothing was found, so the one-ply choice stands.
    #[allow(clippy::too_many_arguments)]
    fn play_out(
        &mut self,
        g: &Game,
        me: PlayerId,
        stats: &DeckStats,
        choices: &[Choice],
        eligible: &[(i64, usize, Option<Pin>)],
        pass: usize,
        seed: i64,
    ) -> Option<Option<usize>> {
        let started = Instant::now();
        // one way for each action, the best one, and the best few of them
        let mut ways: Vec<usize> = Vec::new();
        let mut order: Vec<usize> = (0..eligible.len()).collect();
        order.sort_by_key(|k| std::cmp::Reverse(eligible[*k].0));
        for k in order {
            if ways.len() + 1 >= self.playouts.options {
                break;
            }
            if !ways.iter().any(|w| eligible[*w].1 == eligible[k].1) {
                ways.push(k);
            }
        }
        let mut opts = vec![playout::Opt { choice: None, pin: None, order: Vec::new(), midway: None }];
        opts.extend(ways.iter().map(|k| playout::Opt {
            choice: Some(choices[eligible[*k].1].clone()),
            pin: eligible[*k].2.clone(),
            order: Vec::new(),
            midway: None,
        }));
        let _ = pass;
        let found = {
            let _t = prof::span("playouts");
            playout::search(g, me, stats, &opts, &self.playouts, seed, true)
        };
        let mut m = self.metrics.borrow_mut();
        m.played_out += 1;
        m.playouts += found.values.iter().map(|(_, n)| *n as u64).sum::<u64>();
        m.playout_total += started.elapsed();
        drop(m);
        let best = found.best;
        if self.keep_report {
            self.found = Some(found);
        }
        Some(best?.checked_sub(1).map(|i| ways[i]))
    }

    /// What it costs to plan, so far.
    pub fn planning_stats(&self) -> plan::PlanStats {
        self.planner.as_ref().map(Planner::stats).unwrap_or_default()
    }

    /// Looks at the table when its player has priority and asks for a new plan if it is not the one that the plan was
    /// made for. Only between its own end step and its next turn: during its turn it plays.
    fn watch(&mut self, g: &Game, me: PlayerId) {
        if g.turn == 0 || g.winner.is_some() || (g.active == me && g.phase < Phase::End) {
            return;
        }
        let turn = g.player(me).turns + 1;
        let stamp = plan::stamp(g, me);
        if self.watched == Some((stamp, turn)) {
            return;
        }
        let planner =
            self.planner.get_or_insert_with(|| Planner::start(self.budget.plan_time, self.budget.plan_options));
        if planner.matches(turn, stamp) {
            self.watched = Some((stamp, turn));
            return;
        }
        // not at every little change: a copy of the game costs
        if !self.wait_for_plan && planner.pending() && self.asked.elapsed() < Duration::from_millis(150) {
            return;
        }
        let old = planner.old(turn);
        planner.submit(g, me, stamp, turn, old, self.rng.below(1 << 30) as i64, self.eval);
        (self.watched, self.asked) = (Some((stamp, turn)), Instant::now());
    }

    /// Takes the plan for this turn if it fits the table, waiting for it if asked to.
    fn adopt(&mut self, g: &Game, me: PlayerId, turn: i32) -> bool {
        let Some(planner) = &self.planner else { return false };
        let stamp = plan::stamp(g, me);
        let began = Instant::now();
        loop {
            if let Some(plan) = planner.plan(turn, stamp) {
                planner.deciding(true);
                self.following = Some(Following { plan, cursor: 0, turn });
                return true;
            }
            if !(self.wait_for_plan && planner.pending() && began.elapsed() < Duration::from_secs(10)) {
                planner.deciding(true);
                return false;
            }
            // waiting for the plan is not deciding, or it would wait for itself
            planner.deciding(false);
            std::thread::sleep(Duration::from_micros(200));
            self.waiting = began.elapsed();
        }
    }

    /// What the plan for this turn says to do now, and what it leaves to be looked at.
    fn consult(&mut self, g: &Game, d: &Decision, candidates: &[&Choice]) -> Consult {
        let me = d.player;
        let turn = g.player(me).turns;
        if self.following.as_ref().is_none_or(|f| f.turn != turn) {
            self.following = None;
            // a plan is taken when the main phase begins, with what was drawn
            if g.phase != Phase::Main1 || self.declined == turn {
                return Consult::Normal;
            }
            if self.adopt(g, me, turn) {
                self.metrics.borrow_mut().plan_used += 1;
            } else {
                self.declined = turn;
                self.metrics.borrow_mut().plan_missed += 1;
                return Consult::Normal;
            }
        }
        let Some(f) = self.following.as_mut() else { return Consult::Normal };
        let step = f.plan.steps.get(f.cursor);
        let at =
            step.and_then(|s| (s.phase == g.phase).then(|| d.choices.iter().position(|c| *c == s.choice)).flatten());
        if let Some(s) = step
            && (g.phase > s.phase || (g.phase == s.phase && at.is_none()))
        {
            // it cannot be done any more, or not in time: the plan is no good, the player decides
            self.following = None;
            self.declined = turn;
            return Consult::Normal;
        }
        let new: Vec<usize> = candidates
            .iter()
            .filter(|c| Self::kind(g, c).is_some_and(|k| !f.plan.known.contains(&k)))
            .filter_map(|c| d.choices.iter().position(|o| o == *c))
            .collect();
        if new.is_empty() {
            return match at {
                Some(i) => {
                    let pin = f.plan.steps[f.cursor].pin.clone();
                    f.cursor += 1;
                    Consult::Take(i, pin)
                }
                None => Consult::Pass,
            };
        }
        let mut these: Vec<usize> = at.into_iter().collect();
        these.extend(new);
        Consult::Only(these, at)
    }
}

/// What the plans for attacks and blocks were worth over many games: for each plan, how often it was among the options
/// and how often it won (a player that is dropped adds its own). For the tools that judge the AI.
pub static COMBAT_PLANS: std::sync::Mutex<std::collections::BTreeMap<&'static str, (u64, u64)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

impl Drop for Ai {
    fn drop(&mut self) {
        if let Some(p) = &self.planner {
            self.metrics.borrow_mut().plan = p.stats();
        }
        let plans = std::mem::take(&mut self.metrics.borrow_mut().combat_plans);
        if !plans.is_empty() {
            let mut all = COMBAT_PLANS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for (name, (offered, won)) in plans {
                let e = all.entry(name).or_default();
                (e.0, e.1) = (e.0 + offered, e.1 + won);
            }
        }
    }
}

impl Agent for Ai {
    fn has_priority(&mut self, g: &Game, player: PlayerId, _: &[Choice]) -> bool {
        if self.planning {
            self.watch(g, player);
        }
        false
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        // planning waits while this goes on
        if let Some(p) = &self.planner {
            p.deciding(true);
        }
        let (started, before) = (Instant::now(), self.metrics.borrow().decisions);
        self.waiting = Duration::ZERO;
        let answer = self.answer(g, d);
        if let Some(p) = &self.planner {
            p.deciding(false);
        }
        let mut m = self.metrics.borrow_mut();
        if d.question == Question::Priority && g.active == d.player && m.decisions > before {
            let took = started.elapsed().saturating_sub(self.waiting);
            m.own += 1;
            m.own_total += took;
            m.own_longest = m.own_longest.max(took);
            m.waited += self.waiting;
        }
        answer
    }

    fn settled(&mut self, _: &Game, d: &Decision, _: &[usize]) {
        self.memory.settled(d.player, &d.question);
    }
}

impl Ai {
    fn answer(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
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
                let _t = prof::span("attack::declare");
                let attacks = attack::declare(g, d, &self.rng);
                (self.assault, self.aggression) = (attacks.assault, attacks.aggression);
                let picks = self.choose_attack(g, d, attacks.picks, attacks.assault);
                if self.logged && decisions::on() {
                    self.log_attack(g, d, &picks, attacks.assault, attacks.aggression);
                }
                picks
            }
            // only worth it when the attack wins, or nothing needs the creature afterwards
            Question::Exert => vec![usize::from(!self.assault)],
            Question::Block(id) => {
                // the first question of this player in this combat: the plan is chosen by play-outs, see `choose_blocks`
                let first = self.playouts.on
                    && self.playouts.combat
                    && matches!(&g.asking, Some(Asking::Blocks { player, asked: 0, .. }) if *player == d.player);
                if first || self.blocks.key != block::key(g, d.player) || !self.blocks.map.contains_key(id) {
                    let _t = prof::span("block::plan");
                    self.blocks = block::plan(g, d.player);
                    if first {
                        self.choose_blocks(g, d.player);
                    }
                }
                let _t = prof::span("block::answer");
                let picks = block::answer(g, d, *id, &self.blocks);
                if self.logged && decisions::on() {
                    self.log_block(g, d, *id, &picks);
                }
                picks
            }
            Question::CombatDamage(from, to) => match block::damage(g, d, *from, *to) {
                Some(answer) => answer,
                None => self.simple.decide(g, d),
            },
            Question::OrderTriggers if self.playouts.on => {
                let seed = self.rng.below(1 << 30) as i64;
                let started = Instant::now();
                let _t = prof::span("playouts (order)");
                let order = playout::order_triggers(g, d, &self.playouts, seed);
                if order.is_some() {
                    let mut m = self.metrics.borrow_mut();
                    m.played_out += 1;
                    m.playout_total += started.elapsed();
                }
                match order {
                    Some(order) if d.allows(&order) => order,
                    _ => (0..d.max.min(d.choices.len())).collect(),
                }
            }
            Question::Choose(Wanted::Vote) => vote::vote(g, d, &self.rng),
            Question::Choose(Wanted::Number) => number::name(g, d, &self.rng),
            _ => {
                let _t = prof::span("answer::choose (other)");
                match answer::choose(g, d, &mut self.memory) {
                    Some(answer) => answer,
                    None => self.simple.decide(g, d),
                }
            }
        }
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
