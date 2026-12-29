//! Command-line tools for the card scripts.

mod aicrowd;
mod aivs;
mod bench;
mod combats;
mod coverage;
mod crowd;
mod dump;
mod format;
mod games;
mod idle;
mod lockstep;
mod offered;
mod pack;
mod playable;
mod puzzles;
mod silent;
mod terminal;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rf_cards::ability::SVar;
use rf_cards::db::CardDb;
use rf_cards::script::Code;
use rf_engine::{Library, seen};

use crate::format::Format;

const USAGE: &str = "\
Usage: rf [--res DIR] COMMAND

  play DECK DECK [SEED]     play the first deck yourself against the second
  sim DECK DECK [N] [SEED]  let two automatic players play N games (default 100)
  stress [N] [SEED]         play N games with random decks of every playable card

  [--mulligan RULE]         for play, sim and ai-vs: london (default), vancouver, paris, original or houston
  ai-vs [N] [SEED]          play N games of the AI against the simple player with random decks
                            (--planning off|on|wait: plan ahead in the background; wait = wait for the plan)
  bench [--set A|B|C|D|all] [--games N] [--seed S] [--sprt]
                            judge the AI of rf-ai against the accepted one (rf-ai-base), see docs/AI_BUGS.md;
                            run it in the repository's folder (it reads bench/ and runs cargo test); planning is off
                            (the AI plays its options out on copies, on by default: [--no-playouts] [--horizon K] [--budget MS]
                            [--cap N] [--options N] [--alloc equal|ucb], see crates/rf-ai/src/playout.rs;
                            attacks and blocks are played out too: [--no-combat-playouts] [--combat-options N] [--combat-edge X]; also for bench,
                            where the candidate and the accepted AI get the same ones, and the game time limit grows
                            with --budget; bench --base-no-playouts: only the candidate plays options out)
                            (--eval life|forge [--rate NAME=VALUE]...: how the candidate values a position, see
                            crates/rf-ai/src/life.rs)
                            (--log-decisions DIR [--sample N]: write every Nth decision and every suspicious one to
                            DIR/decisions.txt, see crates/rf-ai/src/decisions.rs)
  decision-report DIR       count the suspicious decisions in DIR/decisions.txt and show 5 of each
  crowd [CARD|TOKEN]...     how long a turn takes with 50 to 500 of the same for each of two players
  ai-crowd KIND N [rush] [base]  the AI plays a turn on N of KIND for each player, and where its time went
                            (rush: the first player attacks with everything; base: the accepted AI)

  check [-v]      load every card and token script and count problems (-v lists them)
  show NAME       print one card as the engine sees it
  coverage [-v]   count the building blocks cards need (-v lists them all)
  playable [-v]   count the cards the engine can play and what the others need
  playable --names          list the cards the engine can play
  playable --for REASON     list the cards that wait for something, and what else they need
  idle [-v]       list parts of playable cards that are read but make no difference
  silent DIR... [-v]
                  replay recorded games and list abilities of cards that were on the battlefield for many
                  turns in them and never did anything
  offered [CARD|FILE]
                  list playable cards, and abilities of theirs, that nobody is ever offered
  proven DIR... [FILE] [-v]  replay recorded games and list the building blocks of playable cards that did
                            nothing in any of them, nor in the tests run with FORGE_SHOWN=FILE
  decks DIR N [SEED [KNOWN]]  write random decks for N games. KNOWN is an older list of names:
                            half of each deck is then cards that were not on it
  unmoved DIR... [-v]       replay recorded games and list the parts of spells and abilities that ran at least
                            three times in them (-v: once) and never changed anything. A number instead
                            of DIR is for so many games with random decks of every playable card
  lockstep DIR [KNOWN] [-v] replay games recorded from Java and compare every state. With KNOWN, also
                            says how many of the cards that are not on that list were used
  combats FILE... [-v]      compare which attacks and blocks are allowed on boards from tools/combats.sh
  --commander, --players N  for stress and decks: give everybody commanders; how many players there are
  --planechase              for stress and decks: give everybody a planar deck (and decks, with `# planechase` in KNOWN)

  exercised [--used|--random|--only-ai|--unused] DIR...
                            count the playable cards used in recorded games that match: by a player who
                            chooses at random, only by Forge's AI, or not at all. Or list one of these.
                            All but --unused can serve as KNOWN above
  exercised --times N DIR...  list those used in at least N such games. With --led instead of --times N,
                            those that were a commander in one
  fewest FILE DIR...        list the fewest recorded games that still use every card, after those in FILE
  puzzles [--java DIR] [NAME]  set up every puzzle of Forge; with --java compare each with what
                  tools/lockstep/Puzzles.java wrote into DIR
  dump            write every parsed value as text, for tools/parity.sh
  pack OUT        write the folder that ships with the app into OUT (empty or new): the card scripts in
                  two packs (cardsfolder.pack, tokenscripts.pack, which the loader reads in place of the
                  folders) and the rest of DIR that the app reads, as it is

