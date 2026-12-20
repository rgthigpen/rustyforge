//! `forge bench`: judges a change to the AI by playing the candidate (`forge-ai`) against the last accepted version
//! (`forge-ai-base`, a frozen copy), as `docs/AI_BUGS.md` ("How a change to the AI is judged") says.
//!
//! - A: two players, 20 fixed decks (`bench/decks-two.txt`), every ordered pair, seats alternating. Score of the candidate.
//! - B: four players, Commander, the candidate in one seat and the accepted AI in three (`bench/decks-commander.txt`).
//! - C: the scripted positions of `crates/forge-ai/tests`, run with `cargo test`.
//! - D: how long decisions take, in A and B and on crowded tables.

use std::cell::RefCell;
use std::io;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use forge_engine::decide::{Choice, Decision, Question};
use forge_engine::{Agent, Game, Library, Outcome, PlayerId, Stop};

use crate::aivs::Planning;
use crate::crowd;
use crate::games::{Deck, TooSlow, new_game, too_long};

/// Games of set A and B when nothing else is asked.
const GAMES_A: usize = 2000;
const GAMES_B: usize = 400;
/// The most that a sequential test plays when nothing else is asked.
const GAMES_SPRT: usize = 6000;
/// The sequential test: the strength that is not worth keeping and the one that is, and the errors allowed.
const H0: f64 = 0.50;
const H1: f64 = 0.53;
const ALPHA_BETA: f64 = 0.05;
/// The tokens (and cards) of the crowded tables, and how many of them each player has.
const CROWDS: [&str; 2] = ["g_2_2_bear", "Llanowar Elves"];
const CROWD_SIZES: [usize; 3] = [50, 200, 500];

/// Limits of set D, in milliseconds.
const MEDIAN_MS: f64 = 5.0;
const P95_MS: f64 = 350.0;
const LONGEST_MS: f64 = 1000.0;
const CROWDED_MS: f64 = 2000.0;
/// How much slower than the accepted version a change may be unless it is clearly stronger.
const SLOWER: f64 = 1.20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Candidate,
    Base,
}

fn make(side: Side, seed: i64, planning: Planning) -> Box<dyn Agent> {
    match side {
        Side::Candidate => {
            let mut ai = crate::aivs::candidate(seed);
            ai.planning = planning != Planning::Off;
            ai.wait_for_plan = planning == Planning::Wait;
            Box::new(ai) as Box<dyn Agent>
        }
        Side::Base => {
            let mut ai = forge_ai_base::Ai::new(seed);
            ai.planning = planning != Planning::Off;
            ai.wait_for_plan = planning == Planning::Wait;
            // the same play-outs as the candidate, so that the two are compared like for like
            if let Some(c) = crate::aivs::PLAYOUTS.get() {
                ai.playouts = forge_ai_base::playout::Config {
                    on: c.on,
                    horizon: c.horizon,
                    budget: c.budget,
                    cap: c.cap,
                    options: c.options,
                    alloc: match c.alloc {
                        forge_ai::playout::Alloc::Equal => forge_ai_base::playout::Alloc::Equal,
                        forge_ai::playout::Alloc::Ucb => forge_ai_base::playout::Alloc::Ucb,
                    },
                    least: c.least,
                    edge: c.edge,
                    combat: c.combat,
                    combat_options: c.combat_options,
                    combat_edge: c.combat_edge,
                    // its own measure: `--eval` is about the candidate
                    eval: ai.playouts.eval,
                };
            }
            if crate::aivs::BASE_NO_PLAYOUTS.load(std::sync::atomic::Ordering::Relaxed) {
                ai.playouts.on = false;
            }
            Box::new(ai) as Box<dyn Agent>
        }
    }
}

/// What the decisions of one player took.
#[derive(Default)]
struct Log {
    /// Microseconds of each decision about priority where there was something to do besides passing.
    priority: Vec<u32>,
    /// Microseconds of each decision about the attack and the blocks that offered something to choose.
    combat: Vec<u32>,
    /// The longest decision of any kind.
    longest: Duration,
}

/// Times what a player decides, and ends a game that takes too long.
struct Timer {
    inner: Box<dyn Agent>,
    start: Instant,
    log: Rc<RefCell<Log>>,
}

impl Timer {
    fn look_at_the_clock(&self) {
        if self.start.elapsed() > too_long() {
            std::panic::resume_unwind(Box::new(TooSlow));
        }
    }
}

