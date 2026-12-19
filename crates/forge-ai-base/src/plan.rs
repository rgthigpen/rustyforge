//! Planning the next turn while other things are going on (stage 4).
//!
//! At the end of its own turn, and whenever the game changes while the others play, the AI works out in the
//! background what it would do on its next turn if nothing else changed: it plays that turn on a copy of the game
//! that it may know (see [`crate::hidden`]), with the opponents doing nothing, and writes down the actions it took
//! (a [`Plan`]). The first decision of a turn is tried in a few ways, each followed by the usual play for the rest of
//! the turn, and the way that leaves the best position is the plan, so that actions come in a good order (a land
//! before the spell that needs it, a creature before the aura for it).
//!
//! - **One thread:** each [`Planner`] has one background thread, which is told to stop as soon as the game changes
//!   again, and which stops for as long as its player is deciding. It never takes the game's time.
//! - **Stale:** a plan has a [`stamp`] of what is on the table (what its player may see: permanents, life,
//!   graveyards, not hands). When the stamp of the game is a different one the plan is looked at again first: its steps are
//!   played on the new copy, and if they can all be done and leave the position as good as before, it is kept; else
//!   the turn is searched anew.
//! - **Use:** on its turn the player takes the next step of a plan that is current (still possible, in its phase) and
//!   weighs only what is new (a card that it just drew) against it. If there is no plan, it decides as it always did.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use forge_engine::agents::Simple;
use forge_engine::decide::{Agent, Choice, Decision, Question};
use forge_engine::rules::Phase;
use forge_engine::state::{Game, PlayerId};

use crate::eval::{DeckStats, Eval};
use crate::{Ai, Kind, Pin};

/// One thing that the plan has its player do.
#[derive(Clone, Debug)]
pub struct Step {
    pub choice: Choice,
    pub phase: Phase,
    /// What the first choice of the action was found best with.
    pub pin: Option<Pin>,
}

/// What a player means to do on their next turn.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Which turn of its player it is for: the number of turns they will have had.
    pub turn: i32,
    /// What the table looked like when it was made, see [`stamp`].
    pub stamp: u64,
    pub steps: Vec<Step>,
    /// The actions that were there to choose from at some time of the turn: what is not here is new.
    pub known: HashSet<Kind>,
    /// How good the position was at the end of the turn.
    pub score: i64,
}

/// A number for what `me` can see on the table, not counting what is tapped and what is in hands: what makes a plan
/// for the next turn out of date. Draws and untapping change nothing about it.
pub fn stamp(g: &Game, me: PlayerId) -> u64 {
    let mut h = DefaultHasher::new();
    me.0.hash(&mut h);
    for id in &g.battlefield {
        let c = g.card(*id);
        let counters: i32 = c.counters.iter().map(|(_, n)| *n).sum();
        (id.0, c.controller.0, c.now.power, c.now.toughness, c.attached_to.map(|a| a.0), counters).hash(&mut h);
    }
    // the order of the players follows whose turn it is
    let mut alive = g.alive();
    alive.sort_unstable();
    for q in alive {
        let p = g.player(q);
        (q.0, p.life, p.graveyard.len(), p.exile.len(), p.command.len()).hash(&mut h);
    }
    g.monarch.map(|p| p.0).hash(&mut h);
    h.finish()
}

/// What planning cost, read afterwards.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanStats {
    /// Plans that were made or kept.
    pub made: u64,
    /// Of those, the ones that were looked at again and kept as they were.
    pub kept: u64,
    /// Jobs that were stopped, because the game changed again or the time was up.
    pub stopped: u64,
    /// Turns that were played on copies.
    pub rollouts: u64,
    /// The time of the background thread.
    pub time: Duration,
}

#[derive(Default)]
struct Shared {
    plan: Mutex<Option<Plan>>,
    /// Stops the job that is being done (it is also the copies' "game left").
    cancel: Mutex<Option<Arc<AtomicBool>>>,
    /// Jobs that were given and not finished.
    pending: AtomicUsize,
    /// The player is deciding: planning waits.
    deciding: AtomicBool,
    made: AtomicU64,
    kept: AtomicU64,
    stopped: AtomicU64,
    rollouts: AtomicU64,
    nanos: AtomicU64,
}