DIR is Forge's `res` folder. Default: $FORGE_RES, or ../forge/forge-gui/res";

/// The building blocks that playable cards have and that had no effect in the games of these folders.
fn proven(res: &Path, folders: &[&str], verbose: bool) -> io::Result<ExitCode> {
    seen::start();
    // a file says what unit tests have shown, see `Position::run`
    let (tests, folders): (Vec<_>, Vec<_>) = folders.iter().partition(|f| Path::new(f).is_file());
    for folder in folders {
        // how far the games agree is said there; what worked up to a difference counts
        let _ = lockstep::run(res, folder, None, false)?;
    }
    let mut seen = seen::all();
    for file in tests {
        seen.extend(std::fs::read_to_string(file)?.lines().map(str::to_owned));
    }
    let library = Library::load(res)?;
    let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut known = 0;
    for rules in library.cards.entries.iter().filter_map(|e| library.rules(e).ok()) {
        let mut blocks = BTreeSet::new();
        seen::blocks(&format!("{rules:?}"), &mut blocks);
        known += blocks.iter().filter(|b| seen.contains(*b)).count();
        for b in blocks.into_iter().filter(|b| !seen.contains(b) && seen::is_noted(b)) {
            missing.entry(b).or_default().push(rules.name.clone());
        }
    }
    println!("\n{known} uses of building blocks were seen to work. Not seen, with the cards that have them:");
    let mut missing: Vec<_> = missing.into_iter().collect();
    missing.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
    for (block, mut cards) in missing {
        let n = cards.len();
        cards.truncate(if verbose { usize::MAX } else { 3 });
        println!("{n:>6}  {block}: {}", cards.join("; "));
    }
    Ok(ExitCode::SUCCESS)
}

/// The parts of spells and abilities that ran in the games of these folders and never changed anything.
fn unmoved(res: &Path, folders: &[&str], format: Format, verbose: bool) -> io::Result<ExitCode> {
    rf_engine::unmoved::start();
    for folder in folders {
        // a number is for so many games like those of `stress`
        let _ = match folder.parse() {
            Ok(n) => games::stress(res, n, 1, format, false)?,
            Err(_) => lockstep::run(res, folder, None, false)?,
        };
    }
    let mut all = rf_engine::unmoved::all();
    // there often is nothing to forget, some parts only show something, and some are only there to have targets or
    // modes, which are parts of their own
    let quiet = ["Nothing", "Charm {", "Act(Cleanup", "Act(Peek", "Act(RevealHand", "Act(Reveal {", "Act(LookAtTop"];
    all.retain(|(_, what, ..)| !quiet.iter().any(|q| what.starts_with(q)));
    let least = if verbose { 1 } else { 3 };
    let mut still: Vec<_> = all.iter().filter(|(_, _, ran, moved)| *moved == 0 && *ran >= least).collect();
    still.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    println!("\n{} of {} parts of spells and abilities never changed anything:", still.len(), all.len());
    for (card, what, ran, _) in still {
        println!("{ran:>7}  {card}: {what}");
    }
    Ok(ExitCode::SUCCESS)
}

