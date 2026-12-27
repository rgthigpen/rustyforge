//! `rustyforge-server`: holds many tables for people who play elsewhere, so that none of them runs the game
//! (`docs/SERVER.md`). It has no window and asks nothing.
//!
//! Settings are flags, or environment variables as a container gives them:
//!
//! | flag | variable | default |
//! |---|---|---|
//! | `--data DIR` | `RUSTYFORGE_DATA` | `rustyforge-server` |
//! | `--res DIR` | `FORGE_RES` | `../forge/forge-gui/res` |
//! | `--password TEXT` | `RUSTYFORGE_PASSWORD` | made the first time, kept in the data folder |
//! | `--tables N` | `RUSTYFORGE_TABLES` | 40 |
//! | `--away-minutes N` | `RUSTYFORGE_AWAY_MINUTES` | 5 |
//! | `--port N` | `RUSTYFORGE_PORT` | any |
//! | `--relay URL` or `off` | `RUSTYFORGE_RELAY` | the public relays |
//!
//! `--show-password` prints the password at the start, `--health` says whether the server of this data folder runs,
//! `--stamp` prints what is compared with the players' programs.
//! `--pace` sets how fast computer players act (the tests use `at once`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use rf_app::online::server::{Limits, Tables};
use rf_app::setup::Settings;
use rf_app::world::{World, find_res};
use rf_net::{Address, Code, RelayMode, ServerEndpoint, ServerOptions};

/// The file that is written while the server runs, and how old it may be for `--health`.
const ALIVE: &str = "alive";
const ALIVE_EVERY: Duration = Duration::from_secs(5);
const ALIVE_WITHIN: Duration = Duration::from_secs(30);
/// After the request to end, this is the most that ending takes.
const END_WITHIN: Duration = Duration::from_secs(8);

fn usage() -> ! {
    eprintln!(
        "rustyforge-server [--data DIR] [--res DIR] [--password TEXT] [--tables N] [--away-minutes N] [--port N] \
         [--relay URL|off] [--show-password] | --health | --stamp"
    );
    std::process::exit(2);
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1);
}

struct Given {
    data: PathBuf,
    res: Option<PathBuf>,
    password: Option<String>,
    tables: usize,
    away_minutes: u64,
    port: Option<u16>,
    relay: RelayMode,
    lookup: bool,
    pace: String,
    show_password: bool,
    health: bool,
    stamp: bool,
}

fn given() -> Given {
    let env = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let number = |v: String| v.parse().unwrap_or_else(|_| usage());
    let relay = |v: String| if v == "off" { RelayMode::Off } else { RelayMode::Custom(v) };
    let mut g = Given {
        data: env("RUSTYFORGE_DATA").unwrap_or_else(|| "rustyforge-server".into()).into(),
        res: env("FORGE_RES").map(PathBuf::from),
        password: env("RUSTYFORGE_PASSWORD"),
        tables: env("RUSTYFORGE_TABLES").map_or(Limits::default().tables as u64, number) as usize,
        away_minutes: env("RUSTYFORGE_AWAY_MINUTES").map_or(5, number),
        port: env("RUSTYFORGE_PORT").map(|v| v.parse().unwrap_or_else(|_| usage())),
        relay: env("RUSTYFORGE_RELAY").map_or(RelayMode::Default, relay),
        lookup: true,
        pace: Settings::default().pace,
        show_password: false,
        health: false,
        stamp: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match a.as_str() {
            "--data" => g.data = value().into(),
            "--res" => g.res = Some(value().into()),
            "--password" => g.password = Some(value()),
            "--tables" => g.tables = number(value()) as usize,
            "--away-minutes" => g.away_minutes = number(value()),
            "--port" => g.port = Some(value().parse().unwrap_or_else(|_| usage())),
            "--relay" => g.relay = relay(value()),
            // for trying on one machine: the address is not published
            "--no-lookup" => g.lookup = false,
            // for tests: how fast the computers act (`at once`, `quick`, `slow`)
            "--pace" => g.pace = value(),
            "--show-password" => g.show_password = true,
            "--health" => g.health = true,
            "--stamp" => g.stamp = true,
            _ => usage(),
        }
    }
    g
}

