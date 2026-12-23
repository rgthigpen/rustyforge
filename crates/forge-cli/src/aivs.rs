//! `forge ai-vs`: the AI of `forge-ai` against the simple player, on random decks.

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::{Duration, Instant};

use forge_ai::{Ai, Metrics};
use forge_engine::agents::Simple;
use forge_engine::rng::JavaRandom;
use forge_engine::{Agent, Library, Outcome, Stop};

use crate::format::{Cards, Format};
use crate::games::{Pool, Timed, TooSlow, companions, new_game, playable, too_long};

/// How a game of the AI ended.
enum Ended {
    Won,
    Lost,
    Draw,
    Slow,
    Broke(String),
}

/// The play-outs of the AI, as asked for on the command line, for `ai-vs` and `bench`. Unset: the AI's own default.
pub static PLAYOUTS: std::sync::OnceLock<forge_ai::playout::Config> = std::sync::OnceLock::new();

/// Whether the accepted AI plays without play-outs while the candidate keeps its own (`--base-no-playouts`).
pub static BASE_NO_PLAYOUTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Takes `[--no-playouts] [--base-no-playouts] [--no-combat-playouts] [--horizon K] [--budget MS] [--cap N] [--options N] [--alloc equal|ucb]
/// [--combat-options N] [--combat-edge X]` out of `args`
/// (`--playouts` is still accepted and turns them on). Play-outs are on by default, as the AI has them.
/// `Err` if one is wrong. With `--no-playouts` the others do nothing.
pub fn take_playouts(args: &mut Vec<String>) -> Result<(), String> {
    let mut cfg = forge_ai::playout::Config::default();
    let number = |name: &str, args: &mut Vec<String>| -> Result<Option<u64>, String> {
        let Some(i) = args.iter().position(|a| a == name) else { return Ok(None) };
        let v = args.get(i + 1).and_then(|v| v.parse().ok()).ok_or_else(|| format!("{name} needs a number"))?;
        args.drain(i..=i + 1);
        Ok(Some(v))
    };
    if let Some(k) = number("--horizon", args)? {
        cfg.horizon = u32::try_from(k).map_err(|e| e.to_string())?;
    }
    if let Some(ms) = number("--budget", args)? {
        cfg.budget = Duration::from_millis(ms);
    }
    if let Some(n) = number("--cap", args)? {
        cfg.cap = n as usize;
    }
    if let Some(n) = number("--options", args)? {
        cfg.options = (n as usize).max(2);
    }
    if let Some(n) = number("--combat-options", args)? {
        cfg.combat_options = (n as usize).max(2);
    }
    if let Some(i) = args.iter().position(|a| a == "--combat-edge") {
        cfg.combat_edge = args.get(i + 1).and_then(|v| v.parse().ok()).ok_or("--combat-edge needs a number")?;
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|a| a == "--no-combat-playouts") {
        args.remove(i);
        cfg.combat = false;
    }
    if let Some(i) = args.iter().position(|a| a == "--alloc") {
        cfg.alloc = match args.get(i + 1).map(String::as_str) {
            Some("equal") => forge_ai::playout::Alloc::Equal,
            Some("ucb") => forge_ai::playout::Alloc::Ucb,
            _ => return Err("--alloc needs equal or ucb".into()),
        };
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|a| a == "--playouts") {
        args.remove(i);
        cfg.on = true;
    }
    if let Some(i) = args.iter().position(|a| a == "--no-playouts") {
        args.remove(i);
        cfg.on = false;
    }
    if let Some(i) = args.iter().position(|a| a == "--base-no-playouts") {
        args.remove(i);
        BASE_NO_PLAYOUTS.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // the choices are kept even when off, so that a mistake in a flag is not silently dropped
    let _ = PLAYOUTS.set(cfg);
    Ok(())
}

/// Says how often each plan for an attack or for blocks was played out and how often it won (see `forge_ai::COMBAT_PLANS`).
pub fn print_combat_plans() {
    let plans = forge_ai::COMBAT_PLANS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if plans.is_empty() {
        return;
    }
    println!("plans for attacks and blocks that were played out (among the options, chosen):");
    let usual = plans.get("default").map_or(0, |(offered, _)| *offered);
    for (name, (offered, won)) in plans.iter() {
        println!(
            "  {name:<16} {offered:>7} {won:>7}  ({:.1}% of the {usual} searches)",
            100.0 * *won as f64 / usual.max(1) as f64
        );
    }
}

/// How the candidate AI values positions, as asked for on the command line (`--eval`).
pub static EVAL: std::sync::OnceLock<forge_ai::eval::Eval> = std::sync::OnceLock::new();

/// The candidate AI with what the command line asked for.
pub fn candidate(seed: i64) -> Ai {
    let mut ai = Ai::new(seed);
    if let Some(c) = PLAYOUTS.get() {
        ai.playouts = *c;
    }
    match EVAL.get() {
        Some(e) => ai.valuing(*e),
        None => ai,
    }
}

/// Takes `--eval life|forge` and `--rate NAME=VALUE` (any number of them) out of `args`. `Err` if one is wrong.
pub fn take_eval(args: &mut Vec<String>) -> Result<(), String> {
    use forge_ai::eval::Eval;
    let mut rates = forge_ai::life::Rates::default();
    while let Some(i) = args.iter().position(|a| a == "--rate") {
        let v = args.get(i + 1).cloned().ok_or("--rate needs NAME=VALUE")?;
        let (k, n) = v.split_once('=').ok_or("--rate needs NAME=VALUE")?;
        rates.set(k, n.parse().map_err(|_| format!("{n} is not a number"))?)?;
        args.drain(i..=i + 1);
    }
    let mut eval = match Eval::default() {
        Eval::Life(_) => Eval::Life(rates),
        other => other,
    };
    if let Some(i) = args.iter().position(|a| a == "--eval") {
        eval = match args.get(i + 1).map(String::as_str) {
            Some("life") => Eval::Life(rates),
            Some("forge") => Eval::Forge,
            _ => return Err("--eval needs life or forge".into()),
        };
        args.drain(i..=i + 1);
    }
    let _ = EVAL.set(eval);
    Ok(())
}

/// Takes `--log-decisions DIR [--sample N]` out of `args`: the AI writes every Nth decision and every suspicious one to
/// `DIR/decisions.txt` (see `forge_ai::decisions`). `Err` if one is wrong.
pub fn take_log(args: &mut Vec<String>) -> Result<(), String> {
    let mut every = 20;
    if let Some(i) = args.iter().position(|a| a == "--sample") {
        every = args.get(i + 1).and_then(|v| v.parse().ok()).ok_or("--sample needs a number")?;
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|a| a == "--log-decisions") {
        let dir = args.get(i + 1).cloned().ok_or("--log-decisions needs a folder")?;
        forge_ai::decisions::enable(Path::new(&dir), every).map_err(|e| format!("{dir}: {e}"))?;
        args.drain(i..=i + 1);
    }
    Ok(())
}

/// What the AI does about planning ahead in `ai-vs`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Planning {
    Off,
    /// In the background, as the app does it; the opponent here is a program, so plans are rarely ready in time.
    On,
    /// The AI waits for a plan when its turn begins, as if the others took their time (the wait is not counted).
    Wait,
}

