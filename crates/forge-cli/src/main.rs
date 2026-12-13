//! Command-line tools for the card scripts.

mod coverage;
mod dump;
mod games;
mod lockstep;
mod playable;
mod terminal;

use std::collections::BTreeMap;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use forge_cards::ability::SVar;
use forge_cards::db::CardDb;
use forge_cards::script::Code;
use forge_engine::Library;

const USAGE: &str = "\
Usage: forge [--res DIR] COMMAND

  play DECK DECK [SEED]     play the first deck yourself against the second
  sim DECK DECK [N] [SEED]  let two automatic players play N games (default 100)
  stress [N] [SEED]         play N games with random decks of every playable card

  check [-v]      load every card and token script and count problems (-v lists them)
  show NAME       print one card as the engine sees it
  coverage [-v]   count the building blocks cards need (-v lists them all)
  playable [-v]   count the cards the engine can play and what the others need
  playable --names          list the cards the engine can play
  playable --for REASON     list the cards that wait for something, and what else they need
  decks DIR N [SEED [KNOWN]]  write random decks for N games. KNOWN is an older list of names:
                            half of each deck is then cards that were not on it
  lockstep DIR [KNOWN] [-v] replay games recorded from Java and compare every state. With KNOWN, also
                            says how many of the cards that are not on that list were used
  exercised [--used|--random|--only-ai|--unused] DIR...
                            count the playable cards used in recorded games that match: by a player who
                            chooses at random, only by Forge's AI, or not at all. Or list one of these.
                            All but --unused can serve as KNOWN above
  dump            write every parsed value as text, for tools/parity.sh

DIR is Forge's `res` folder. Default: $FORGE_RES, or ../forge/forge-gui/res";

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
    let verbose = args.iter().any(|a| a == "-v");
    args.retain(|a| a != "-v");
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let result = match args[..] {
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
        ["play", a, b, ref rest @ ..] if rest.len() <= 1 => games::play(&res, a, b, number(rest, 0, None)),
        ["sim", a, b, ref rest @ ..] if rest.len() <= 2 => {
            games::simulate(&res, a, b, number(rest, 0, Some(100)), number(rest, 1, Some(1)))
        }
        ["stress", ref rest @ ..] if rest.len() <= 2 => {
            games::stress(&res, number(rest, 0, Some(1000)), number(rest, 1, Some(1)), verbose)
        }
        ["decks", dir, n, ref rest @ ..] if rest.len() <= 2 => {
            games::write_decks(&res, dir, number(&[n], 0, None), number(rest, 0, Some(1)), rest.get(1).copied())
        }
        ["lockstep", dir, ref rest @ ..] if rest.len() <= 1 => lockstep::run(&res, dir, rest.first().copied(), verbose),
        ["exercised", what @ ("--used" | "--unused" | "--random" | "--only-ai"), ref dirs @ ..] if !dirs.is_empty() => {
            lockstep::exercised(&res, Some(what), dirs)
        }
        ["exercised", ref dirs @ ..] if !dirs.is_empty() => lockstep::exercised(&res, None, dirs),
        ["dump"] => dump_all(&res),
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
        dump::write(folder, &CardDb::load(res, folder)?, &mut out)?;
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