/// Writes a file that only its owner may read, in one piece.
fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// What the file holds, or what `make` gives, which is then kept there.
fn kept_or(path: &Path, make: impl FnOnce() -> String) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => Ok(text.trim().to_owned()),
        Ok(_) => Err(format!("{} is empty. Delete it to have a new one made.", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = make();
            keep(path, &format!("{text}\n")).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(text)
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The server's secret key, made the first time.
fn key(data: &Path) -> Result<[u8; 32], String> {
    let text = kept_or(&data.join("key"), || {
        let mut key = [0u8; 32];
        rf_app::online::chance::fill(&mut key);
        hex(&key)
    })?;
    let mut key = [0u8; 32];
    let whole = text.len() == 64 && text.is_ascii();
    for (i, b) in key.iter_mut().enumerate() {
        let digits = whole.then(|| &text[i * 2..i * 2 + 2]);
        *b = digits.and_then(|d| u8::from_str_radix(d, 16).ok()).ok_or("The key file is damaged.")?;
    }
    Ok(key)
}

fn healthy(data: &Path) -> bool {
    std::fs::metadata(data.join(ALIVE))
        .and_then(|m| m.modified())
        .is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age < ALIVE_WITHIN))
}

fn main() {
    let g = given();
    if g.health {
        std::process::exit(i32::from(!healthy(&g.data)));
    }
    let Some(res) = find_res(g.res.clone(), None, "../forge/forge-gui/res".into(), |p| p.exists()) else {
        fail("No cards: give --res or set FORGE_RES.");
    };
    if g.stamp {
        println!("{}", rf_app::stamp::version(&res));
        return;
    }
    // A game that stops because of a bug must not write what the players hold into the log.
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map_or_else(String::new, |l| format!(" at {}:{}", l.file(), l.line()));
        eprintln!("panic{at}");
    }));
    // listened for from the start: in a container, nothing else ends a program that does not
    let (stop_tx, stop) = mpsc::channel();
    std::thread::spawn(move || {
        if let Err(e) = rf_net::wait_for_stop() {
            eprintln!("{e}");
            return;
        }
        let _ = stop_tx.send(());
        std::thread::sleep(END_WITHIN);
        std::process::exit(0);
    });

    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(&g.data).unwrap_or_else(|e| fail(&format!("{}: {e}", g.data.display())));
    let _ = std::fs::remove_file(g.data.join(ALIVE));
    let key = key(&g.data).unwrap_or_else(|e| fail(&e));
    let password_file = g.data.join("password");
    let password = match &g.password {
        Some(p) => p.clone(),
        None => kept_or(&password_file, || Code::generate().to_string()).unwrap_or_else(|e| fail(&e)),
    };

    let world = Arc::new(World::load(&res).unwrap_or_else(|e| fail(&e)));
    world.playable();
    let endpoint = ServerEndpoint::open(ServerOptions {
        key,
        version: world.version(),
        password: password.clone(),
        relay: g.relay.clone(),
        lookup: g.lookup,
        port: g.port,
        // nobody is let in before the tables that were there are there again
        wait: true,
    })
    .unwrap_or_else(|e| fail(&e.to_string()));
    let endpoint = Arc::new(endpoint);
    let limits =
        Limits { tables: g.tables, away: Duration::from_secs(g.away_minutes.saturating_mul(60)), ..Limits::default() };
    let tables = Tables::start(
        world,
        res,
        Arc::clone(&endpoint),
        limits,
        Settings { pace: g.pace.clone(), ..Settings::default() },
        Some(g.data.join("tables")),
        Box::new(|number, what| println!("table {number}: {what}")),
    )
    .unwrap_or_else(|e| fail(&e));

    println!("address {}", Address::server(endpoint.id()));
    if g.show_password {
        println!("password {password}");
    } else if g.password.is_none() {
        println!("the password is in {}", password_file.display());
    }
    if !g.lookup || g.relay == RelayMode::Off {
        for a in endpoint.local_addrs() {
            println!("listening on {a}");
        }
    }

    let alive = g.data.join(ALIVE);
    loop {
        if let Err(e) = std::fs::write(&alive, "") {
            eprintln!("{}: {e}", alive.display());
        }
        if stop.recv_timeout(ALIVE_EVERY) != Err(mpsc::RecvTimeoutError::Timeout) {
            break;
        }
    }
    let _ = std::fs::remove_file(&alive);
    endpoint.shutdown();
    tables.shutdown();
    println!("stopped");
}