impl Agent for Timer {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        self.look_at_the_clock();
        let began = Instant::now();
        let answer = self.inner.decide(g, d);
        let took = began.elapsed();
        let mut log = self.log.borrow_mut();
        log.longest = log.longest.max(took);
        if d.question == Question::Priority && d.choices.len() > 1 {
            log.priority.push(u32::try_from(took.as_micros()).unwrap_or(u32::MAX));
        }
        if matches!(d.question, Question::Attack | Question::Block(_)) && !d.choices.is_empty() {
            log.combat.push(u32::try_from(took.as_micros()).unwrap_or(u32::MAX));
        }
        answer
    }

    fn concedes(&mut self, g: &Game, p: PlayerId) -> bool {
        self.inner.concedes(g, p)
    }

    fn has_priority(&mut self, g: &Game, p: PlayerId, choices: &[Choice]) -> bool {
        self.look_at_the_clock();
        self.inner.has_priority(g, p, choices)
    }

    fn settled(&mut self, g: &Game, d: &Decision, answer: &[usize]) {
        self.inner.settled(g, d, answer);
    }
}

/// A deck from the lists in `bench/`.
struct Loaded {
    name: String,
    /// The archetype, or the commander.
    tag: String,
    main: Deck,
    outside: Deck,
    commanders: Deck,
}

fn list(path: &Path) -> io::Result<Vec<Vec<String>>> {
    let text =
        std::fs::read_to_string(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    Ok(lines.map(|l| l.split('\t').map(|c| c.trim().to_owned()).collect()).collect())
}

fn load(library: &Library, dir: &Path, file: &str) -> io::Result<Vec<Loaded>> {
    let mut decks = Vec::new();
    for cols in list(&dir.join(file))? {
        let path = dir.join(&cols[0]);
        let text =
            std::fs::read_to_string(&path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        let bad = |e: &dyn std::fmt::Debug| io::Error::other(format!("{}: {e:?}", path.display()));
        let main = library.deck(&text).map_err(|e| bad(&e))?;
        let (outside, _) = library.sideboard(&text);
        let mut commanders = Deck::new();
        let mut section = String::new();
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_lowercase();
            } else if section == "commander"
                && let Some((n, name)) = line.split_once(' ')
                && let Ok(n) = n.parse::<usize>()
            {
                let name = name.split('|').next().unwrap_or(name).trim();
                let card = library.find(name).map_err(|e| bad(&e))?;
                commanders.extend(std::iter::repeat_n(card, n));
            }
        }
        let name = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        decks.push(Loaded { name, tag: cols.get(1).cloned().unwrap_or_default(), main, outside, commanders });
    }
    Ok(decks)
}

/// How a game ended, by the seat of the winner.
enum End {
    Won(usize),
    Draw,
    Slow,
    Broke(String),
}

struct Played {
    end: End,
    /// For each seat, the microseconds of its decisions.
    times: Vec<Vec<u32>>,
    /// The same for the decisions about attacks and blocks.
    combat: Vec<Vec<u32>>,
}

/// One game: the decks and the AIs sit in the same order, and the game is decided by `seed`.
fn play_game(library: &Library, decks: &[&Loaded], sides: &[Side], seed: i64, planning: Planning) -> Played {
    let logs: Vec<Rc<RefCell<Log>>> = decks.iter().map(|_| Rc::default()).collect();
    let run = || {
        let named = decks.iter().map(|d| (d.name.clone(), d.main.clone(), d.outside.clone())).collect();
        let mut game = new_game(library, named, seed, false);
        for (p, d) in game.player_ids().zip(decks) {
            game.add_commanders(p, d.commanders.clone());
        }
        game.guarded = true;
        let start = Instant::now();
        let mut agents: Vec<Box<dyn Agent>> = sides
            .iter()
            .enumerate()
            .map(|(i, side)| {
                let ai = make(*side, seed.wrapping_add(i as i64 * 1_000_003), planning);
                Box::new(Timer { inner: ai, start, log: Rc::clone(&logs[i]) }) as Box<dyn Agent>
            })
            .collect();
        game.play(&mut agents, 200)
    };
    let end = match catch_unwind(AssertUnwindSafe(run)) {
        Err(why) if why.is::<TooSlow>() => End::Slow,
        Err(_) => End::Broke("panicked".to_owned()),
        Ok(Ok(Outcome::Finished(Some(p)))) => End::Won(usize::from(p.0)),
        Ok(Ok(_)) => End::Draw,
        Ok(Err(Stop::IllegalAnswer(m))) => End::Broke(format!("illegal answer to {m}")),
        Ok(Err(stop)) => End::Broke(format!("{stop:?}")),
    };
    Played {
        end,
        times: logs.iter().map(|l| std::mem::take(&mut l.borrow_mut().priority)).collect(),
        combat: logs.iter().map(|l| std::mem::take(&mut l.borrow_mut().combat)).collect(),
    }
}

/// Runs `f` for each number of the range on all cores, in no particular order, and gives the results in order.
fn par<T: Send>(range: Range<usize>, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, Into::into);
    let next = AtomicUsize::new(range.start);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= range.end {
                            break;
                        }
                        mine.push((i, f(i)));
                    }
                    mine
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("games report their own panics")).collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}

