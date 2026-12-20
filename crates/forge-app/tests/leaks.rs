//! Nothing hidden is sent. Robots play whole games over the in-memory link, and a watchdog checks every message to every
//! person against what is true in the game at that moment (`support/watchdog.rs`).

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_app::formats::Kind;
use support::watchdog::Watchdog;
use support::*;

/// Plays `games` games on `threads` threads; the problems found, the counts of what came up, and message sizes.
/// The problems, what came up, messages by kind (how many, how many bytes), and all the bytes.
type Found = (Vec<String>, BTreeMap<&'static str, u64>, BTreeMap<String, (u64, u64)>, u64);

pub fn run(games: usize, threads: usize, offset: usize) -> Found {
    let world = world().expect("cards");
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let found = shared((Vec::new(), BTreeMap::new(), BTreeMap::<String, (u64, u64)>::new(), 0u64));
    let mut hs = Vec::new();
    for _ in 0..threads {
        let (world, next, found) = (Arc::clone(&world), Arc::clone(&next), Arc::clone(&found));
        hs.push(std::thread::spawn(move || {
            loop {
                let g = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if g >= games {
                    break;
                }
                let seed = (offset + g) as i64 + 1;
                // most are duels; every fourth is Commander with four people
                let four = g % 4 == 3;
                let (kind, names): (Kind, Vec<&str>) = if four {
                    (Kind::Commander, vec!["Ann", "Bo", "Cy", "Di"])
                } else {
                    (Kind::Duel, vec!["Ann", "Bo"])
                };
                let dog = Arc::new(Watchdog::new(&world, vec![true; names.len()]));
                let cfg = config(kind, names.len(), &[], 1, Some(dog.clone()));
                let w2 = Arc::clone(&world);
                let (reports, _server) = play(
                    &world,
                    cfg,
                    &names,
                    seed,
                    move |i, o| {
                        // a game can end up with thousands of tokens, and is slow then
                        o.patience = std::time::Duration::from_secs(300);
                        // the first person takes answers back now and then, which plays the game again: nothing more may be
                        // sent then either
                        if i == 0 {
                            o.undo_every = Some(7);
                        }
                        if kind == Kind::Duel {
                            let themed = themed_deck(&w2, (seed as u64) * 4 + i as u64);
                            // one that the room would refuse is played as the usual random deck instead
                            let deck = forge_app::decks::Deck::parse(&themed, "Themed");
                            if w2.problem(kind, None, &deck).is_none() {
                                o.deck = themed;
                            }
                        }
                    },
                    |_, _| {},
                );
                let mut f = found.lock().unwrap();
                for r in &reports {
                    if r.overs.is_empty() {
                        f.0.push(format!("game {seed}: {} was told of no end", r.name));
                    }
                    if r.ended != "the match is over" {
                        f.0.push(format!("game {seed}: {} ended: {}", r.name, r.ended));
                    }
                    f.3 += r.bytes;
                    // the log came, and each entry is words and nothing else: a kind, parts, and no number of a card
                    if r.log.is_empty() {
                        f.0.push(format!("game {seed}: {} was told no log", r.name));
                    }
                    for e in &r.log {
                        if e["k"].as_str().is_none() || !e["p"].is_array() || e.get("id").is_some() {
                            f.0.push(format!("game {seed}: {} got a strange log entry {e}", r.name));
                        }
                    }
                }
                f.0.extend(dog.bad().into_iter().map(|b| format!("game {seed}: {b}")));
                for (k, v) in dog.counts() {
                    *f.1.entry(k).or_default() += v;
                }
                for (k, (n, b)) in dog.messages() {
                    let e = f.2.entry(k).or_default();
                    e.0 += n;
                    e.1 += b;
                }
            }
        }));
    }
    for h in hs {
        h.join().expect("a game thread");
    }
    let f = Arc::try_unwrap(found).unwrap_or_else(|_| panic!("a thread is still at it")).into_inner().unwrap();
    (f.0, f.1, f.2, f.3)
}

/// A few by default. After a change of what is sent: `LEAK_GAMES=320` or more, which also checks that everything worth
/// looking at came up.
fn games() -> usize {
    std::env::var("LEAK_GAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(24)
}

/// What must have come up at least once.
const MUST: [&str; 11] = [
    "their hand, hidden",
    "their hand card shown or seen",
    "their library, hidden",
    "top of their library shown",
    "their face-down permanent",
    "face-down exile",
    "a clone or changed card",
    "scry or surveil",
    "cards offered from a library or hand",
    "a card went out of sight",
    "number renewed after losing sight",
];

#[test]
fn nothing_hidden_is_sent() {
    if world().is_none() {
        return eprintln!("no cards here");
    }
    let n = games();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let offset: usize = std::env::var("LEAK_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let (bad, counts, messages, bytes) = run(n, threads, offset);
    eprintln!("{n} games, {bytes} bytes to people");
    for (k, v) in &counts {
        eprintln!("  {v:>8}  {k}");
    }
    for (k, (m, b)) in &messages {
        eprintln!("  {k}: {m} messages, {b} bytes");
    }
    if let Ok(path) = std::env::var("LEAK_OUT") {
        let _ = std::fs::write(path, bad.join("\n"));
    }
    let shown: Vec<_> = bad.iter().take(25).collect();
    assert!(bad.is_empty(), "{} problems, such as {shown:#?}", bad.len());
    if n >= 320 {
        for m in MUST {
            assert!(counts.get(m).is_some_and(|c| *c > 0), "never came up: {m}");
        }
    }
}
