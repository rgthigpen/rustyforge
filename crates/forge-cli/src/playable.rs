//! How many cards the engine can play, and what the others are waiting for.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;

use forge_engine::Library;

pub fn print(library: &Library, verbose: bool) {
    let entries = &library.cards.entries;
    let mut playable = 0;
    // what each reason blocks: alone, and at all
    let mut blocked: HashMap<String, (usize, usize)> = HashMap::new();
    for entry in entries {
        match library.rules(entry) {
            Ok(_) => playable += 1,
            Err(missing) => {
                let reasons: BTreeSet<_> = missing.into_iter().collect();
                let alone = usize::from(reasons.len() == 1);
                for r in reasons {
                    let n = blocked.entry(r).or_default();
                    *n = (n.0 + alone, n.1 + 1);
                }
            }
        }
    }
    let percent = 100.0 * playable as f64 / entries.len() as f64;
    println!("{playable} of {} cards can be played ({percent:.1}%)", entries.len());
    let mut reasons: Vec<_> = blocked.into_iter().collect();
    reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("\n{} things to build. Cards waiting for only this, and for this among others:", reasons.len());
    for (reason, (alone, total)) in reasons.iter().take(if verbose { usize::MAX } else { 40 }) {
        println!("  {alone:>5} {total:>6}  {reason}");
    }
}

pub fn names(library: &Library) {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for entry in &library.cards.entries {
        if let Ok(rules) = library.rules(entry)
            && writeln!(out, "{}", rules.name).is_err()
        {
            return;
        }
    }
}

/// Cards missing anything that starts with `reason`, those missing the least first.
pub fn waiting(library: &Library, reason: &str) {
    let mut found = Vec::new();
    for entry in &library.cards.entries {
        if let Err(missing) = library.rules(entry) {
            let reasons: BTreeSet<_> = missing.into_iter().collect();
            if reasons.iter().any(|r| r.starts_with(reason)) {
                let name = entry.card.face(0).map_or("?", |f| f.name.as_str());
                found.push((reasons.len(), name, reasons.into_iter().collect::<Vec<_>>().join("; ")));
            }
        }
    }
    found.sort();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for (_, name, reasons) in found {
        if writeln!(out, "{name}: {reasons}").is_err() {
            return;
        }
    }
}