struct Request {
    game: Game,
    me: PlayerId,
    seed: i64,
    turn: i32,
    stamp: u64,
    old: Option<Plan>,
    eval: Eval,
    cancel: Arc<AtomicBool>,
}

pub struct Planner {
    shared: Arc<Shared>,
    tx: Sender<Request>,
}

impl Planner {
    pub fn start(time: Duration, options: usize) -> Self {
        let shared = Arc::<Shared>::default();
        let (tx, rx) = mpsc::channel();
        let theirs = Arc::clone(&shared);
        // a failure to start a thread only means that there is no planning
        let _ = std::thread::Builder::new()
            .name("ai-plan".into())
            .stack_size(32 << 20)
            .spawn(move || work(&rx, &theirs, time, options));
        Self { shared, tx }
    }

    /// Whether there is a plan for this turn that fits the table.
    pub fn matches(&self, turn: i32, stamp: u64) -> bool {
        self.shared.plan.lock().ok().is_some_and(|p| p.as_ref().is_some_and(|p| p.turn == turn && p.stamp == stamp))
    }

    pub fn plan(&self, turn: i32, stamp: u64) -> Option<Plan> {
        self.shared.plan.lock().ok()?.as_ref().filter(|p| p.turn == turn && p.stamp == stamp).cloned()
    }

    /// The plan that is there for this turn, whatever the table looks like.
    pub fn old(&self, turn: i32) -> Option<Plan> {
        self.shared.plan.lock().ok()?.as_ref().filter(|p| p.turn == turn).cloned()
    }

    pub fn pending(&self) -> bool {
        self.shared.pending.load(Ordering::SeqCst) > 0
    }

    /// Tells the thread that its player is (not) deciding.
    pub fn deciding(&self, on: bool) {
        self.shared.deciding.store(on, Ordering::SeqCst);
    }

    pub fn stats(&self) -> PlanStats {
        let s = &self.shared;
        PlanStats {
            made: s.made.load(Ordering::Relaxed),
            kept: s.kept.load(Ordering::Relaxed),
            stopped: s.stopped.load(Ordering::Relaxed),
            rollouts: s.rollouts.load(Ordering::Relaxed),
            time: Duration::from_nanos(s.nanos.load(Ordering::Relaxed)),
        }
    }