const FOLDERS: [&str; 2] = ["cardsfolder", "tokenscripts"];

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut res = std::env::var_os("FORGE_RES").map_or_else(|| PathBuf::from("../forge/forge-gui/res"), PathBuf::from);
    if let Some(i) = args.iter().position(|a| a == "--res") {
        if i + 1 >= args.len() {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        res = PathBuf::from(args.remove(i + 1));
        args.remove(i);
    }
    let mut planning = aivs::Planning::On;
    let mut planning_given = false;
    if let Some(i) = args.iter().position(|a| a == "--planning") {
        planning = match args.get(i + 1).map(String::as_str) {
            Some("off") => aivs::Planning::Off,
            Some("on") => aivs::Planning::On,
            Some("wait") => aivs::Planning::Wait,
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        };
        args.drain(i..=i + 1);
        planning_given = true;
    }
    if let Err(why) = aivs::take_playouts(&mut args) {
        eprintln!("{why}\n{USAGE}");
        return ExitCode::from(2);
    }
    if let Err(why) = aivs::take_eval(&mut args) {
        eprintln!("{why}\n{USAGE}");
        return ExitCode::from(2);
    }
    if let Err(why) = games::take_mulligan(&mut args) {
        eprintln!("{why}\n{USAGE}");
        return ExitCode::from(2);
    }
    if let Err(why) = aivs::take_log(&mut args) {
        eprintln!("{why}\n{USAGE}");
        return ExitCode::from(2);
    }
    let verbose = args.iter().any(|a| a == "-v");
    args.retain(|a| a != "-v");
    let Some(format) = Format::take(&mut args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match args[..] {
        ["decision-report", dir] => match rf_ai::decisions::report(std::path::Path::new(dir), 5) {
            Ok(text) => {
                println!("{text}");
                Ok(ExitCode::SUCCESS)
            }
            Err(e) => Err(e),
        },
        ["check"] => check(&res, verbose),
        ["show", ref name @ ..] if !name.is_empty() => show(&res, &name.join(" ")),
        ["coverage"] => CardDb::load(&res, "cardsfolder").map(|db| {
            coverage::print(&db, verbose);
            ExitCode::SUCCESS
        }),
        ["playable", "--names"] => Library::load(&res).map(|library| {
            playable::names(&library);
            ExitCode::SUCCESS
        }),
        ["playable", "--for", ref reason @ ..] if !reason.is_empty() => Library::load(&res).map(|library| {
            playable::waiting(&library, &reason.join(" "));
            ExitCode::SUCCESS
        }),
        ["playable"] => Library::load(&res).map(|library| {
            playable::print(&library, verbose);
            ExitCode::SUCCESS
        }),
        ["proven", ref folders @ ..] if !folders.is_empty() => proven(&res, folders, verbose),
        ["unmoved", ref folders @ ..] if !folders.is_empty() => unmoved(&res, folders, format, verbose),
        ["idle"] => idle::run(&res, verbose),
        ["silent", ref folders @ ..] if !folders.is_empty() => silent::run(&res, folders, verbose),
        ["combats", ref files @ ..] if !files.is_empty() => combats::run(&res, files, verbose),
        ["offered"] => offered::run(&res, None),
        ["offered", name] => offered::run(&res, Some(name)),
        ["play", a, b, ref rest @ ..] if rest.len() <= 1 => games::play(&res, a, b, number(rest, 0, None)),
        ["sim", a, b, ref rest @ ..] if rest.len() <= 2 => {
            games::simulate(&res, a, b, number(rest, 0, Some(100)), number(rest, 1, Some(1)))
        }
        ["stress", ref rest @ ..] if rest.len() <= 2 => {
            games::stress(&res, number(rest, 0, Some(1000)), number(rest, 1, Some(1)), format, verbose)
        }
        ["ai-vs", ref rest @ ..] if rest.len() <= 2 => {
            aivs::run(&res, number(rest, 0, Some(100)), number(rest, 1, Some(1)), format, planning)
        }
        ["bench", ref rest @ ..] => bench::run(&res, rest, planning_given.then_some(planning)),
        ["crowd", ref kinds @ ..] => crowd::run(&res, kinds),
        ["ai-crowd", kind, n] => aicrowd::run(&res, kind, n.parse().unwrap_or(50), false, false),
        ["ai-crowd", kind, n, "base"] => aicrowd::run(&res, kind, n.parse().unwrap_or(50), false, true),
        ["ai-crowd", kind, n, "rush", "base"] => aicrowd::run(&res, kind, n.parse().unwrap_or(50), true, true),
        ["ai-crowd", kind, n, "rush"] => aicrowd::run(&res, kind, n.parse().unwrap_or(50), true, false),
        ["decks", dir, n, ref rest @ ..] if rest.len() <= 2 => {
            let seed = number(rest, 0, Some(1));
            games::write_decks(&res, dir, (number(&[n], 0, None), seed), rest.get(1).copied(), format)
        }
        ["lockstep", dir, ref rest @ ..] if rest.len() <= 1 => lockstep::run(&res, dir, rest.first().copied(), verbose),
        ["exercised", what @ ("--used" | "--unused" | "--random" | "--only-ai"), ref dirs @ ..] if !dirs.is_empty() => {
            lockstep::exercised(&res, Some(what), dirs)
        }
        ["exercised", "--times", n, ref dirs @ ..] if !dirs.is_empty() => {
            lockstep::often_used(&res, usize::try_from(number(&[n], 0, None)).ok(), dirs)
        }
        ["exercised", "--led", ref dirs @ ..] if !dirs.is_empty() => lockstep::often_used(&res, None, dirs),
        ["fewest", kept, ref dirs @ ..] if !dirs.is_empty() => lockstep::fewest(&res, Path::new(kept), dirs),
        ["exercised", ref dirs @ ..] if !dirs.is_empty() => lockstep::exercised(&res, None, dirs),
        ["dump"] => dump_all(&res),
        ["pack", out] => pack::run(&res, Path::new(out)),
        ["puzzles", ref rest @ ..] => match *rest {
            [] => puzzles::run(&res, None, None),
            [name] => puzzles::run(&res, None, Some(name)),
            ["--java", dir] => puzzles::run(&res, Some(dir), None),
            ["--java", dir, name] => puzzles::run(&res, Some(dir), Some(name)),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    result.unwrap_or_else(|e| {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return ExitCode::SUCCESS;
        }
        eprintln!("{}: {e}", res.display());
        ExitCode::FAILURE
    })
}

/// A number given on the command line, or `default`, or else something new each time.
fn number(args: &[&str], i: usize, default: Option<i64>) -> i64 {
    let clock = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as i64);
    match args.get(i) {
        Some(text) => text.parse().unwrap_or_else(|_| {
            eprintln!("{text:?} is not a number");
            std::process::exit(2);
        }),
        None => default.unwrap_or_else(clock),
    }
}

fn dump_all(res: &Path) -> io::Result<ExitCode> {
    let mut out = BufWriter::new(io::stdout().lock());
    for folder in FOLDERS {
        dump::write(folder, &CardDb::load_as_written(res, folder)?, &mut out)?;
    }
    out.flush()?;
    Ok(ExitCode::SUCCESS)
}

fn check(res: &Path, verbose: bool) -> io::Result<ExitCode> {
    let mut clean = true;
    for folder in FOLDERS {
        let start = Instant::now();
        let db = CardDb::load(res, folder)?;
        let elapsed = start.elapsed();
        let bad = db.entries.iter().filter(|e| !e.problems.is_empty()).count();
        println!(
            "{folder}: {} scripts in {} ms, {} without problems, {bad} with",
            db.entries.len(),
            elapsed.as_millis(),
            db.entries.len() - bad,
        );
        let mut codes: BTreeMap<Code, usize> = BTreeMap::new();
        for entry in &db.entries {
            for p in &entry.problems {
                *codes.entry(p.code).or_default() += 1;
                if verbose {
                    println!("  {}:{}: {:?}: {}", entry.path.display(), p.line, p.code, p.detail);
                }
            }
        }
        for (code, n) in codes {
            println!("  {n:>6} {code:?}");
        }
        clean &= bad == 0;
    }
    for file in rf_cards::db::outdated_corrections(res)? {
        println!("Forge has changed {file}, so its correction no longer fits");
        clean = false;
    }
    Ok(if clean { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn show(res: &Path, name: &str) -> io::Result<ExitCode> {
    let db = CardDb::load(res, "cardsfolder")?;
    let Some(entry) = db.get(name) else {
        eprintln!("No card named {name:?}");
        return Ok(ExitCode::FAILURE);
    };
    println!("{} ({}, {:?})", entry.card.name(), entry.path.display(), entry.card.layout);
    for (_, f) in &entry.card.faces {
        let cost = f.mana_cost.as_ref().map_or_else(String::new, ToString::to_string);
        println!("\n{}  {cost}\n{}", f.name, f.types);
        if let (Some(p), Some(t)) = (&f.power, &f.toughness) {
            println!("{}/{}", p.text, t.text);
        }
        f.keywords.iter().for_each(|k| println!("  keyword {:?} {:?}", k.keyword, k.args));
        f.abilities.iter().for_each(|a| println!("  ability {a:#?}"));
        f.triggers.iter().for_each(|t| println!("  trigger {t:#?}"));
        f.statics.iter().for_each(|s| println!("  static {s:#?}"));
        f.replacements.iter().for_each(|r| println!("  replacement {r:#?}"));
        for (name, svar) in f.svars.iter() {
            match svar {
                SVar::Number(_) | SVar::Expr(_) | SVar::Text(_) => println!("  svar {name} = {svar:?}"),
                _ => println!("  svar {name} = {svar:#?}"),
            }
        }
    }
    for p in &entry.problems {
        println!("problem on line {}: {:?}: {}", p.line, p.code, p.detail);
    }
    Ok(ExitCode::SUCCESS)
}