static ROLL_GAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static AI_ROLLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static OTHER_ROLLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static AI_CHAOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static AI_WALKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TURN_SUM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn one(pool: &Pool, seed: i64, format: Format, planning: Planning) -> (Ended, Metrics) {
    let metrics: Rc<RefCell<Metrics>> = Rc::default();
    let run = || {
        let mut rng = JavaRandom::new(seed);
        let cards: Vec<_> = (0..format.players).map(|_| format.random_cards(pool, None, &mut rng)).collect();
        let named = |(i, c): (usize, &Cards)| (format!("Player {}", i + 1), c.main.clone(), c.sideboard.clone());
        let mut game = new_game(&pool.library, cards.iter().enumerate().map(named).collect(), seed, false);
        for (p, c) in game.player_ids().zip(cards) {
            game.add_commanders(p, c.commanders);
        }
        game.guarded = true;
        // the AI sits in a different place each game, so that going first counts for neither
        let seat = usize::try_from(seed.rem_euclid(format.players as i64)).unwrap_or(0);
        let start = Instant::now();
        let mut agents: Vec<Box<dyn Agent>> = (0..format.players)
            .map(|i| {
                let agent: Box<dyn Agent> = if i == seat {
                    let mut ai = candidate(seed).measured(Rc::clone(&metrics));
                    ai.planning = planning != Planning::Off;
                    ai.wait_for_plan = planning == Planning::Wait;
                    Box::new(ai)
                } else {
                    Box::new(Simple::default())
                };
                Box::new(Timed(agent, start)) as Box<dyn Agent>
            })
            .collect();
        let result = game.play(&mut agents, 200);
        // how the planar die was used, for `--planechase`
        if game.planechase {
            use std::sync::atomic::Ordering::Relaxed;
            ROLL_GAMES.fetch_add(1, Relaxed);
            for (who, side, turn) in &game.planar_log {
                let mine = usize::from(who.0) == seat;
                (if mine { &AI_ROLLS } else { &OTHER_ROLLS }).fetch_add(1, Relaxed);
                if mine && *side == forge_engine::planechase::PlanarDie::Chaos {
                    AI_CHAOS.fetch_add(1, Relaxed);
                }
                if mine && *side == forge_engine::planechase::PlanarDie::Planeswalk {
                    AI_WALKS.fetch_add(1, Relaxed);
                }
                if mine {
                    TURN_SUM.fetch_add(u64::from(*turn), Relaxed);
                }
            }
        }
        (seat, result)
    };
    let ended = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Err(why) if why.is::<TooSlow>() => Ended::Slow,
        Err(_) => Ended::Broke("panicked".to_owned()),
        Ok((seat, Ok(Outcome::Finished(Some(p))))) => {
            if usize::from(p.0) == seat {
                Ended::Won
            } else {
                Ended::Lost
            }
        }
        Ok((_, Ok(_))) => Ended::Draw,
        Ok((_, Err(Stop::IllegalAnswer(m)))) => Ended::Broke(format!("illegal answer to {m}")),
        Ok((_, Err(stop))) => Ended::Broke(format!("{stop:?}")),
    };
    let m = metrics.borrow().clone();
    (ended, m)
}

