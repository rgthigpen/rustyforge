//! Play-outs: "the best play is the one most likely to win" (`docs/AI_BUGS.md`, "What 'best' means").
//!
//! At a decision that matters, each option is tried on many copies of the game. Every copy is made anew by
//! [`Ai::copy`], so what the player may not know (the other hands, the order of every library) is dealt out again
//! from what is left of the decklists, see [`hidden`](crate::hidden); and then the game is played forward by a fast
//! player for every seat ([`Fast`]: the heuristics of the AI without any search of its own, so there is no nested
//! search) for a few turns or to the end. The option that wins the most copies is the best one.
//! Java: `FlatMonteCarloPicker`.
//!
//! - **Options** ([`Ai::priority`](crate::Ai)): passing, and the actions that the one-ply look found clearly better
//!   than passing, at most [`Config::options`]. If none was, nothing is searched and the AI passes as before. For
//!   [`Question::OrderTriggers`]: the orders (up to three triggers).
//! - **Value** ([`estimate`]): a win is 1, a loss 0 (in a game of several players: 1 if this player wins), a draw
//!   1/2; where the horizon stops the game, a stand-in from [`eval::score`]. It is one function, to be fitted.
//! - **Allocation**: equal shares, or UCB1 ([`Alloc`]). The k-th play-out of every option uses the same deal of the
//!   hidden cards and the same dice (common random numbers), so options are compared on the same futures.
//! - **Cost**: [`Config::budget`] of time per decision (zero: no limit) and [`Config::cap`] play-outs; the result
//!   depends on time only if a budget is set.
//! - **No peeking**: a play-out starts from a copy that holds nothing the player may not know. The other seats
//!   decide with [`Fast`], which reads only their own hand and the others' hand sizes.

use std::time::{Duration, Instant};

use rf_engine::Outcome;
use rf_engine::agents::Simple;
use rf_engine::decide::{Agent, Choice, Decision, Question, Wanted};
use rf_engine::rng::JavaRandom;
use rf_engine::rules::Phase;
use rf_engine::state::{Game, Midway, PlayerId};

use crate::eval::{DeckStats, Eval};
use crate::{Ai, Pin, answer, attack, block, number, varies, vote};

/// How the play-outs are shared among the options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alloc {
    /// In turn.
    Equal,
    /// UCB1: more to what looks better so far.
    Ucb,
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub on: bool,
    /// How many whole turns are played after the one that is going on. Zero: only the rest of this turn.
    pub horizon: u32,
    /// The time for one decision; zero for no limit.
    pub budget: Duration,
    /// The most play-outs for one decision.
    pub cap: usize,
    /// The most options, passing included.
    pub options: usize,
    pub alloc: Alloc,
    /// Each option is played out at least this often, or the search is given up.
    pub least: usize,
    /// Passing is chosen over the best action only if it wins this much more often.
    pub edge: f64,
    /// Attacks and blocks are chosen by play-outs too ([`crate::choose`]).
    pub combat: bool,
    /// The most whole plans for the attack or the blocks that are played out, the usual one included.
    pub combat_options: usize,
    /// The usual plan is left for another only if that wins this much more often.
    pub combat_edge: f64,
    /// The measure of a position where the play-outs stop.
    pub eval: Eval,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            on: true,
            horizon: 3,
            budget: Duration::from_millis(300),
            cap: 48,
            options: 3,
            alloc: Alloc::Equal,
            least: 2,
            edge: 0.01,
            combat: true,
            combat_options: 5,
            combat_edge: 0.03,
            eval: Eval::default(),
        }
    }
}

/// Scale of the logistic that turns a difference in [`crate::eval::score`] into a chance of winning: a position that is 150
/// points ahead (about 30 cards) is 73% to win. A guess, to be fitted to games played (`docs/AI_BUGS.md`).
pub(crate) const SCALE: f64 = 150.0;

/// What a game at the horizon is worth to `me`, from 0 to 1. The only place that the stand-in is made.
pub fn estimate(g: &Game, me: PlayerId, stats: &DeckStats, eval: &Eval) -> f64 {
    match g.winner {
        Some(Some(w)) => return f64::from(u8::from(w == me)),
        Some(None) => return 0.5,
        None => {}
    }
    if g.player(me).lost {
        return 0.0;
    }
    eval.chance(g, me, stats)
}

/// The fast player of a play-out: the heuristics of [`Ai`] without any search on copies. For the player whose
/// options are compared it first does what the option says.
pub(crate) struct Fast {
    me: PlayerId,
    simple: Simple,
    memory: answer::Memory,
    blocks: block::Blocks,
    rng: JavaRandom,
    assault: bool,
    /// The answer to the first choice of the action, if it was found best with one.
    pin: Option<Pin>,
    /// Passes the first time it has priority in this position, when passing is the option.
    pass_at: Option<(u32, Phase, usize)>,
}

