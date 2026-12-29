//! Nothing hidden is sent. Robots play whole games over the in-memory link, and a watchdog checks every message to every
//! person against what is true in the game at that moment (`support/watchdog.rs`).

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use rf_app::formats::Kind;
use support::watchdog::Watchdog;
use support::*;

/// Plays `games` games on `threads` threads; the problems found, the counts of what came up, and message sizes.
/// The problems, what came up, messages by kind (how many, how many bytes), and all the bytes.
type Found = (Vec<String>, BTreeMap<&'static str, u64>, BTreeMap<String, (u64, u64)>, u64);

/// `careful`: the people take answers back, give up what they try, pay by hand and are stopped for what is cast, which
/// makes many more questions; otherwise they do none of it, and the games go quickly.
pub fn run(games: usize, threads: usize, offset: usize, careful: bool) -> Found {
    let world = world().expect("cards");
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let found = shared((Vec::new(), BTreeMap::new(), BTreeMap::<String, (u64, u64)>::new(), 0u64));
    // the games that are being played, and since when: every minute, those that take long are named (--nocapture)
    let running = shared(BTreeMap::<i64, (std::time::Instant, Kind)>::new());
    let over = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = {
        let (running, over) = (Arc::clone(&running), Arc::clone(&over));
        std::thread::spawn(move || {
            let mut since = std::time::Instant::now();
            while !over.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if since.elapsed() < std::time::Duration::from_secs(60) {
                    continue;
                }
                since = std::time::Instant::now();
                for (seed, (began, kind)) in running.lock().unwrap().iter() {
                    if began.elapsed() > std::time::Duration::from_secs(120) {
                        eprintln!("still playing game {seed} {kind:?} after {:.0?}", began.elapsed());
                    }
                }
            }
        })
    };
    let mut hs = Vec::new();
    for _ in 0..threads {
        let (world, next, found) = (Arc::clone(&world), Arc::clone(&next), Arc::clone(&found));
        let running = Arc::clone(&running);
        hs.push(std::thread::spawn(move || {
            loop {
                let g = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if g >= games {
                    break;
                }
                let seed = (offset + g) as i64 + 1;
                // one game alone, to look at it: `LEAK_ONLY=seed`
                if std::env::var("LEAK_ONLY").ok().and_then(|v| v.parse::<i64>().ok()).is_some_and(|only| only != seed)
                {
                    continue;
                }
                let began = std::time::Instant::now();
                // most are duels; every fourth is Commander with four people
                let four = g % 4 == 3;
                let (kind, names): (Kind, Vec<&str>) = if four {
                    (Kind::Commander, vec!["Ann", "Bo", "Cy", "Di"])
                } else {
                    (Kind::Duel, vec!["Ann", "Bo"])
                };
                eprintln!("start game {seed} {kind:?}");
                running.lock().unwrap().insert(seed, (began, kind));
                let dog = Arc::new(Watchdog::new(&world, vec![true; names.len()]));
                let mut cfg = config(kind, names.len(), &[], 1, Some(dog.clone()));
                // the chance of the game comes from its seed, so that a game that went wrong can be played again alone
                // (`LEAK_ONLY`)
                let mut key = [7u8; 32];
                key[..8].copy_from_slice(&seed.to_le_bytes());
                cfg.key = Some(key);
                let w2 = Arc::clone(&world);
                let (reports, _server) = play(
                    &world,
                    cfg,
                    &names,
                    seed,
                    move |i, o| {
                        // a game can end up with thousands of tokens, and is slow then
                        o.patience = std::time::Duration::from_secs(300);
                        if careful {
                            // the first person takes answers back now and then, which plays the game again: nothing more
                            // may be sent then either
                            if i == 0 {
                                o.undo_every = Some(7);
                            }
                            (o.pays_by_hand, o.stops_for_stack, o.cancels) = (true, true, true);
                        }
                        if kind == Kind::Duel {
                            let themed = themed_deck(&w2, (seed as u64) * 4 + i as u64);
                            // one that the room would refuse is played as the usual random deck instead
                            let deck = rf_app::decks::Deck::parse(&themed, "Themed");
                            if w2.problem(kind, None, &deck).is_none() {
                                o.deck = themed;
                            }
                        }
                    },
                    |_, _| {},
                );
                // with --nocapture: which games took long
                running.lock().unwrap().remove(&seed);
                let questions: u64 = reports.iter().map(|r| r.questions).sum();
                eprintln!("game {seed} {kind:?} {:.0?} {questions} questions", began.elapsed());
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
    over.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = watcher.join();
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
    let (bad, counts, messages, bytes) = run(n, threads, offset, false);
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
    // only over many games: not for one played alone
    if n >= 320 && std::env::var_os("LEAK_ONLY").is_none() {
        for m in MUST {
            assert!(counts.get(m).is_some_and(|c| *c > 0), "never came up: {m}");
        }
    }
}

/// The same with people who take answers back, give up what they try, pay mana by hand and are stopped for what the
/// others cast: what those questions send is checked too. `LEAK_CAREFUL` games, 8 by default.
#[test]
fn nothing_hidden_is_sent_while_taking_back_and_paying_by_hand() {
    if world().is_none() {
        return eprintln!("no cards here");
    }
    let n = std::env::var("LEAK_CAREFUL").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let offset: usize = std::env::var("LEAK_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0) + 50_000;
    let (bad, _, _, bytes) = run(n, threads, offset, true);
    eprintln!("{n} careful games, {bytes} bytes to people");
    let shown: Vec<_> = bad.iter().take(25).collect();
    assert!(bad.is_empty(), "{} problems, such as {shown:#?}", bad.len());
}

/// The same for those who watch: matches of a set, each with somebody who sits out and watches it. What the watcher is
/// sent is checked as a player's messages are, and nobody's hidden cards are allowed. `LEAK_WATCHED` games, 32 by
/// default; every fourth a table of four.
#[test]
fn nothing_hidden_is_sent_to_a_watcher() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let games: usize = std::env::var("LEAK_WATCHED").ok().and_then(|v| v.parse().ok()).unwrap_or(32);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = shared((Vec::<String>::new(), BTreeMap::<String, (u64, u64)>::new(), 0usize));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let g = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if g >= games {
                        break;
                    }
                    // one game alone, to look at it: `LEAK_WATCHED_ONLY=game`
                    let only = std::env::var("LEAK_WATCHED_ONLY").ok().and_then(|v| v.parse::<usize>().ok());
                    if only.is_some_and(|only| only != g) {
                        continue;
                    }
                    let (bad, messages, boards) = watched_game(&world, g);
                    let mut f = found.lock().unwrap();
                    f.0.extend(bad.into_iter().map(|b| format!("watched game {g}: {b}")));
                    for (k, (n, b)) in messages {
                        let e = f.1.entry(k).or_default();
                        e.0 += n;
                        e.1 += b;
                    }
                    f.2 += boards;
                }
            });
        }
    });
    let f = found.lock().unwrap();
    eprintln!("{games} watched games, {} boards reached the watchers", f.2);
    for (k, (m, b)) in &f.1 {
        eprintln!("  {k}: {m} messages, {b} bytes");
    }
    let shown: Vec<_> = f.0.iter().take(25).collect();
    assert!(f.0.is_empty(), "{} problems, such as {shown:#?}", f.0.len());
}

