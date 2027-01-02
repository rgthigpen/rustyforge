//! A host without a window: opens a room on the internet, prints its code, waits for the people, plays the match with
//! computers in the seats that people don't take, and says who is here, away, back and who won.
//!
//! `rustyforge-host --kind duel|commander|ffa --format Modern --people N --computers M --games 1|3|5 [--relay-only]`, or
//! `rustyforge-host --stamp` for what is compared with the other side: the version, the code and the cards.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use rf_app::formats::Kind;
use rf_app::online::client::open_host;
use rf_app::online::room::{Config, Note, Server};
use rf_app::setup::Settings;
use rf_app::world::{World, find_res};

fn usage() -> ! {
    eprintln!(
        "rustyforge-host --kind duel|commander|ffa --format Modern --people N --computers M --games 1|3|5 \
         [--relay-only] [--pace at once|quick|slow] | --stamp"
    );
    std::process::exit(2);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut kind, mut format, mut people, mut computers, mut games) =
        ("duel".to_owned(), "Any".to_owned(), 2usize, 0usize, 1u32);
    let (mut relay_only, mut stamp, mut pace) = (false, false, "quick".to_owned());
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--kind" => kind = value(),
            "--format" => format = value(),
            "--people" => people = value().parse().unwrap_or_else(|_| usage()),
            "--computers" => computers = value().parse().unwrap_or_else(|_| usage()),
            "--games" => games = value().parse().unwrap_or_else(|_| usage()),
            "--pace" => pace = value(),
            "--relay-only" => relay_only = true,
            "--stamp" => stamp = true,
            _ => usage(),
        }
    }
    let Some(kind) = Kind::from_key(&kind) else { usage() };
    if !matches!(games, 1 | 3 | 5) {
        usage();
    }
    let from_env = std::env::var_os("FORGE_RES").map(std::path::PathBuf::from);
    let Some(res) = find_res(from_env, None, "../forge/forge-gui/res".into(), |p| p.exists()) else {
        eprintln!("No cards: FORGE_RES is not set.");
        std::process::exit(1);
    };
    if stamp {
        println!("{}", rf_app::stamp::version(&res));
        return;
    }
    let world = match World::load(&res) {
        Ok(w) => Arc::new(w),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    world.playable();
    let host = match open_host(people, relay_only, world.version()) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let (notes_tx, notes) = mpsc::channel();
    let settings = Settings { pace, ..Settings::default() };
    let cfg = Config {
        kind,
        format,
        games,
        planechase: false.into(),
        people,
        computers: vec!["Default".to_owned(); computers],
        settings,
        spy: None,
        key: None,
        claude: None,
        open_lists: false,
    };
    let server = match Server::start(world, Some(host), cfg, Some(notes_tx)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    server.lock().auto = true;
    println!("code {}", server.code().unwrap_or_default());
    while let Ok(note) = notes.recv_timeout(Duration::from_secs(3600)) {
        match note {
            Note::Joined(n) => println!("here {n}"),
            Note::Away(n) => println!("away {n}"),
            Note::Back(n) => println!("back {n}"),
            Note::Left(n) => println!("left {n}"),
            Note::Ready(n) => println!("ready {n}"),
            Note::Started(g) => println!("started, {g} game(s)"),
            Note::Game(t) => println!("game: {t}"),
            Note::Trouble(t) => println!("trouble: {t}"),
            Note::Result(r) => println!("match {} over", r.id),
            Note::Match(w) => {
                println!("match over, won by {}", w.unwrap_or_else(|| "nobody".into()));
                break;
            }
        }
    }
}