pub fn run(res: &Path, n: i64, seed: i64, format: Format, planning: Planning) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let (all, basics) = playable(&library);
    let start = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, Into::into) as i64;
    let companions = if format.commander { companions(&library, &all) } else { Vec::new() };
    let pool = &Pool { all, focus: Vec::new(), basics, companions, library: library.clone() };
    let results: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    (t..n)
                        .step_by(threads as usize)
                        .map(|i| (seed + i, one(pool, seed + i, format, planning)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("games report their own panics")).collect()
    });
    let (mut won, mut lost, mut drawn, mut slow, mut bad) = (0, 0, 0, 0, 0);
    let mut all = Metrics::default();
    for (game_seed, (ended, m)) in results {
        match ended {
            Ended::Won => won += 1,
            Ended::Lost => lost += 1,
            Ended::Draw => drawn += 1,
            Ended::Slow => {
                slow += 1;
                println!("seed {game_seed}: too slow, not over after {} s", too_long().as_secs());
            }
            Ended::Broke(why) => {
                bad += 1;
                if bad <= 20 {
                    println!("seed {game_seed}: {why}");
                }
            }
        }
        all.decisions += m.decisions;
        all.searched += m.searched;
        all.sims += m.sims;
        all.total += m.total;
        all.longest = all.longest.max(m.longest);
        all.acted += m.acted;
        all.passed += m.passed;
        all.own += m.own;
        all.own_total += m.own_total;
        all.own_longest = all.own_longest.max(m.own_longest);
        all.planned += m.planned;
        all.weighed += m.weighed;
        all.plan_used += m.plan_used;
        all.plan_missed += m.plan_missed;
        all.waited += m.waited;
        all.plan.made += m.plan.made;
        all.plan.kept += m.plan.kept;
        all.plan.stopped += m.plan.stopped;
        all.plan.rollouts += m.plan.rollouts;
        all.plan.time += m.plan.time;
    }
    let played = won + lost + drawn;
    if format.planechase {
        use std::sync::atomic::Ordering::Relaxed;
        let (games, ai, other) = (ROLL_GAMES.load(Relaxed), AI_ROLLS.load(Relaxed), OTHER_ROLLS.load(Relaxed));
        println!(
            "planar die: {games} games of Planechase; the AI rolled {ai} times ({:.2} a game: {} chaos, {} planeswalk, \
             on average in turn {:.1}), the simple player {other}",
            ai as f64 / games.max(1) as f64,
            AI_CHAOS.load(Relaxed),
            AI_WALKS.load(Relaxed),
            TURN_SUM.load(Relaxed) as f64 / ai.max(1) as f64
        );
    }
    println!("AI against the simple player, {} players, {n} games, seed {seed}, planning {planning:?}", format.players);
    println!("AI won {won}, lost {lost}, draws or too long {drawn}, too slow {slow}, broke {bad}");
    if won + lost > 0 {
        println!("win rate of the games that were decided: {:.1}%", 100.0 * f64::from(won) / f64::from(won + lost));
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "time per decision that looked ahead: average {:.2} ms, longest {:.1} ms ({} of them, {} copies, {:.1} per decision)",
        ms(all.average()),
        ms(all.longest),
        all.searched,
        all.sims,
        all.sims as f64 / all.searched.max(1) as f64
    );
    println!(
        "decisions with something to do: {}, of which it did something in {} and passed after looking in {}",
        all.decisions, all.acted, all.passed
    );
    println!(
        "on its own turn: {} decisions with something to do, average {:.3} ms, longest {:.1} ms; {} taken from a plan without \
         looking, {} weighed against new actions only",
        all.own,
        ms(all.own_total) / all.own.max(1) as f64,
        ms(all.own_longest),
        all.planned,
        all.weighed
    );
    if planning != Planning::Off {
        println!(
            "plans: {} turns began with one, {} without; {} made ({} kept after looking again), {} stopped, {} turns \
             played on copies, {:.1} s on the background thread, {:.1} s waited for (not counted)",
            all.plan_used,
            all.plan_missed,
            all.plan.made,
            all.plan.kept,
            all.plan.stopped,
            all.plan.rollouts,
            all.plan.time.as_secs_f64(),
            all.waited.as_secs_f64()
        );
    }
    print_combat_plans();
    println!("{played} games in {:.1} s", start.elapsed().as_secs_f64());
    Ok(if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