fn chunk() -> usize {
    (8 * std::thread::available_parallelism().map_or(1, usize::from)).max(100)
}

/// Scores of games: win 1, draw 1/2, loss 0 (set B: draw 1/4).
#[derive(Clone, Default)]
struct Tally {
    n: usize,
    sum: f64,
    sumsq: f64,
    won: usize,
    drawn: usize,
    lost: usize,
}

impl Tally {
    fn add(&mut self, x: f64) {
        self.n += 1;
        self.sum += x;
        self.sumsq += x * x;
    }

    fn mean(&self) -> f64 {
        if self.n == 0 { f64::NAN } else { self.sum / self.n as f64 }
    }

    fn variance(&self) -> f64 {
        if self.n < 2 {
            return 0.25;
        }
        let n = self.n as f64;
        ((self.sumsq - self.sum * self.sum / n) / (n - 1.0)).max(1e-9)
    }

    /// Half of the 95% interval.
    fn half(&self) -> f64 {
        1.96 * (self.variance() / self.n.max(1) as f64).sqrt()
    }

    fn lo(&self) -> f64 {
        self.mean() - self.half()
    }

    fn hi(&self) -> f64 {
        self.mean() + self.half()
    }

    fn show(&self) -> String {
        format!("{:.1}% ({:.1} to {:.1})", 100.0 * self.mean(), 100.0 * self.lo(), 100.0 * self.hi())
    }
}

fn elo(score: f64) -> f64 {
    400.0 * (score / (1.0 - score)).log10()
}

/// The result of one game of A or B.
struct Record {
    /// The deck of the candidate and of the others.
    own: usize,
    other: usize,
    /// The score of the candidate, or why there is none.
    score: Result<f64, End>,
    candidate: Vec<u32>,
    base: Vec<u32>,
    candidate_combat: Vec<u32>,
    base_combat: Vec<u32>,
}

/// Game `g` of set A: the candidate has deck `i`, the accepted AI deck `j`, and the seats alternate.
fn game_a(library: &Library, decks: &[Loaded], g: usize, seed: i64, planning: Planning) -> Record {
    let n = decks.len();
    // the pairs come in a scrambled order, so that the first games already are from all decks
    let (pair, rep) = (g % (n * n) * 143 % (n * n), g / (n * n));
    let (i, j) = (pair / n, pair % n);
    let seat = (rep + pair) % 2;
    let (order, sides) = if seat == 0 {
        ([&decks[i], &decks[j]], [Side::Candidate, Side::Base])
    } else {
        ([&decks[j], &decks[i]], [Side::Base, Side::Candidate])
    };
    let mut played = play_game(library, &order, &sides, seed + g as i64, planning);
    let score = match played.end {
        End::Won(w) => Ok(f64::from(u8::from(w == seat))),
        End::Draw => Ok(0.5),
        other => Err(other),
    };
    Record {
        own: i,
        other: j,
        score,
        candidate: std::mem::take(&mut played.times[seat]),
        base: std::mem::take(&mut played.times[1 - seat]),
        candidate_combat: std::mem::take(&mut played.combat[seat]),
        base_combat: std::mem::take(&mut played.combat[1 - seat]),
    }
}

/// Game `g` of set B: the candidate sits in seat `g % 4`, and the decks move one seat on every four games.
fn game_b(library: &Library, decks: &[Loaded], g: usize, seed: i64, planning: Planning) -> Record {
    let seat = g % 4;
    let shift = (g / 4) % 4;
    let order: Vec<&Loaded> = (0..4).map(|s| &decks[(s + shift) % 4]).collect();
    let sides: Vec<Side> = (0..4).map(|s| if s == seat { Side::Candidate } else { Side::Base }).collect();
    let mut played = play_game(library, &order, &sides, seed + g as i64, planning);
    let score = match played.end {
        End::Won(w) => Ok(f64::from(u8::from(w == seat))),
        End::Draw => Ok(0.25),
        other => Err(other),
    };
    let base = (0..4).filter(|s| *s != seat).flat_map(|s| std::mem::take(&mut played.times[s])).collect();
    let base_combat = (0..4).filter(|s| *s != seat).flat_map(|s| std::mem::take(&mut played.combat[s])).collect();
    Record {
        own: (seat + shift) % 4,
        other: 0,
        score,
        candidate: std::mem::take(&mut played.times[seat]),
        base,
        candidate_combat: std::mem::take(&mut played.combat[seat]),
        base_combat,
    }
}

/// What a set has found.
#[derive(Default)]
struct Found {
    total: Tally,
    slow: usize,
    broke: usize,
    messages: Vec<String>,
    candidate: Vec<u32>,
    base: Vec<u32>,
    candidate_combat: Vec<u32>,
    base_combat: Vec<u32>,
}

