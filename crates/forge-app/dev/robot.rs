//! A robot that joins a room and plays: every answer is a random allowed one, made only from the messages it gets.
//!
//! `robot CODE --name Ann --deck FILE [--seed S] [--cut-every SECONDS] [--concede-after QUESTIONS] [--log FILE]`

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_app::online::bot::{self, Options};
use forge_app::online::client::dial;

fn usage() -> ! {
    eprintln!(
        "robot CODE --name Ann --deck FILE [--seed S] [--cut-every SECONDS] [--concede-after QUESTIONS] [--log FILE]"
    );
    std::process::exit(2);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(code) = args.next() else { usage() };
    let (mut name, mut deck, mut seed, mut cut, mut concede, mut log) =
        ("Robot".to_owned(), String::new(), 1u64, None, None, None);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--name" => name = value(),
            "--deck" => deck = value(),
            "--seed" => seed = value().parse().unwrap_or_else(|_| usage()),
            "--cut-every" => cut = Some(Duration::from_secs_f64(value().parse().unwrap_or_else(|_| usage()))),
            "--concede-after" => concede = Some(value().parse().unwrap_or_else(|_| usage())),
            "--log" => log = Some(value()),
            _ => usage(),
        }
    }
    let text = std::fs::read_to_string(&deck).unwrap_or_else(|e| {
        eprintln!("{deck}: {e}");
        std::process::exit(1);
    });
    let link = dial(&code, &name).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let mut o = Options::new(&name, &text, seed);
    o.cut_every = cut;
    o.concede_after = concede;
    if let Some(path) = log {
        let file = Arc::new(Mutex::new(std::fs::File::create(&path).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        })));
        o.log = Some(Box::new(move |line| {
            if let Ok(mut f) = file.lock() {
                let _ = writeln!(f, "{line}");
            }
        }));
    }
    let report = bot::run(link, o);
    println!(
        "{}: {} questions, {} watches, {} messages, {} bytes, {} cuts; {}",
        report.name, report.questions, report.watches, report.messages, report.bytes, report.cuts, report.ended
    );
    for o in &report.overs {
        println!("  {}", o["text"].as_str().unwrap_or(""));
    }
}
