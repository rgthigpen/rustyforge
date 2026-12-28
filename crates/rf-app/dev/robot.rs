//! A robot that joins a room and plays: every answer is a random allowed one, made only from the messages it gets.
//!
//! `robot CODE|ADDRESS --name Ann --deck FILE [--seed S] [--cut-every SECONDS] [--concede-after QUESTIONS] [--log FILE]`
//!
//! `ADDRESS` is a server's table. With the address of the server itself and `--open KIND --start-with N` (the password
//! in `RUSTYFORGE_PASSWORD`), the robot opens a table, prints its address, and starts the match when N people are
//! ready. `--direct IP:PORT` and `--no-relay` are for trying on one machine.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_app::online::bot::{self, Options};
use rf_app::online::client::{Reach, dial, dial_table, open_table};
use rf_app::online::desk::OpenTable;
use rf_app::stamp::version;
use rf_app::world::{World, find_res};

fn usage() -> ! {
    eprintln!(
        "robot CODE|ADDRESS --name Ann --deck FILE [--seed S] [--cut-every SECONDS] [--concede-after QUESTIONS] \
         [--log FILE] [--open KIND --start-with N] [--direct IP:PORT] [--no-relay]"
    );
    std::process::exit(2);
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(code) = args.next() else { usage() };
    let (mut name, mut deck, mut seed, mut cut, mut concede, mut log) =
        ("Robot".to_owned(), String::new(), 1u64, None, None, None);
    let (mut open, mut start_with, mut reach) = (None, None, Reach::default());
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--name" => name = value(),
            "--deck" => deck = value(),
            "--seed" => seed = value().parse().unwrap_or_else(|_| usage()),
            "--cut-every" => cut = Some(Duration::from_secs_f64(value().parse().unwrap_or_else(|_| usage()))),
            "--concede-after" => concede = Some(value().parse().unwrap_or_else(|_| usage())),
            "--log" => log = Some(value()),
            "--open" => open = Some(value()),
            "--start-with" => start_with = Some(value().parse().unwrap_or_else(|_| usage())),
            "--direct" => reach.direct.push(value().parse().unwrap_or_else(|_| usage())),
            "--no-relay" => (reach.relay, reach.lookup) = (rf_net::RelayMode::Off, false),
            _ => usage(),
        }
    }
    let text = std::fs::read_to_string(&deck).unwrap_or_else(|e| fail(&format!("{deck}: {e}")));
    // the host only takes who has its cards
    let from_env = std::env::var_os("FORGE_RES").map(std::path::PathBuf::from);
    let Some(res) = find_res(from_env, None, "../forge/forge-gui/res".into(), |p| p.exists()) else {
        fail("No cards: FORGE_RES is not set.");
    };
    let mine = version(&res);
    let mut owner = None;
    let link = if let Some(kind) = open {
        let password = std::env::var("RUSTYFORGE_PASSWORD").unwrap_or_else(|_| usage());
        let ask = OpenTable {
            kind,
            format: "Any".into(),
            games: 1,
            planechase: false,
            communal: false,
            event: None,
            tournament: None,
        };
        let opened = open_table(&code, &password, mine.clone(), ask, &reach).unwrap_or_else(|e| fail(&e));
        println!("table {}", opened.table);
        owner = Some(opened.owner);
        dial_table(&opened.table, &name, mine, &reach)
    } else if rf_net::Address::looks_like(&code) {
        dial_table(&code, &name, mine, &reach)
    } else {
        dial(&code, &name, mine)
    };
    let link = link.unwrap_or_else(|e| fail(&e));
    let mut o = Options::new(&name, &text, seed);
    o.cut_every = cut;
    o.concede_after = concede;
    o.owner = owner;
    o.start_with = start_with;
    if let Some(path) = log {
        let file = Arc::new(Mutex::new(std::fs::File::create(&path).unwrap_or_else(|e| fail(&format!("{path}: {e}")))));
        o.log = Some(Box::new(move |line| {
            if let Ok(mut f) = file.lock() {
                let _ = writeln!(f, "{line}");
            }
        }));
    }
    o.world = Some(Arc::new(World::load(&res).unwrap_or_else(|e| fail(&e))));
    let report = bot::run(link, o);
    println!(
        "{}: {} questions, {} watches, {} messages, {} bytes, {} cuts; {}",
        report.name, report.questions, report.watches, report.messages, report.bytes, report.cuts, report.ended
    );
    for o in &report.overs {
        println!("  {}", o["text"].as_str().unwrap_or(""));
    }
    for c in &report.checked {
        println!("  {c:?}");
    }
}