impl Found {
    fn take(&mut self, r: Record, par_draw: f64) {
        match r.score {
            Ok(x) => {
                self.total.add(x);
                if x == 1.0 {
                    self.total.won += 1;
                } else if x == par_draw {
                    self.total.drawn += 1;
                } else {
                    self.total.lost += 1;
                }
            }
            Err(End::Slow) => self.slow += 1,
            Err(End::Broke(why)) => {
                self.broke += 1;
                if self.messages.len() < 10 {
                    self.messages.push(why);
                }
            }
            Err(_) => {}
        }
        self.candidate.extend(r.candidate);
        self.base.extend(r.base);
        self.candidate_combat.extend(r.candidate_combat);
        self.base_combat.extend(r.base_combat);
    }
}

/// The sequential probability ratio test of the scores of A, assuming they scatter as they have so far.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sprt {
    Undecided,
    /// The candidate is at least as good as `H1`.
    Better,
    /// The candidate is no better than `H0`.
    NoBetter,
}

fn sprt_state(t: &Tally) -> (f64, Sprt) {
    if t.n < 200 {
        return (0.0, Sprt::Undecided);
    }
    let variance = t.variance().max(0.05);
    let llr = (H1 - H0) / variance * (t.sum - t.n as f64 * (H0 + H1) / 2.0);
    let bound = ((1.0 - ALPHA_BETA) / ALPHA_BETA).ln();
    let state = if llr >= bound {
        Sprt::Better
    } else if llr <= -bound {
        Sprt::NoBetter
    } else {
        Sprt::Undecided
    };
    (llr, state)
}

struct Options {
    sets: String,
    games: Option<usize>,
    seed: Option<i64>,
    sprt: bool,
    dir: PathBuf,
    planning: Planning,
}

fn parse(args: &[&str], planning: Option<Planning>) -> Option<Options> {
    let mut o = Options {
        sets: "all".into(),
        games: None,
        seed: None,
        sprt: false,
        dir: PathBuf::from("bench"),
        planning: planning.unwrap_or(Planning::Off),
    };
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match *a {
            "--set" => o.sets = args.next()?.to_uppercase().replace("ALL", "all"),
            "--games" => o.games = Some(args.next()?.parse().ok()?),
            "--seed" => o.seed = Some(args.next()?.parse().ok()?),
            "--dir" => o.dir = PathBuf::from(args.next()?),
            "--sprt" => o.sprt = true,
            _ => return None,
        }
    }
    (o.sets == "all" || o.sets.chars().all(|c| "ABCD".contains(c))).then_some(o)
}

fn seed_of(dir: &Path, set: char, override_with: Option<i64>) -> io::Result<i64> {
    if let Some(s) = override_with {
        return Ok(s + 1_000_000 * (i64::from(set as u8) - i64::from(b'A')));
    }
    let seeds = list(&dir.join("seeds.txt"))?;
    seeds
        .iter()
        .find_map(|c| {
            (c.first().map(String::as_str) == Some(&set.to_string())).then(|| c.get(1)?.parse().ok()).flatten()
        })
        .ok_or_else(|| io::Error::other(format!("no seed for set {set} in seeds.txt")))
}

/// Results of the sets, for the table and the verdict.
#[derive(Default)]
struct Results {
    a: Option<(Found, usize, Option<Sprt>)>,
    b: Option<Found>,
    /// Tests that failed, how many ran, or why they did not.
    c: Option<Result<(usize, Vec<String>), String>>,
    crowded_worst: Option<f64>,
    crowded_broke: usize,
    /// The decisions of the candidate and of the accepted AI in A and B.
    speed: Option<(Speed, Speed)>,
    /// The decisions about attacks and blocks of the candidate and of the accepted AI.
    combat_speed: Option<(Speed, Speed)>,
}