impl Fast {
    pub(crate) fn new(me: PlayerId, seed: i64) -> Self {
        Self {
            me,
            simple: Simple::default(),
            memory: answer::Memory::default(),
            blocks: block::Blocks::default(),
            rng: JavaRandom::new(seed),
            assault: false,
            pin: None,
            pass_at: None,
        }
    }
}

impl Agent for Fast {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        if d.player == self.me {
            if let Some(pin) = &self.pin
                && varies(&d.question)
                && d.question == pin.question
                && d.choices == pin.choices
                && d.allows(&pin.answer)
            {
                return self.pin.take().map(|p| p.answer).unwrap_or_default();
            }
            if d.question == Question::Priority
                && let Some(at) = self.pass_at.take()
                && at == (g.turn, g.phase, g.stack.len())
                && let Some(i) = d.choices.iter().position(|c| *c == Choice::Pass)
            {
                return vec![i];
            }
        }
        match &d.question {
            Question::Priority => self.simple.decide(g, d),
            Question::Attack => {
                let attacks = attack::declare(g, d, &self.rng);
                self.assault = attacks.assault;
                attacks.picks
            }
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
            Question::Choose(Wanted::Vote) => vote::vote(g, d, &self.rng),
            Question::Choose(Wanted::Number) => number::name(g, d, &self.rng),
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

/// What can be done at a decision, for the play-outs.
#[derive(Clone, Debug)]
pub struct Opt {
    /// `None`: pass (or take the first of the orders).
    pub choice: Option<Choice>,
    pub pin: Option<Pin>,
    /// For the triggers: the order, as indices into what is offered.
    pub order: Vec<usize>,
    /// For the attack and the blocks: the plan, from the question on which the copy was made.
    pub midway: Option<Midway>,
}

fn agents(g: &Game, me: PlayerId, seed: i64) -> Vec<Box<dyn Agent>> {
    g.player_ids().map(|p| Box::new(Fast::new(me, seed ^ (i64::from(p.0) * 0x9e37))) as Box<dyn Agent>).collect()
}

/// One play-out of `opt`, made with `seed`: how good the end is for `me`, or `None` if it could not be played.
fn once(g: &Game, me: PlayerId, seed: i64, stats: &DeckStats, opt: &Opt, cfg: &Config) -> Option<f64> {
    let mut copy = Ai::copy(g, me, seed);
    let mut io = agents(&copy, me, seed);
    let who;
    if let Some(midway) = &opt.midway {
        let played = copy.play_out_from(&mut io, midway.clone(), cfg.horizon);
        return match played {
            Ok(Outcome::Finished(_) | Outcome::TurnLimit | Outcome::EndlessTurn) => {
                Some(estimate(&copy, me, stats, &cfg.eval))
            }
            Err(_) => None,
        };
    } else if copy.ordering.is_some() {
        // the triggers that were being put in order, in this order
        let (p, mine) = copy.ordering.take()?;
        let ordered = opt.order.iter().map(|i| mine.get(*i).cloned()).collect::<Option<Vec<_>>>()?;
        if copy.stack_ordered(&mut io, p, ordered).ok()? {
            return None;
        }
        who = copy.active;
    } else {
        who = copy.active;
        let mut fast = Fast::new(me, seed ^ 0x51);
        match &opt.choice {
            Some(choice) => {
                fast.pin = opt.pin.clone();
                io[usize::from(me.0)] = Box::new(fast);
                if !copy.try_action(&mut io, me, choice).ok()? {
                    return None;
                }
            }
            None => {
                fast.pass_at = Some((copy.turn, copy.phase, copy.stack.len()));
                io[usize::from(me.0)] = Box::new(fast);
            }
        }
    }
    let played = copy.play_out(&mut io, who, cfg.horizon);
    match played {
        Ok(Outcome::Finished(_) | Outcome::TurnLimit | Outcome::EndlessTurn) => {
            Some(estimate(&copy, me, stats, &cfg.eval))
        }
        Err(_) => None,
    }
}

/// What a search found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The mean value of each option, and how often it was played out.
    pub values: Vec<(f64, usize)>,
    /// The best option, if the search got far enough to say.
    pub best: Option<usize>,
}

/// Plays out the options and says which is best. `opts[0]` is what is done when nothing is better: the usual order of
/// triggers, or, if `act`, passing, which is chosen over the best of the others only if it is better by [`Config::edge`].
pub fn search(g: &Game, me: PlayerId, stats: &DeckStats, opts: &[Opt], cfg: &Config, seed: i64, act: bool) -> Found {
    let stand = if act { Stand::Pass } else { Stand::Best };
    search_with(g, me, stats, opts, cfg, seed, stand, cfg.edge)
}

/// What is chosen when the options have been played out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stand {
    /// The best of all.
    Best,
    /// `opts[0]` is passing: the best of the others, unless passing is better by the edge.
    Pass,
    /// `opts[0]` is what is done anyway: it stays unless another is better by the edge.
    Default,
}