    /// Asks for a plan for `me`'s turn number `turn`, from this game. What is being worked on is stopped.
    #[allow(clippy::too_many_arguments)]
    pub fn submit(&self, g: &Game, me: PlayerId, stamp: u64, turn: i32, old: Option<Plan>, seed: i64, eval: Eval) {
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut current) = self.shared.cancel.lock()
            && let Some(before) = current.replace(Arc::clone(&cancel))
        {
            before.store(true, Ordering::SeqCst);
        }
        self.shared.pending.fetch_add(1, Ordering::SeqCst);
        let request = Request { game: g.clone(), me, seed, turn, stamp, old, eval, cancel };
        if self.tx.send(request).is_err() {
            self.shared.pending.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Planner {
    fn drop(&mut self) {
        if let Ok(current) = self.shared.cancel.lock()
            && let Some(c) = current.as_ref()
        {
            c.store(true, Ordering::SeqCst);
        }
    }
}

fn work(rx: &Receiver<Request>, shared: &Arc<Shared>, time: Duration, options: usize) {
    while let Ok(mut request) = rx.recv() {
        // only the last request counts: the others are out of date, and were told to stop
        while let Ok(newer) = rx.try_recv() {
            shared.pending.fetch_sub(1, Ordering::SeqCst);
            request = newer;
        }
        let started = Instant::now();
        let done = if request.cancel.load(Ordering::SeqCst) {
            None
        } else {
            std::panic::catch_unwind(AssertUnwindSafe(|| build(&request, shared, time, options))).ok().flatten()
        };
        let spent = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        shared.nanos.fetch_add(spent, Ordering::Relaxed);
        match done {
            Some((plan, kept)) if !request.cancel.load(Ordering::SeqCst) => {
                if let Ok(mut slot) = shared.plan.lock() {
                    *slot = Some(plan);
                }
                shared.made.fetch_add(1, Ordering::Relaxed);
                if kept {
                    shared.kept.fetch_add(1, Ordering::Relaxed);
                }
            }
            _ => {
                shared.stopped.fetch_add(1, Ordering::Relaxed);
            }
        }
        shared.pending.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The opponents in a copy: they do nothing with priority, as nothing is changed, and are as the simple player is for
/// the rest.
struct Idle(Simple);

impl Agent for Idle {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        match d.question {
            Question::Priority => vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)],
            Question::Attack if d.min == 0 => Vec::new(),
            _ => self.0.decide(g, d),
        }
    }
}

fn idle(g: &Game) -> Vec<Box<dyn Agent>> {
    g.player_ids().map(|_| Box::new(Idle(Simple::default())) as Box<dyn Agent>).collect()
}

/// The table as it is, taken to the start of the next turn of `me`: what is on the stack resolves, combat is over, and
/// it is their turn. The copy ends when `cancel` is set.
fn prepare(real: &Game, me: PlayerId, seed: i64, cancel: &Arc<AtomicBool>) -> Option<Game> {
    let mut g = Ai::copy(real, me, seed);
    g.leave = Arc::clone(cancel);
    g.resolve_stack(&mut idle(&g), 40).ok()?;
    if !g.stack.is_empty() || g.winner.is_some() {
        return None;
    }
    g.combat = None;
    (g.turn_over, g.combat_over, g.active) = (false, false, me);
    Some(g)
}

#[derive(Default)]
struct Record {
    steps: Vec<Step>,
    kinds: HashSet<Kind>,
    /// The actions of the first decision of the turn, one of each kind.
    first: Vec<Choice>,
    seen_first: bool,
    failed: bool,
}

/// How a turn is played on a copy.
enum Mode {
    Greedy,
    /// This first, then as usual.
    Force(Choice),
    /// These steps, and then as usual: is the plan still possible?
    Script(Vec<Step>),
}

/// Plays the turn of `me` in a copy, with the usual play and what it is told to do first, and writes it down.
struct Rollout {
    ai: Ai,
    me: PlayerId,
    record: Rc<RefCell<Record>>,
    script: VecDeque<Step>,
    force: Option<Choice>,
    shared: Arc<Shared>,
    cancel: Arc<AtomicBool>,
    hard: Instant,
}

impl Agent for Rollout {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        // the player has the game's time
        while self.shared.deciding.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if Instant::now() > self.hard {
            self.cancel.store(true, Ordering::SeqCst);
        }
        let mine = d.question == Question::Priority && d.player == self.me && g.active == self.me && g.stack.is_empty();
        if !mine {
            return self.ai.decide(g, d);
        }
        let index = |c: &Choice| d.choices.iter().position(|o| o == c);
        {
            let mut rec = self.record.borrow_mut();
            for c in &d.choices {
                if let Some(k) = Ai::kind(g, c) {
                    rec.kinds.insert(k);
                }
            }
            if g.phase == Phase::Main1 && !rec.seen_first {
                rec.seen_first = true;
                let mut seen = HashSet::new();
                rec.first =
                    d.choices.iter().filter(|c| Ai::kind(g, c).is_some_and(|k| seen.insert(k))).cloned().collect();
                if let Some(f) = self.force.take() {
                    match index(&f) {
                        Some(i) => {
                            rec.steps.push(Step { choice: f, phase: g.phase, pin: None });
                            self.ai.pin = None;
                            return vec![i];
                        }
                        None => rec.failed = true,
                    }
                }
            }
            if let Some(next) = self.script.front().cloned() {
                if next.phase == g.phase {
                    match index(&next.choice) {
                        Some(i) => {
                            let step = self.script.pop_front().unwrap_or_else(|| next.clone());
                            self.ai.pin = step.pin.clone();
                            rec.steps.push(step);
                            return vec![i];
                        }
                        None => {
                            rec.failed = true;
                            self.script.clear();
                        }
                    }
                } else if next.phase < g.phase {
                    rec.failed = true;
                    self.script.clear();
                } else {
                    // not yet
                    return vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)];
                }
            }
        }
        let answer = self.ai.decide(g, d);
        if let Some(c) = answer.first().and_then(|i| d.choices.get(*i))
            && *c != Choice::Pass
        {
            self.record.borrow_mut().steps.push(Step { choice: c.clone(), phase: g.phase, pin: self.ai.pin.clone() });
        }
        answer
    }
}