pub fn run(res: &Path, args: &[&str], planning: Option<Planning>) -> io::Result<ExitCode> {
    let Some(o) = parse(args, planning) else {
        eprintln!(
            "usage: forge bench [--set A|B|C|D|all (or letters, such as AB)] [--games N] [--seed S] [--sprt] [--dir bench]"
        );
        return Ok(ExitCode::from(2));
    };
    let library = Library::load(res)?;
    let wants = |c: char| o.sets == "all" || o.sets.contains(c);
    let clock = Instant::now();
    let mut r = Results::default();
    let mut decks_two = Vec::new();
    if wants('A') {
        decks_two = load(&library, &o.dir, "decks-two.txt")?;
    }
    println!("forge bench: candidate forge-ai against the accepted forge-ai-base, planning {:?}", o.planning);
    let c = crate::aivs::PLAYOUTS.get().copied().unwrap_or_default();
    if c.on {
        println!("  play-outs {c:?}");
    } else {
        println!("  play-outs off");
    }
    println!("  a game is ended after {} s", too_long().as_secs());

    if wants('A') {
        let seed = seed_of(&o.dir, 'A', o.seed)?;
        let cap = o.games.unwrap_or(if o.sprt { GAMES_SPRT } else { GAMES_A });
        let began = Instant::now();
        let mut found = Found::default();
        let mut records: Vec<(usize, usize, Option<f64>)> = Vec::new();
        let mut sprt = o.sprt.then_some(Sprt::Undecided);
        let mut done = 0;
        while done < cap {
            let to = (done + chunk()).min(cap);
            for rec in par(done..to, |g| game_a(&library, &decks_two, g, seed, o.planning)) {
                records.push((rec.own, rec.other, rec.score.as_ref().ok().copied()));
                found.take(rec, 0.5);
            }
            done = to;
            eprintln!(
                "A: {done} of {cap} games, {:.1}% so far, {:.0} s",
                100.0 * found.total.mean(),
                began.elapsed().as_secs_f64()
            );
            if sprt.is_some() {
                let (_, state) = sprt_state(&found.total);
                sprt = Some(state);
                if state != Sprt::Undecided {
                    break;
                }
            }
        }
        print_a(&decks_two, &found, &records, done, began.elapsed(), sprt);
        r.a = Some((found, done, sprt));
    }

    if wants('B') {
        let decks = load(&library, &o.dir, "decks-commander.txt")?;
        if decks.len() != 4 {
            return Err(io::Error::other("set B needs 4 decks in decks-commander.txt"));
        }
        let seed = seed_of(&o.dir, 'B', o.seed)?;
        let cap = if wants('A') { GAMES_B } else { o.games.unwrap_or(GAMES_B) };
        let began = Instant::now();
        let mut found = Found::default();
        let mut done = 0;
        while done < cap {
            let to = (done + chunk()).min(cap);
            for rec in par(done..to, |g| game_b(&library, &decks, g, seed, o.planning)) {
                found.take(rec, 0.25);
            }
            done = to;
            eprintln!(
                "B: {done} of {cap} games, {:.1}% so far, {:.0} s",
                100.0 * found.total.mean(),
                began.elapsed().as_secs_f64()
            );
        }
        println!(
            "\nSet B: four players, Commander, the candidate in one seat and the accepted AI in three; {done} games, {:.0} s",
            began.elapsed().as_secs_f64()
        );
        println!(
            "  candidate wins {} of {} decided (par is 25%), share counting draws as 1/4: {}",
            found.total.won,
            found.total.n,
            found.total.show()
        );
        println!("  too slow {}, broke {}", found.slow, found.broke);
        found.messages.iter().for_each(|m| println!("  {m}"));
        r.b = Some(found);
    }

    if wants('A') || wants('B') {
        crate::aivs::print_combat_plans();
    }

    if wants('C') {
        let began = Instant::now();
        let result = known_mistakes(&o.dir);
        println!("\nSet C: scripted positions of crates/forge-ai/tests, {:.0} s", began.elapsed().as_secs_f64());
        match &result {
            Ok((n, failed)) => {
                println!("  {} of {n} pass", n - failed.len());
                failed.iter().for_each(|f| println!("  FAILED {f}"));
            }
            Err(why) => println!("  not run: {why}"),
        }
        r.c = Some(result);
    }

    if wants('D') {
        println!("\nSet D: speed");
        let had_a = r.a.as_ref().map(|(f, ..)| f);
        let had_b = r.b.as_ref();
        let (mut cand, mut base) = (Vec::new(), Vec::new());
        let (mut cand_combat, mut base_combat) = (Vec::new(), Vec::new());
        for f in had_a.into_iter().chain(had_b) {
            cand.extend_from_slice(&f.candidate);
            base.extend_from_slice(&f.base);
            cand_combat.extend_from_slice(&f.candidate_combat);
            base_combat.extend_from_slice(&f.base_combat);
        }
        if cand.is_empty() {
            println!("  (no decisions from A or B in this run)");
        } else {
            for (what, f) in [("A", had_a), ("B", had_b)] {
                if let Some(f) = f {
                    println!("  {what}: {}", speed_line(&f.candidate, &f.base));
                }
            }
        }
        crowded(&library, &mut r);
        println!("  all: {}", speed_line(&cand, &base));
        r.speed = Some((speed(&cand), speed(&base)));
        if !cand_combat.is_empty() {
            let (c, b) = (speed(&cand_combat), speed(&base_combat));
            let one = |s: Speed| {
                format!(
                    "median {:.3}, 95% {:.2}, longest {:.1}, mean {:.3} ms over {}",
                    s.median, s.p95, s.longest, s.mean, s.n
                )
            };
            println!(
                "  attacks and blocks (every question that offered a choice): candidate {}; accepted {}",
                one(c),
                one(b)
            );
            r.combat_speed = Some((c, b));
        }
    }

    verdict(&o, &r, clock.elapsed());
    Ok(ExitCode::SUCCESS)
}