/// [`search`] with the way to choose and the edge that goes with it.
#[allow(clippy::too_many_arguments)]
pub fn search_with(
    g: &Game,
    me: PlayerId,
    stats: &DeckStats,
    opts: &[Opt],
    cfg: &Config,
    seed: i64,
    stand: Stand,
    edge: f64,
) -> Found {
    let act = stand == Stand::Pass;
    let started = Instant::now();
    let k = opts.len();
    let (mut n, mut sum, mut failed) = (vec![0usize; k], vec![0.0f64; k], vec![0usize; k]);
    let mut total = 0;
    let mut tries = 0;
    let cap = cfg.cap.max(cfg.least * k);
    while total < cap && tries < cap * 2 {
        let timed_out = !cfg.budget.is_zero() && started.elapsed() >= cfg.budget;
        let covered = n.iter().all(|c| *c >= cfg.least);
        if timed_out && covered {
            break;
        }
        if timed_out && started.elapsed() >= cfg.budget * 3 {
            break;
        }
        let i = match cfg.alloc {
            Alloc::Equal => (0..k).min_by_key(|i| (n[*i] + failed[*i], *i)).unwrap_or(0),
            Alloc::Ucb => match (0..k).find(|i| n[*i] < cfg.least) {
                Some(i) => i,
                None => {
                    let ln = (total.max(2) as f64).ln();
                    let ucb = |i: usize| sum[i] / n[i] as f64 + (2.0 * ln / n[i] as f64).sqrt() * 0.5;
                    (0..k).max_by(|a, b| ucb(*a).total_cmp(&ucb(*b))).unwrap_or(0)
                }
            },
        };
        tries += 1;
        // the same deal and dice for the k-th play-out of every option
        let deal = seed.wrapping_add((n[i] + failed[i]) as i64 * 104_729);
        match once(g, me, deal, stats, &opts[i], cfg) {
            Some(v) => {
                n[i] += 1;
                sum[i] += v;
                total += 1;
            }
            None => {
                failed[i] += 1;
                if failed[i] > 3 && n[i] == 0 {
                    return Found::default();
                }
            }
        }
    }
    let values: Vec<(f64, usize)> =
        (0..k).map(|i| (if n[i] > 0 { sum[i] / n[i] as f64 } else { f64::NAN }, n[i])).collect();
    if n.iter().any(|c| *c < cfg.least) {
        return Found { values, best: None };
    }
    let mut best = usize::from(act);
    for i in best + 1..k {
        if values[i].0 > values[best].0 + 1e-9 {
            best = i;
        }
    }
    // what the one-ply look found better than passing stands unless passing is clearly better (`Config::edge`)
    if act && values[0].0 > values[best].0 + edge {
        best = 0;
    }
    if stand == Stand::Default {
        best = 0;
        for i in 1..k {
            if values[i].0 > values[best].0 + 1e-9 {
                best = i;
            }
        }
        if best != 0 && values[best].0 < values[0].0 + edge {
            best = 0;
        }
    }
    Found { values, best: Some(best) }
}

/// The orders in which `n` triggers may be put on the stack, no two of them the same for what is offered.
pub fn orders(d: &Decision) -> Vec<Vec<usize>> {
    let n = d.choices.len();
    if !(2..=3).contains(&n) || d.min != n || d.max != n {
        return Vec::new();
    }
    let mut all: Vec<Vec<usize>> = Vec::new();
    let mut p: Vec<usize> = (0..n).collect();
    permute(&mut p, 0, &mut all);
    all.sort();
    let mut seen = Vec::new();
    all.retain(|o| {
        let key: Vec<&Choice> = o.iter().map(|i| &d.choices[*i]).collect();
        let fresh = !seen.contains(&key);
        if fresh {
            seen.push(key);
        }
        fresh
    });
    // the usual order first: it is what is done when nothing is better
    all
}

fn permute(p: &mut Vec<usize>, at: usize, out: &mut Vec<Vec<usize>>) {
    if at == p.len() {
        out.push(p.clone());
        return;
    }
    for i in at..p.len() {
        p.swap(at, i);
        permute(p, at + 1, out);
        p.swap(at, i);
    }
}

/// The order of triggers that wins most often, if it was worth looking.
pub fn order_triggers(g: &Game, d: &Decision, cfg: &Config, seed: i64) -> Option<Vec<usize>> {
    let me = d.player;
    g.ordering.as_ref().filter(|(p, _)| *p == me)?;
    let all = orders(d);
    if all.len() < 2 {
        return None;
    }
    let opts: Vec<Opt> = all.iter().map(|o| Opt { choice: None, pin: None, order: o.clone(), midway: None }).collect();
    let stats = DeckStats::of(g, me);
    let cfg = Config { cap: cfg.cap.max(opts.len() * 4), ..*cfg };
    let found = search(g, me, &stats, &opts, &cfg, seed, false);
    found.best.map(|i| all[i].clone())
}
