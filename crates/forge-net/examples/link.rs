//! Test program for the connection.
//!
//!   link host [--relay-only] [--code CODE] [--seconds N]
//!   link join CODE [--relay-only] [--cut-every SECONDS] [--count N] [--size BYTES]
//!
//! The host prints its code and who joins, and sends every message back. The joiner sends
//! numbered messages, checks the echoes, and prints a JSON summary; exit code 1 if anything was
//! lost or doubled.

use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forge_net::{Client, ClientEvent, Code, Host, HostEvent, Options, PathKind, RelayMode};

const VERSION: &str = "link-test";

fn usage() -> ExitCode {
    eprintln!("usage: link host [--relay-only] [--code CODE] [--seconds N]");
    eprintln!("       link join CODE [--relay-only] [--cut-every SECONDS] [--count N] [--size BYTES]");
    ExitCode::from(2)
}

/// Value of `--name value`, if present.
fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn kind(k: PathKind) -> &'static str {
    match k {
        PathKind::Direct => "direct",
        PathKind::Relay => "relay",
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let relay = if args.iter().any(|a| a == "--relay-only") { RelayMode::Only } else { RelayMode::Default };
    match args.first().map(String::as_str) {
        Some("host") => host(&args, relay),
        Some("join") => join(&args, relay),
        _ => usage(),
    }
}

fn host(args: &[String], relay: RelayMode) -> ExitCode {
    let code = match flag(args, "--code").map(|c| Code::parse(&c)).transpose() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let seconds: Option<u64> = flag(args, "--seconds").and_then(|s| s.parse().ok());
    let opts = Options { version: VERSION.into(), name: "host".into(), players: 4, relay, code, ..Options::default() };
    let started = Instant::now();
    let host = match Host::open(opts) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!("code {}", host.code());
    println!("opened in {} ms", started.elapsed().as_millis());
    let mut echoed = 0u64;
    loop {
        if seconds.is_some_and(|s| started.elapsed() >= Duration::from_secs(s)) {
            break;
        }
        let Some(event) = host.next(Duration::from_millis(100)) else { continue };
        let at = started.elapsed().as_secs_f32();
        match event {
            HostEvent::Joined { player, name } => println!("[{at:7.2}] joined {player:?} {name:?}"),
            HostEvent::Message { player, bytes } => {
                echoed += 1;
                if host.send(player, &bytes).is_err() {
                    println!("[{at:7.2}] could not echo to {player:?}");
                }
            }
            HostEvent::Away { player } => println!("[{at:7.2}] away {player:?}"),
            HostEvent::Back { player } => {
                let way = host.path(player).map(|p| kind(p.kind)).unwrap_or("?");
                println!("[{at:7.2}] back {player:?} ({way})");
            }
            HostEvent::Left { player } => println!("[{at:7.2}] left {player:?}"),
        }
    }
    println!("echoed {echoed} messages");
    ExitCode::SUCCESS
}

fn join(args: &[String], relay: RelayMode) -> ExitCode {
    let Some(code) = args.get(1) else { return usage() };
    let code = match Code::parse(code) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let count: usize = flag(args, "--count").and_then(|s| s.parse().ok()).unwrap_or(200);
    let size: usize = flag(args, "--size").and_then(|s| s.parse().ok()).unwrap_or(64).max(8);
    let cut_every: Option<f64> = flag(args, "--cut-every").and_then(|s| s.parse().ok());
    let opts = Options { version: VERSION.into(), name: "joiner".into(), relay, ..Options::default() };

    let started = Instant::now();
    let client = match Client::join(&code, opts) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let connect_ms = started.elapsed().as_secs_f64() * 1000.0;

    let stop = Arc::new(AtomicBool::new(false));
    let cutter = cut_every.map(|every| {
        let (client, stop) = (client.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut next = Instant::now() + Duration::from_secs_f64(every);
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
                if Instant::now() >= next {
                    client.cut();
                    next = Instant::now() + Duration::from_secs_f64(every);
                }
            }
        })
    });

    let mut sent_at: Vec<Option<Instant>> = vec![None; count];
    let mut seen = vec![0u32; count];
    let mut rtts: Vec<f64> = Vec::new();
    let mut expected = 0usize;
    let mut out_of_order = 0usize;
    let mut reconnects = 0usize;
    let mut way = String::from("?");
    let mut next_index = 0usize;
    let interval = Duration::from_millis(20);
    let mut next_send = Instant::now();
    let mut done_sending_at: Option<Instant> = None;
    let mut closed: Option<String> = None;

    loop {
        let now = Instant::now();
        if next_index < count && now >= next_send {
            let mut payload = vec![0u8; size];
            payload[..8].copy_from_slice(&(next_index as u64).to_le_bytes());
            sent_at[next_index] = Some(now);
            if let Err(e) = client.send(&payload) {
                eprintln!("{e}");
                break;
            }
            next_index += 1;
            next_send += interval;
            if next_index == count {
                done_sending_at = Some(now);
            }
        }
        if let Some(p) = client.path() {
            way = kind(p.kind).to_string();
        }
        if let Some(t) = done_sending_at {
            // everything sent: wait for the last echoes, but not forever
            if seen.iter().all(|n| *n > 0) || t.elapsed() > Duration::from_secs(30) {
                break;
            }
        }
        match client.next(Duration::from_millis(2)) {
            Some(ClientEvent::Message(bytes)) => {
                let Some(head) = bytes.get(..8) else { continue };
                let i = u64::from_le_bytes(head.try_into().unwrap()) as usize;
                if i >= count {
                    continue;
                }
                seen[i] += 1;
                if let (1, Some(t)) = (seen[i], sent_at[i]) {
                    rtts.push(t.elapsed().as_secs_f64() * 1000.0);
                }
                if i != expected {
                    out_of_order += 1;
                }
                expected = i + 1;
            }
            Some(ClientEvent::Away) => eprintln!("[{:7.2}] away", started.elapsed().as_secs_f32()),
            Some(ClientEvent::Back) => {
                reconnects += 1;
                eprintln!("[{:7.2}] back", started.elapsed().as_secs_f32());
            }
            Some(ClientEvent::Closed(why)) => {
                closed = Some(why);
                break;
            }
            None => {}
        }
    }
    stop.store(true, Ordering::SeqCst);
    if let Some(t) = cutter {
        let _ = t.join();
    }

    let lost = seen.iter().filter(|n| **n == 0).count();
    let doubled: u32 = seen.iter().map(|n| n.saturating_sub(1)).sum();
    rtts.sort_by(|a, b| a.total_cmp(b));
    let pick = |q: f64| rtts.get(((rtts.len() as f64 * q) as usize).min(rtts.len().saturating_sub(1))).copied();
    let summary = serde_json::json!({
        "messages": count,
        "lost": lost,
        "doubled": doubled,
        "out_of_order": out_of_order,
        "reconnects": reconnects,
        "connect_ms": (connect_ms * 10.0).round() / 10.0,
        "rtt_median_ms": pick(0.5).map(|v| (v * 100.0).round() / 100.0),
        "rtt_p95_ms": pick(0.95).map(|v| (v * 100.0).round() / 100.0),
        "path": way,
        "closed": closed,
    });
    println!("{summary}");
    if lost > 0 || doubled > 0 || out_of_order > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}