fn print_a(
    decks: &[Loaded],
    found: &Found,
    records: &[(usize, usize, Option<f64>)],
    games: usize,
    took: Duration,
    sprt: Option<Sprt>,
) {
    println!("\nSet A: two players, {} decks, {games} games, {:.0} s", decks.len(), took.as_secs_f64());
    let t = &found.total;
    println!(
        "  candidate score {} (won {}, drew {}, lost {}), about {:+.0} Elo; too slow {}, broke {}",
        t.show(),
        t.won,
        t.drawn,
        t.lost,
        elo(t.mean().clamp(0.001, 0.999)),
        found.slow,
        found.broke
    );
    found.messages.iter().for_each(|m| println!("  {m}"));
    let kinds = ["aggro", "midrange", "control", "combo"];
    let kind = |d: usize| decks[d].tag.as_str();
    println!("  by the archetype of the candidate's deck (rows) against the accepted AI's (columns):");
    print!("  {:<10}", "");
    for k in kinds {
        print!("{k:>10}");
    }
    println!("{:>26}", "all (95% range)");
    for row in kinds {
        print!("  {row:<10}");
        let mut all = Tally::default();
        for col in kinds {
            let mut cell = Tally::default();
            for (own, other, score) in records {
                if let Some(x) = score
                    && kind(*own) == row
                    && kind(*other) == col
                {
                    cell.add(*x);
                    all.add(*x);
                }
            }
            if cell.n == 0 {
                print!("{:>10}", "-");
            } else {
                print!("{:>9.1}%", 100.0 * cell.mean());
            }
        }
        println!("{:>26}", all.show());
    }
    if let Some(state) = sprt {
        let (llr, _) = sprt_state(t);
        println!(
            "  sequential test (H0 {:.0}%, H1 {:.0}%, errors {:.0}%): {state:?} after {games} games, log ratio {llr:.2}",
            100.0 * H0,
            100.0 * H1,
            100.0 * ALPHA_BETA
        );
    }
}

fn percentile(sorted: &[u32], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let i = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len()) - 1;
    f64::from(sorted[i]) / 1000.0
}

#[derive(Clone, Copy, Default)]
struct Speed {
    n: usize,
    median: f64,
    p95: f64,
    longest: f64,
    mean: f64,
}

fn speed(times: &[u32]) -> Speed {
    let mut sorted = times.to_vec();
    sorted.sort_unstable();
    let mean = if times.is_empty() {
        f64::NAN
    } else {
        times.iter().map(|t| f64::from(*t)).sum::<f64>() / times.len() as f64 / 1000.0
    };
    Speed {
        n: times.len(),
        median: percentile(&sorted, 0.5),
        p95: percentile(&sorted, 0.95),
        longest: percentile(&sorted, 1.0),
        mean,
    }
}

fn speed_line(candidate: &[u32], base: &[u32]) -> String {
    let (c, b) = (speed(candidate), speed(base));
    let one = |s: Speed| {
        format!(
            "median {:.3}, 95% {:.2}, longest {:.1}, mean {:.3} ms over {}",
            s.median, s.p95, s.longest, s.mean, s.n
        )
    };
    // the ones that looked at copies (or played out) are the slow ones
    let slow = |t: &[u32]| speed(&t.iter().copied().filter(|t| *t >= 1000).collect::<Vec<_>>());
    let (cs, bs) = (slow(candidate), slow(base));
    format!(
        "decisions with something to do: candidate {}; accepted {}\n      of those over 1 ms: candidate {}; accepted {}",
        one(c),
        one(b),
        one(cs),
        one(bs)
    )
}