/// One match of a set with a watcher: the problems, the messages that were checked, and the boards the watcher got.
fn watched_game(world: &Arc<rf_app::world::World>, g: usize) -> (Vec<String>, BTreeMap<String, (u64, u64)>, usize) {
    let four = g % 4 == 3;
    let kind = if four { Kind::Commander } else { Kind::Duel };
    let n = if four { 4 } else { 2 };
    let seed = 70_000 + g as i64;
    let dog = Arc::new(Watchdog::watched(world, vec![true; n]));
    let mut cfg = config(Kind::Duel, 2, &[], 1, Some(dog.clone()));
    let mut key = [7u8; 32];
    key[..8].copy_from_slice(&seed.to_le_bytes());
    cfg.key = Some(key);
    let server = rf_app::online::room::Server::start(Arc::clone(world), None, cfg, None).expect("a room");
    server.lock().gather(n + 1).expect("seats");
    let friends: Vec<Friend> = ["Ann", "Bo", "Cy", "Di", "Ed"]
        .iter()
        .take(n + 1)
        .enumerate()
        .map(|(i, name)| Friend::join(&server, name, (seed * 7) as u64 + i as u64))
        .collect();
    assert!(wait_for(10, || server.lock().people() == n + 1));
    let seats = (0..n)
        .map(|i| {
            let usual = || rf_app::decks::Deck::parse(&deck_text(world, kind, seed * 100 + i as i64), "Deck");
            if four {
                return (i, Some(usual()));
            }
            let themed = rf_app::decks::Deck::parse(&themed_deck(world, (seed as u64) * 4 + i as u64), "Themed");
            (i, Some(if world.problem(kind, None, &themed).is_none() { themed } else { usual() }))
        })
        .collect();
    let plan = rf_app::online::room::MatchPlan { seats, kind, games: 1 };
    let ids = server.lock().start_matches(vec![plan]).expect("a match");
    let watcher = &friends[n];
    watcher.client.spectate(ids[0]);
    let mut results = Vec::new();
    // a table of four can take more than ten minutes on a slow machine that plays many games at once. As long as the
    // watcher still gets something, the game goes on; the half hour is for one that never ends
    let began = std::time::Instant::now();
    let mut seen = (0, began);
    let ended = wait_for(1800, || {
        results.extend(server.lock().take_results());
        let n = watcher.see(|got| got.spectated.len());
        if n != seen.0 {
            seen = (n, std::time::Instant::now());
        }
        !results.is_empty() || seen.1.elapsed() > std::time::Duration::from_secs(300)
    }) && !results.is_empty();
    eprintln!("watched game {g} {kind:?} {:.0?} {} boards", began.elapsed(), seen.0);
    let mut bad = dog.bad();
    if !ended || results[0].error.is_some() {
        bad.push(format!("the match did not end well after {:.0?}: {results:?}", began.elapsed()));
    }
    if !wait_for(20, || watcher.see(|got| got.spectating.iter().any(|s| !s.1))) {
        bad.push("the watcher was not told of the end".into());
    }
    let boards = watcher.see(|got| {
        got.spectated.iter().for_each(outsiders_board);
        if got.asks + got.watches > 0 {
            bad.push("the watcher got a player's messages".into());
        }
        got.spectated.len()
    });
    (bad, dog.messages(), boards)
}
