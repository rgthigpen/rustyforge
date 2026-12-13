//! Looks for parts of scripts that are read and then make no difference.
//!
//! Every parameter of every playable card is left out once, and so is every line. If the card is still
//! translated to the same thing, then whoever reads that part does nothing with it, and the card counts as
//! playable although it may not do all it says. What is left out on purpose shows up too, so this is a list
//! to go through and not a test.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

use forge_cards::compile::compile;
use forge_cards::db::Entry;
use forge_cards::script::RawCard;
use forge_engine::Library;
use forge_engine::lower::is_cosmetic;

/// What it is about, with how many cards have it and some of them.
type Found = BTreeMap<String, (usize, Vec<String>)>;

pub fn run(res: &Path, verbose: bool) -> io::Result<ExitCode> {
    let count = Library::load(res)?.cards.entries.len();
    let next = AtomicUsize::new(0);
    let work = || -> io::Result<Found> {
        // a library cannot be shared between threads
        let library = Library::load(res)?;
        let mut found = Found::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count {
                return Ok(found);
            }
            let entry = &library.cards.entries[at];
            if library.rules(entry).is_ok() {
                let script = fs::read_to_string(res.join("cardsfolder").join(&entry.path))?;
                look_at(&library, entry, &script, &mut found);
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, Into::into);
    let mut all = Found::new();
    let parts = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let done = jobs.into_iter().map(|j| j.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        done.collect::<io::Result<Vec<_>>>()
    })?;
    for (what, (n, cards)) in parts.into_iter().flatten() {
        let known = all.entry(what).or_default();
        known.0 += n;
        known.1.extend(cards);
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
    for (what, (n, mut cards)) in all {
        cards.sort();
        cards.truncate(if verbose { usize::MAX } else { 3 });
        println!("{n:>6}  {what}: {}", cards.join("; "));
    }
    Ok(ExitCode::SUCCESS)
}

fn look_at(library: &Library, entry: &Entry, script: &str, found: &mut Found) {
    let translated = |text: &str| {
        let (raw, _) = RawCard::parse(text);
        let (card, _) = compile(&raw, &library.cards.types, |_| None);
        let changed = Entry { path: entry.path.clone(), raw, card, problems: Vec::new() };
        library.rules(&changed).ok().map(|rules| format!("{rules:?}"))
    };
    // some take a face from another card
    let Some(whole) = translated(script) else { return };
    let lines: Vec<&str> = script.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let without = |part: Option<&str>| {
            let mut left: Vec<&str> = lines.clone();
            match part {
                Some(rest) => left[i] = rest,
                None => drop(left.remove(i)),
            }
            translated(&left.join("\n")).is_some_and(|now| now == whole)
        };
        let Some((head, body)) = split(line) else { continue };
        let mut note = |what: String, value: &str| {
            // with the value, because leaving out a default makes no difference either
            let value = value.trim();
            let short = value.len() <= 30;
            let known = found.entry(if short { format!("{what} {value}") } else { what }).or_default();
            known.0 += 1;
            if known.1.len() < 40 {
                let name = entry.card.name().to_owned();
                known.1.push(if short { name } else { format!("{name} ({value})") });
            }
        };
        if without(None) {
            // nothing refers to an SVar, or only Forge's AI does
            if !head.starts_with("SVar") {
                note(format!("line {head}"), body);
            }
            continue;
        }
        let parts: Vec<&str> = body.split(" | ").collect();
        let kind = parts[0].trim();
        for (j, part) in parts.iter().enumerate().skip(1) {
            let Some((key, value)) = part.trim().split_once('$') else { continue };
            if is_cosmetic(key) {
                continue;
            }
            let mut left = parts.clone();
            left.remove(j);
            let changed = format!("{head}{}", left.join(" | "));
            if without(Some(&changed)) {
                note(format!("{kind} | {key}$"), value);
            }
        }
    }
}

/// `SVar:Name:` or `A:` and what comes after it, for lines that say what a card does.
fn split(line: &str) -> Option<(&str, &str)> {
    let start = match line.split(':').next()? {
        "SVar" => 2,
        "A" | "S" | "T" | "R" | "K" => 1,
        _ => return None,
    };
    let at = line.match_indices(':').nth(start - 1)?.0 + 1;
    Some(line.split_at(at))
}