/// Plays one turn on tables of 50, 200 and 500 for each player, for both AIs, and prints how long the worst decision took.
fn crowded(library: &Library, r: &mut Results) {
    let jobs: Vec<(Side, &str, usize)> = [Side::Candidate, Side::Base]
        .into_iter()
        .flat_map(|s| CROWDS.into_iter().flat_map(move |k| CROWD_SIZES.into_iter().map(move |n| (s, k, n))))
        .collect();
    let results = par(0..jobs.len(), |i| {
        let (side, kind, n) = jobs[i];
        let log: Rc<RefCell<Log>> = Rc::default();
        let began = Instant::now();
        let play = || -> Result<(), String> {
            let mut game = crowd::table(library, kind, n, false)?;
            let start = Instant::now();
            let mut agents: Vec<Box<dyn Agent>> = (0..2)
                .map(|p| {
                    Box::new(Timer { inner: make(side, 77 + p, Planning::Off), start, log: Rc::clone(&log) })
                        as Box<dyn Agent>
                })
                .collect();
            game.resume(&mut agents, 1).map(|_| ()).map_err(|e| format!("{e:?}"))
        };
        let outcome = match catch_unwind(AssertUnwindSafe(play)) {
            Err(why) if why.is::<TooSlow>() => Err(format!("not over after {} s", too_long().as_secs())),
            Err(_) => Err("panicked".to_owned()),
            Ok(result) => result,
        };
        let longest = log.borrow().longest.as_secs_f64() * 1000.0;
        (outcome, longest, began.elapsed().as_secs_f64())
    });
    println!("  crowded tables, one turn, the longest single decision in ms (limit {CROWDED_MS:.0}), whole turn in s:");
    println!("  {:<16}{:>6}  {:>22}  {:>22}", "each player has", "of it", "candidate", "accepted");
    let (mut worst, mut broke) = (0.0f64, 0);
    for (k, kind) in CROWDS.iter().enumerate() {
        for (m, n) in CROWD_SIZES.iter().enumerate() {
            let cell = |side: usize| {
                let (outcome, longest, total) =
                    &results[side * CROWDS.len() * CROWD_SIZES.len() + k * CROWD_SIZES.len() + m];
                match outcome {
                    Ok(()) => (format!("{longest:>9.1} ms {total:>7.1} s"), *longest, 0),
                    Err(why) => (format!("{why:.22}"), f64::INFINITY, 1),
                }
            };
            let (c, b) = (cell(0), cell(1));
            println!("  {kind:<16}{n:>6}  {:>22}  {:>22}", c.0, b.0);
            if c.2 == 1 {
                broke += 1;
            }
            worst = worst.max(c.1);
        }
    }
    r.crowded_worst = Some(worst);
    r.crowded_broke = broke;
}

/// Runs the tests of `forge-ai`, and tells which of them failed.
fn known_mistakes(dir: &Path) -> Result<(usize, Vec<String>), String> {
    if !Path::new("Cargo.toml").exists() {
        return Err("run `forge bench` in the folder of the repository, where `cargo test` can be run".into());
    }
    let out = Command::new("cargo")
        .args(["test", "--release", "-p", "forge-ai"])
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let (mut ran, mut failed) = (0, Vec::new());
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("test ")
            && let Some((name, result)) = rest.rsplit_once(" ... ")
        {
            match result.trim() {
                "ok" => ran += 1,
                "FAILED" => {
                    ran += 1;
                    failed.push(name.to_owned());
                }
                _ => {}
            }
        }
    }
    if ran == 0 {
        return Err(format!("cargo test ran no tests: {}", text.lines().rev().take(5).collect::<Vec<_>>().join(" | ")));
    }
    if !out.status.success() && failed.is_empty() {
        failed.push("cargo test failed (it did not compile?)".to_owned());
    }
    // the tests that guard what docs/AI_BUGS.md lists must be among those that ran
    let known = list(&dir.join("known-mistakes.txt")).map_err(|e| e.to_string())?;
    let missing: Vec<_> = known
        .iter()
        .filter(|c| !text.lines().any(|l| l.starts_with("test ") && l.contains(&format!("{} ... ", c[0]))))
        .map(|c| format!("{} (listed in known-mistakes.txt, but not run)", c[0]))
        .collect();
    failed.extend(missing);
    Ok((ran, failed))
}