struct Rolled {
    score: i64,
    record: Record,
}

fn rollout(
    base: &Game,
    me: PlayerId,
    seed: i64,
    stats: &DeckStats,
    eval: Eval,
    mode: Mode,
    ctx: &Ctx,
) -> Option<Rolled> {
    let mut g = base.clone();
    let record = Rc::new(RefCell::new(Record::default()));
    let mut ai = Ai::new(seed).valuing(eval);
    ai.planning = false;
    ai.playouts.on = false; // a play-out is played by the plain AI, not by one that plays out
    ai.logged = false; // nor are its decisions real ones
    let (script, force) = match mode {
        Mode::Greedy => (VecDeque::new(), None),
        Mode::Force(c) => (VecDeque::new(), Some(c)),
        Mode::Script(s) => (s.into(), None),
    };
    let mut io = idle(&g);
    io[usize::from(me.0)] = Box::new(Rollout {
        ai,
        me,
        record: Rc::clone(&record),
        script,
        force,
        shared: Arc::clone(ctx.shared),
        cancel: Arc::clone(ctx.cancel),
        hard: ctx.hard,
    });
    let until = g.turn + 1;
    ctx.shared.rollouts.fetch_add(1, Ordering::Relaxed);
    g.resume(&mut io, until).ok()?;
    let score = eval.score(&g, me, stats);
    drop(io);
    let record = Rc::try_unwrap(record).ok()?.into_inner();
    Some(Rolled { score, record })
}

struct Ctx<'a> {
    shared: &'a Arc<Shared>,
    cancel: &'a Arc<AtomicBool>,
    hard: Instant,
}

fn build(req: &Request, shared: &Arc<Shared>, time: Duration, options: usize) -> Option<(Plan, bool)> {
    let (me, started) = (req.me, Instant::now());
    let ctx = Ctx { shared, cancel: &req.cancel, hard: started + time * 3 };
    let base = prepare(&req.game, me, req.seed, &req.cancel)?;
    let stats = DeckStats::of(&base, me);
    let made = |r: Rolled, known: HashSet<Kind>| Plan {
        turn: req.turn,
        stamp: req.stamp,
        steps: r.record.steps,
        known: known.into_iter().chain(r.record.kinds).collect(),
        score: r.score,
    };
    // the plan that there was: can it still be done, and is it as good?
    if let Some(old) = req.old.as_ref().filter(|o| o.turn == req.turn) {
        let again = rollout(&base, me, req.seed, &stats, req.eval, Mode::Script(old.steps.clone()), &ctx);
        if let Some(r) = again.filter(|r| !r.record.failed && r.score >= old.score) {
            return Some((made(r, old.known.clone()), true));
        }
    }
    let first = rollout(&base, me, req.seed, &stats, req.eval, Mode::Greedy, &ctx)?;
    let tried = first.record.first.clone();
    let taken = first.record.steps.first().map(|s| s.choice.clone());
    let mut known = first.record.kinds.clone();
    let mut best = first;
    // what else could come first, the dearest spells and lands first
    let mut others: Vec<Choice> = tried.into_iter().filter(|c| Some(c) != taken.as_ref()).collect();
    others.sort_by_key(|c| Ai::order(&base, c));
    for c in others.into_iter().take(options) {
        if started.elapsed() > time || req.cancel.load(Ordering::SeqCst) {
            break;
        }
        let Some(r) = rollout(&base, me, req.seed, &stats, req.eval, Mode::Force(c), &ctx) else { break };
        known.extend(r.record.kinds.iter().cloned());
        if !r.record.failed && r.score > best.score + req.eval.margin() {
            best = r;
        }
    }
    Some((made(best, known), false))
}
