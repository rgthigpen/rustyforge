//! `rf puzzles [--java DIR] [NAME]`: sets up every puzzle of Forge and says which cannot be, and with `--java` which
//! differ from how Forge sets them up (`tools/lockstep/Puzzles.java` writes those).
//! With a name, only that one, and what it looks like.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rf_engine::library::Library;
use rf_engine::position::{Puzzle, Quiet, describe};
use rf_engine::{Agent, Game};

pub fn run(res: &Path, java: Option<&str>, name: Option<&str>) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(res.join("puzzle"))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "pzl"))
        .collect();
    files.sort();
    let stem = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    files.retain(|p| name.is_none_or(|n| stem(p) == n));
    let (mut read, mut set_up, mut same) = (0, 0, 0);
    for path in &files {
        let id = stem(path);
        let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
        let puzzle = match Puzzle::parse(&text) {
            Ok(puzzle) => puzzle,
            Err(why) => {
                println!("{id}: not read: {why}");
                continue;
            }
        };
        read += 1;
        let state = match catch_unwind(AssertUnwindSafe(|| set(&library, &puzzle))) {
            Ok(Ok(state)) => state,
            Ok(Err(why)) => {
                println!("{id}: not set up: {why}");
                continue;
            }
            Err(panic) => {
                let why = panic.downcast_ref::<String>().map(String::as_str);
                let why = why.or_else(|| panic.downcast_ref::<&str>().copied()).unwrap_or("?");
                println!("{id}: panic: {why}");
                continue;
            }
        };
        set_up += 1;
        if name.is_some() {
            println!("{state}");
        }
        let Some(java) = java else { continue };
        match std::fs::read_to_string(Path::new(java).join(format!("{id}.txt"))) {
            // a library that was shuffled while setting up is in no order that could be compared
            Ok(theirs) => match difference(&shuffled(&text, &theirs), &shuffled(&text, &state)) {
                None => same += 1,
                Some(difference) => println!("{id}: differs from Java:\n{difference}"),
            },
            Err(e) => println!("{id}: nothing from Java: {e}"),
        }
    }
    let compared = if java.is_some() { format!(", {same} as Java has them") } else { String::new() };
    println!("{} puzzles: {read} read, {set_up} set up{compared}", files.len());
    let all = set_up == files.len() && (java.is_none() || same == files.len());
    Ok(if all { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The position as [`describe`] tells it.
fn set(library: &Library, puzzle: &Puzzle) -> Result<String, String> {
    let players = ["p0", "p1"].map(|name| (name.to_owned(), Vec::new()));
    let mut game = Game::new(library.clone(), players.to_vec(), 1, false);
    let opening = puzzle.set_up(&mut game)?;
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Quiet), Box::new(Quiet)];
    puzzle.finish(&mut game, &mut agents, &opening).map_err(|e| format!("the game stopped: {e:?}"))?;
    game.check()?;
    Ok(describe(&game))
}

/// With the libraries of a position that shuffles them put in the order of their names.
fn shuffled(puzzle: &str, state: &str) -> String {
    if !puzzle.contains("Shuffle") {
        return state.to_owned();
    }
    let line = |line: &str| match line.strip_prefix("library ").and_then(|l| l.split_once(' ')) {
        Some((player, cards)) => {
            let mut cards: Vec<_> = cards.split('|').collect();
            cards.sort_unstable();
            format!("library {player} {}", cards.join("|"))
        }
        None => line.to_owned(),
    };
    state.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// The lines that only Java has (`-`) and only this has (`+`).
fn difference(java: &str, ours: &str) -> Option<String> {
    let mut left: Vec<&str> = java.lines().collect();
    let mut extra = Vec::new();
    for line in ours.lines() {
        match left.iter().position(|l| *l == line) {
            Some(at) => {
                left.remove(at);
            }
            None => extra.push(line),
        }
    }
    if left.is_empty() && extra.is_empty() {
        return None;
    }
    let short = |mark: char, l: &str| format!("  {mark} {}", l.chars().take(400).collect::<String>());
    let lines = left.iter().map(|l| short('-', l)).chain(extra.iter().map(|l| short('+', l)));
    Some(lines.collect::<Vec<_>>().join("\n"))
}