fn verdict(o: &Options, r: &Results, took: Duration) {
    let mut why_not: Vec<String> = Vec::new();
    let mut unclear = false;
    let mut kept_so_far = true;
    let mut rows: Vec<[String; 4]> = Vec::new();
    let mark = |ok: bool| if ok { "ok" } else { "FAIL" }.to_owned();

    if let Some((f, games, sprt)) = &r.a {
        let t = &f.total;
        let clear = t.lo() > 0.5 || *sprt == Some(Sprt::Better);
        let worse = t.hi() < 0.5;
        rows.push(["A  two players".into(), t.show(), "above 50%, whole range".into(), mark(clear && !worse)]);
        rows.push([
            "A  broken or too slow".into(),
            format!("{}", f.broke + f.slow),
            "0".into(),
            mark(f.broke + f.slow == 0),
        ]);
        if f.broke + f.slow > 0 {
            why_not.push("games broke or were too slow in A".into());
        }
        if worse {
            why_not.push(format!("A: the candidate is weaker ({})", t.show()));
        } else if !clear {
            unclear = true;
            kept_so_far = false;
            if *games >= GAMES_A * 3 {
                why_not.push(format!("A: still unclear after {games} games ({}); a change that is only a fix or a speedup may be kept by hand if the score is at least 48%", t.show()));
            }
        }
    }
    if let Some(f) = &r.b {
        let t = &f.total;
        let dropped = t.hi() < 0.25;
        rows.push(["B  Commander".into(), t.show(), "not below 25%".into(), mark(!dropped)]);
        rows.push([
            "B  broken or too slow".into(),
            format!("{}", f.broke + f.slow),
            "0".into(),
            mark(f.broke + f.slow == 0),
        ]);
        if f.broke + f.slow > 0 {
            why_not.push("games broke or were too slow in B".into());
        }
        if dropped {
            why_not.push(format!("B: the candidate dropped below par ({})", t.show()));
        }
    }
    match &r.c {
        Some(Ok((n, failed))) => {
            rows.push([
                "C  scripted positions".into(),
                format!("{} of {n}", n - failed.len()),
                "all".into(),
                mark(failed.is_empty()),
            ]);
            if !failed.is_empty() {
                why_not.push(format!("C: {} failed", failed.len()));
            }
        }
        Some(Err(why)) => {
            rows.push(["C  scripted positions".into(), "not run".into(), "all".into(), "FAIL".into()]);
            why_not.push(format!("C not run: {why}"));
        }
        None => {}
    }
    if let Some((c, b)) = r.speed {
        let slower = if b.mean > 0.0 { c.mean / b.mean } else { 1.0 };
        let stronger = r.a.as_ref().is_some_and(|(f, ..)| f.total.lo() > 0.5);
        rows.push([
            "D  median decision".into(),
            format!("{:.3} ms", c.median),
            format!("{MEDIAN_MS} ms"),
            mark(c.n == 0 || c.median <= MEDIAN_MS),
        ]);
        rows.push([
            "D  95th percentile".into(),
            format!("{:.2} ms", c.p95),
            format!("{P95_MS} ms"),
            mark(c.n == 0 || c.p95 <= P95_MS),
        ]);
        rows.push([
            "D  slowest decision".into(),
            format!("{:.1} ms", c.longest),
            format!("{LONGEST_MS} ms"),
            mark(c.n == 0 || c.longest <= LONGEST_MS),
        ]);
        rows.push([
            "D  against accepted".into(),
            format!("{:.2}x the mean", slower),
            format!("{SLOWER:.2}x, or stronger"),
            mark(slower <= SLOWER || stronger),
        ]);
        for (limit, ok, what) in [
            (MEDIAN_MS, c.n == 0 || c.median <= MEDIAN_MS, "median decision"),
            (P95_MS, c.n == 0 || c.p95 <= P95_MS, "95th percentile"),
            (LONGEST_MS, c.n == 0 || c.longest <= LONGEST_MS, "slowest decision"),
        ] {
            if !ok {
                why_not.push(format!("D: {what} over {limit} ms"));
            }
        }
        if slower > SLOWER && !stronger {
            why_not.push(format!(
                "D: {:.0}% slower than the accepted AI and not clearly stronger",
                100.0 * (slower - 1.0)
            ));
        }
    }
    if let Some((c, _)) = r.combat_speed {
        rows.push([
            "D  attacks and blocks".into(),
            format!("95% {:.2} ms, longest {:.1} ms", c.p95, c.longest),
            format!("{P95_MS} ms, {LONGEST_MS} ms"),
            mark(c.p95 <= P95_MS && c.longest <= LONGEST_MS),
        ]);
        if c.p95 > P95_MS || c.longest > LONGEST_MS {
            why_not.push(format!(
                "D: attacks and blocks: 95th percentile {:.0} ms, slowest {:.0} ms (limits {P95_MS}, {LONGEST_MS})",
                c.p95, c.longest
            ));
        }
    }
    if let Some(worst) = r.crowded_worst {
        rows.push([
            "D  crowded tables".into(),
            format!("{worst:.0} ms"),
            format!("{CROWDED_MS:.0} ms"),
            mark(worst <= CROWDED_MS && r.crowded_broke == 0),
        ]);
        if worst > CROWDED_MS || r.crowded_broke > 0 {
            why_not.push(format!(
                "D: a crowded table took {worst:.0} ms for one decision, or did not finish ({})",
                r.crowded_broke
            ));
        }
    }

    println!("\n{:<24} {:<26} limit", "check", "result");
    for [a, b, c, d] in rows {
        println!("{a:<24} {b:<26} {c:<26} {d}");
    }
    let complete = o.sets == "all" || o.sets.len() == 4;
    let line = if !why_not.is_empty() {
        format!("REJECTED: {}", why_not.join("; "))
    } else if unclear {
        "UNCLEAR (run 4,000 more): A is not clearly above 50%; run `forge bench --set A --games 6000`".to_owned()
    } else if kept_so_far {
        "KEPT".to_owned()
    } else {
        "UNCLEAR".to_owned()
    };
    println!(
        "\nVERDICT: {line}{}",
        if complete { String::new() } else { format!(" (only sets {} were run: not a verdict for a change)", o.sets) }
    );
    println!("bench took {:.0} s", took.as_secs_f64());
}
