//! The program `rustyforge-server` as it is run, stopped and killed while people play at its tables, and started
//! again on the same folder and port. The people are robots that connect on 127.0.0.1; they are not told anything of
//! it and go on by themselves. They need Forge's `res` folder; without it they pass without checking anything.

mod support;

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rf_app::decks::Line;
use rf_app::formats::Kind;
use rf_app::limited::Limited;
use rf_app::limited::hub::Hub;
use rf_app::online::client::{Client, Event, Opened, Reach, dial_table, open_table};
use rf_app::online::desk::{OpenEvent, OpenTable};
use rf_app::online::event_client::{self, Inbox, Screens};
use rf_app::online::event_msg::{Stage, State};
use rf_app::online::proto::{Manage, RoomView, ToHost};
use rf_app::online::robot::Brain;
use rf_app::online::tour_msg::{OpenTour, TourStage, TourState};
use rf_app::online::witness::Checked;
use rf_app::seat::Reply;
use rf_app::world::World;
use rf_engine::rng::JavaRandom;
use rf_net::RelayMode;
use serde_json::Value;
use support::*;

const PASSWORD: &str = "a password for tests";

// ---- the program ---------------------------------------------------------------------------------------------------

/// Each server holds the cards, so only so many run at once.
struct Place;

static PLACES: (Mutex<usize>, Condvar) = (Mutex::new(5), Condvar::new());

impl Place {
    fn take() -> Place {
        let mut free = PLACES.0.lock().unwrap_or_else(|e| e.into_inner());
        while *free == 0 {
            free = PLACES.1.wait(free).unwrap_or_else(|e| e.into_inner());
        }
        *free -= 1;
        Place
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *PLACES.0.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        PLACES.1.notify_one();
    }
}

struct Program {
    world: Arc<World>,
    data: PathBuf,
    child: Option<Child>,
    address: String,
    port: Option<u16>,
    said: Arc<Mutex<Vec<String>>>,
    name: &'static str,
    began: Instant,
    _place: Place,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rf-restart-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

impl Program {
    fn new(name: &'static str) -> Option<Program> {
        let world = world()?;
        let place = Place::take();
        let mut p = Program {
            world,
            data: folder(name),
            child: None,
            address: String::new(),
            port: None,
            said: Arc::default(),
            name,
            began: Instant::now(),
            _place: place,
        };
        p.start();
        Some(p)
    }

    /// Starts it and waits until it takes people; how long that was.
    fn start(&mut self) -> Duration {
        let began = Instant::now();
        let mut how = Command::new(env!("CARGO_BIN_EXE_rustyforge-server"));
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("RUSTYFORGE_") {
                how.env_remove(name);
            }
        }
        how.arg("--data").arg(&self.data).arg("--res").arg(res().expect("cards"));
        how.args(["--password", PASSWORD, "--relay", "off", "--no-lookup", "--pace", "at once"]);
        if let Some(port) = self.port {
            how.args(["--port", &port.to_string()]);
        }
        let mut child = how.stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().expect("the server");
        let out = BufReader::new(child.stdout.take().expect("its output"));
        let (tx, lines) = mpsc::channel();
        let said = Arc::clone(&self.said);
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                said.lock().unwrap().push(line.clone());
                let _ = tx.send(line);
            }
        });
        self.child = Some(child);
        let end = Instant::now() + Duration::from_secs(90);
        loop {
            let line = lines.recv_timeout(end.saturating_duration_since(Instant::now())).expect("the server is up");
            if let Some(a) = line.strip_prefix("address ") {
                self.address = a.to_owned();
            }
            if let Some(a) = line.strip_prefix("listening on ") {
                let at: SocketAddr = a.parse().expect("an address");
                if at.ip().is_loopback() {
                    self.port = Some(at.port());
                    return began.elapsed();
                }
            }
        }
    }

    /// SIGKILL: nothing of the program runs any more.
    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.kill().expect("killed");
            child.wait().expect("gone");
        }
    }

    /// SIGTERM, which has to end it in good order within ten seconds.
    fn term(&mut self) {
        let mut child = self.child.take().expect("running");
        let sent = Command::new("kill").args(["-TERM", &child.id().to_string()]).status().expect("kill");
        assert!(sent.success());
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().expect("waited") {
                assert!(status.success(), "{status}");
                break;
            }
            assert!(Instant::now() < end, "it did not end within 10 s");
            std::thread::sleep(Duration::from_millis(50));
        }
        until("it said so", || self.count("stopped") > 0);
    }

    fn restart(&mut self, people: &[&Player]) {
        let had: Vec<usize> = people.iter().map(|p| p.got().back).collect();
        self.kill();
        self.start();
        back(people, &had);
    }

    fn count(&self, line: &str) -> usize {
        self.said.lock().unwrap().iter().filter(|l| *l == line).count()
    }

    fn tables(&self) -> PathBuf {
        self.data.join("tables")
    }

    fn reach(&self) -> Reach {
        let port = self.port.expect("a port");
        Reach { relay: RelayMode::Off, lookup: false, direct: vec![SocketAddr::from(([127, 0, 0, 1], port))] }
    }

    fn open(&self, ask: OpenTable) -> Opened {
        open_table(&self.address, PASSWORD, self.world.version(), ask, &self.reach()).expect("a table")
    }

    fn sit(&self, table: &str, name: &str, owner: Option<String>, deck: Option<String>, seed: u64) -> Player {
        let link = dial_table(table, name, self.world.version(), &self.reach()).expect("joined");
        Player::new(&self.world, link, owner, deck, seed)
    }

    /// A table of two with a deck each, whose match has begun.
    fn duel(&self, games: u32, seed: i64) -> (Opened, Player, Player) {
        let opened = self.open(table(Kind::Duel, games));
        let deck = |i| Some(deck_text(&self.world, Kind::Duel, seed * 10 + i));
        let ann = self.sit(&opened.table, "Ann", Some(opened.owner.clone()), deck(0), seed as u64 * 2);
        let bo = self.sit(&opened.table, "Bo", None, deck(1), seed as u64 * 2 + 1);
        ann.sees("both ready", |r| r.yours && r.seats.iter().filter(|s| s.ready).count() == 2);
        assert_eq!(ann.manage(Manage::Start), None);
        (opened, ann, bo)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill();
        eprintln!("MEASURE {} took {:.0?}", self.name, self.began.elapsed());
        if std::thread::panicking() {
            eprintln!("the server said: {:#?}", self.said.lock().unwrap());
        }
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

fn table(kind: Kind, games: u32) -> OpenTable {
    OpenTable {
        kind: kind.key().into(),
        format: "Any".into(),
        games,
        planechase: false,
        communal: false,
        event: None,
        tournament: None,
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Everybody found the server again.
fn back(people: &[&Player], had: &[usize]) {
    until("everybody is back", || {
        people.iter().zip(had).all(|(p, n)| {
            let g = p.got();
            assert_eq!(g.gone, None);
            g.back > *n
        })
    });
}

// ---- a person ------------------------------------------------------------------------------------------------------

#[derive(Default, Clone)]
struct Got {
    room: Option<RoomView>,
    tour: Option<TourState>,
    managed: Vec<Option<String>>,
    gone: Option<String>,
    /// Questions, each counted once.
    asks: u64,
    /// The last question that is not answered.
    open: Option<Value>,
    overs: u32,
    /// How each game ended, and on which question.
    ended: Vec<String>,
    last_over: Option<Value>,
    checked: Vec<Checked>,
    back: usize,
    spectated: usize,
    undo_asked: u64,
}

/// What a player does with the questions of a game.
#[derive(Default)]
struct Does {
    /// Answers nothing and says nothing by itself.
    hold: AtomicBool,
    /// Gives up each game at its next question.
    gives_up: AtomicBool,
    /// Holds at the first question whose last answer can only be taken back by asking.
    stops_at_undo: AtomicBool,
    /// Takes back at the next question that offers it, once.
    takes_back: AtomicBool,
}

struct Player {
    client: Arc<Client>,
    got: Arc<Mutex<Got>>,
    inbox: Arc<Inbox>,
    does: Arc<Does>,
    stop: Arc<AtomicBool>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Player {
    fn new(
        world: &Arc<World>,
        link: Arc<dyn rf_app::online::net::Link>,
        owner: Option<String>,
        deck: Option<String>,
        seed: u64,
    ) -> Player {
        let (tx, events) = mpsc::channel();
        let client = Client::start_owning(link, None, owner, Some(Arc::clone(world)), move |ev, _| {
            let _ = tx.send(ev);
        });
        let client = Arc::new(client.expect("a client"));
        let got: Arc<Mutex<Got>> = Arc::default();
        let inbox: Arc<Inbox> = Arc::default();
        let does: Arc<Does> = Arc::default();
        let stop: Arc<AtomicBool> = Arc::default();
        let (c, g, i, d, s) =
            (Arc::clone(&client), Arc::clone(&got), Arc::clone(&inbox), Arc::clone(&does), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut brain = Brain::new(seed);
            let mut last_q = 0;
            while !s.load(Ordering::SeqCst) {
                match events.recv_timeout(Duration::from_millis(20)).ok() {
                    Some(Event::Welcome { .. }) => {
                        if let Some(deck) = &deck {
                            c.deck(deck);
                        }
                    }
                    Some(Event::Room(r)) => {
                        // ready for what waits for it, also if that was said to a server that was then killed
                        let waits = matches!(r.phase.as_str(), "lobby" | "between")
                            && r.you.and_then(|x| r.seats.get(x)).is_some_and(|s| !s.ready && s.deck_ok);
                        if waits && !d.hold.load(Ordering::SeqCst) {
                            c.ready(true);
                        }
                        g.lock().unwrap().room = Some(r);
                    }
                    Some(Event::Tour(t)) => g.lock().unwrap().tour = Some(*t),
                    Some(Event::Ask(ask)) => {
                        let mut g = g.lock().unwrap();
                        if ask["q"].as_u64() != Some(last_q) {
                            g.asks += 1;
                            g.open = Some(ask);
                        }
                    }
                    Some(Event::Over(o)) => {
                        let mut g = g.lock().unwrap();
                        g.open = None;
                        // the next game counts its questions from the start again
                        last_q = 0;
                        // the end of a game is said again to who comes back
                        if g.last_over.replace(o.clone()).as_ref() != Some(&o) {
                            g.overs += 1;
                            let said = format!("{} after {}", o["text"], g.asks);
                            g.ended.push(said);
                        }
                    }
                    Some(Event::Verdict { ok: true, .. }) => {
                        c.ready(true);
                    }
                    Some(Event::Undo(Some(_))) => {
                        g.lock().unwrap().undo_asked += 1;
                        c.vote(true);
                    }
                    Some(Event::Limited(state)) => {
                        i.receive(*state);
                    }
                    Some(Event::Managed { error, .. }) => g.lock().unwrap().managed.push(error),
                    Some(Event::Checked(c)) => g.lock().unwrap().checked.push(c),
                    Some(Event::Spectated(_)) => g.lock().unwrap().spectated += 1,
                    Some(Event::Back) => g.lock().unwrap().back += 1,
                    Some(Event::Gone(why) | Event::Closed(why)) => g.lock().unwrap().gone = Some(why),
                    _ => {}
                }
                if d.hold.load(Ordering::SeqCst) {
                    continue;
                }
                let Some(ask) = g.lock().unwrap().open.clone() else { continue };
                let q = ask["q"].as_u64().unwrap_or(0);
                let undo = ask["undo"].as_str();
                if d.stops_at_undo.load(Ordering::SeqCst) && undo == Some("ask") {
                    d.hold.store(true, Ordering::SeqCst);
                    continue;
                }
                g.lock().unwrap().open = None;
                last_q = q;
                if d.takes_back.load(Ordering::SeqCst) && matches!(undo, Some("free" | "ask")) {
                    d.takes_back.store(false, Ordering::SeqCst);
                    c.answer(q, Reply::Undo);
                    continue;
                }
                if d.gives_up.load(Ordering::SeqCst) {
                    c.concede();
                }
                c.answer(q, brain.answer(&ask));
            }
        });
        Player { client, got, inbox, does, stop }
    }

    fn got(&self) -> Got {
        self.got.lock().unwrap().clone()
    }

    fn room(&self) -> RoomView {
        self.got().room.expect("a room")
    }

    fn sees(&self, what: &str, f: impl Fn(&RoomView) -> bool) {
        until(what, || self.got.lock().unwrap().room.as_ref().is_some_and(&f));
    }

    fn manage(&self, what: Manage) -> Option<String> {
        // not faster than a person
        std::thread::sleep(Duration::from_millis(120));
        let had = self.got().managed.len();
        self.client.manage(what);
        until("an answer", || self.got().managed.len() > had);
        self.got().managed[had].clone()
    }

    fn holds(&self, on: bool) {
        self.does.hold.store(on, Ordering::SeqCst);
    }

    fn gives_up(&self) {
        self.does.gives_up.store(true, Ordering::SeqCst);
    }

    /// Waits for so many more questions, or the end.
    fn asked(&self, more: u64) {
        let at = self.got().asks + more;
        until("questions", || {
            let g = self.got();
            g.asks >= at || !g.checked.is_empty()
        });
    }

    fn state(&self) -> Option<State> {
        self.inbox.state()
    }

    /// Where they are, for a test that failed.
    fn summary(&self) -> String {
        let g = self.got();
        let room = g.room.map(|r| format!("{} played {} {:?}", r.phase, r.played, r.wins));
        let event = self.state().map(|s| {
            let ready: Vec<bool> = s.people.iter().map(|p| p.ready).collect();
            format!("{:?} you {} ready {ready:?} playing {} {:?}", s.stage, s.you, event_client::playing(&s), s.refused)
        });
        let open = g.open.map(|a| (a["q"].clone(), a["question"].clone()));
        format!("asks {} overs {:?} open {open:?} back {} room {room:?} event {event:?}", g.asks, g.ended, g.back)
    }
}

/// The match or event is over, and each of them played all of its games again and found them as they were shown.
fn all_fine(people: &[&Player]) {
    for p in people {
        until("the check", || {
            let g = p.got();
            assert_eq!(g.gone, None);
            !g.checked.is_empty()
        });
        let g = p.got();
        assert!(g.overs > 0);
        assert_eq!(g.checked, [Checked { fine: g.overs, ..Checked::default() }], "{:?}", p.summary());
    }
}

// ---- matches -------------------------------------------------------------------------------------------------------

/// Three games, killed in the second; and when all have gone, nothing of the table is left.
#[test]
fn killed_in_a_match_of_three_games() {
    let Some(mut server) = Program::new("three") else { return eprintln!("no cards here") };
    let (_, ann, bo) = server.duel(3, 1);
    until("the end of the first game", || ann.got().overs == 1);
    ann.asked(3);
    server.restart(&[&ann, &bo]);
    all_fine(&[&ann, &bo]);
    assert!(ann.got().overs >= 2);
    ann.client.leave();
    bo.client.leave();
    until("the table is closed and its folder gone", || !server.tables().join("1").exists());
    assert_eq!(server.count("table 1: match begun"), 1);
}

/// Commander of four, two of them computers, and another table beside it.
#[test]
fn killed_with_two_tables_running() {
    let Some(mut server) = Program::new("two") else { return eprintln!("no cards here") };
    let four = server.open(table(Kind::Commander, 1));
    let deck = |i: i64| Some(deck_text(&server.world, Kind::Commander, 200 + i));
    let cy = server.sit(&four.table, "Cy", Some(four.owner.clone()), deck(0), 3);
    let di = server.sit(&four.table, "Di", None, deck(1), 4);
    cy.sees("both ready", |r| r.yours && r.seats.iter().filter(|s| s.ready).count() == 2);
    for seat in 2..4 {
        assert_eq!(cy.manage(Manage::Computer { seat, ai: "Default".into(), deck: None }), None);
    }
    assert_eq!(cy.manage(Manage::Start), None);
    let (_, ann, bo) = server.duel(1, 2);
    cy.asked(8);
    ann.asked(4);
    server.restart(&[&ann, &bo, &cy, &di]);
    cy.asked(8);
    // the rest of the big game is the computers'
    cy.gives_up();
    di.gives_up();
    all_fine(&[&ann, &bo, &cy, &di]);
}

/// Stopped as a container is stopped: everything is written down in time.
#[test]
fn stopped_by_sigterm() {
    let Some(mut server) = Program::new("term") else { return eprintln!("no cards here") };
    let (_, ann, bo) = server.duel(1, 3);
    ann.asked(5);
    let had = [ann.got().back, bo.got().back];
    server.term();
    let kept = server.tables().join("1");
    assert!(kept.join("room.json").is_file() && kept.join("code").is_file(), "stopping keeps the table");
    #[cfg(unix)]
    for (path, mode) in [(kept.clone(), 0o700), (kept.join("room.json"), 0o600), (kept.join("code"), 0o600)] {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, mode, "{}", path.display());
    }
    server.start();
    back(&[&ann, &bo], &had);
    all_fine(&[&ann, &bo]);
}

#[test]
fn killed_twice_in_one_game() {
    let Some(mut server) = Program::new("twice") else { return eprintln!("no cards here") };
    let (_, ann, bo) = server.duel(1, 4);
    ann.asked(4);
    server.restart(&[&ann, &bo]);
    ann.asked(4);
    server.restart(&[&ann, &bo]);
    all_fine(&[&ann, &bo]);
}

/// Killed at moments of chance while the cards of four tables are dealt and their games begin.
#[test]
fn killed_while_cards_are_dealt() {
    let Some(mut server) = Program::new("deal") else { return eprintln!("no cards here") };
    let chance = JavaRandom::new(i64::from(std::process::id()));
    let mut found = Vec::new();
    for round in 0..3 {
        let tables: Vec<(Opened, Player, Player)> = (0..4)
            .map(|i| {
                let opened = server.open(table(Kind::Duel, 1));
                let seed = 500 + round * 10 + i;
                let deck = |k: i64| Some(deck_text(&server.world, Kind::Duel, seed * 2 + k));
                let a = server.sit(&opened.table, "Ann", Some(opened.owner.clone()), deck(0), seed as u64);
                let b = server.sit(&opened.table, "Bo", None, deck(1), seed as u64 + 1);
                a.sees("both ready", |r| r.yours && r.seats.iter().filter(|s| s.ready).count() == 2);
                (opened, a, b)
            })
            .collect();
        for (_, a, _) in &tables {
            a.client.manage(Manage::Start);
        }
        let wait = chance.below([3, 30, 150][round as usize]);
        std::thread::sleep(Duration::from_millis(wait as u64));
        let people: Vec<&Player> = tables.iter().flat_map(|(_, a, b)| [a, b]).collect();
        let had: Vec<usize> = people.iter().map(|p| p.got().back).collect();
        server.kill();
        // what was on disk when it died
        for entry in std::fs::read_dir(server.tables()).unwrap().flatten() {
            let text = std::fs::read(entry.path().join("room.json")).expect("a room");
            let room: Value = serde_json::from_slice(&text).expect("whole");
            let m = &room["matches"][0];
            found.push(match (m["phase"].as_str(), m["running"].as_u64(), m["dealing"].as_u64()) {
                (_, Some(_), _) => "running",
                (_, _, Some(_)) => "dealing",
                (Some("Lobby"), _, _) => "lobby",
                _ => "other",
            });
        }
        server.start();
        back(&people, &had);
        for (_, a, b) in &tables {
            a.sees("the table as it was kept", |r| r.phase == "lobby" || r.phase == "playing");
            // the start itself may not have reached the disk: then the owner presses it again
            std::thread::sleep(Duration::from_millis(700));
            if a.room().phase == "lobby" && a.got().overs == 0 {
                assert_eq!(a.manage(Manage::Start), None);
            }
            a.gives_up();
            b.gives_up();
        }
        all_fine(&people);
        for p in &people {
            p.client.leave();
        }
        until("closed", || std::fs::read_dir(server.tables()).unwrap().next().is_none());
    }
    eprintln!("MEASURE killed while dealing, the matches on disk: {found:?}");
}

#[test]
fn an_answer_from_before_the_restart_is_taken_back_by_asking() {
    let Some(mut server) = Program::new("undo") else { return eprintln!("no cards here") };
    let (_, ann, bo) = server.duel(3, 6);
    ann.does.stops_at_undo.store(true, Ordering::SeqCst);
    until("a question whose last answer only the others can give back", || {
        assert!(ann.got().checked.is_empty(), "the match ended without one");
        ann.does.hold.load(Ordering::SeqCst)
    });
    let (asked, asks) = (bo.got().undo_asked, ann.got().asks);
    server.restart(&[&ann, &bo]);
    ann.does.stops_at_undo.store(false, Ordering::SeqCst);
    // not the one from before, which she still has: until the game is there again, what she answers is lost
    until("the question again", || ann.got().asks > asks);
    assert_eq!(ann.got().open.unwrap()["undo"], "ask");
    ann.does.takes_back.store(true, Ordering::SeqCst);
    ann.holds(false);
    until("Bo is asked", || bo.got().undo_asked > asked);
    assert!(!ann.does.takes_back.load(Ordering::SeqCst));
    all_fine(&[&ann, &bo]);
}

// ---- the owner, and what is on disk --------------------------------------------------------------------------------

#[test]
fn the_owner_still_owns_the_table_after_a_restart() {
    let Some(mut server) = Program::new("owner") else { return eprintln!("no cards here") };
    let opened = server.open(table(Kind::FreeForAll, 1));
    // somebody is there before who opened it, so that the table is not the first who sits down
    let bo = server.sit(&opened.table, "Bo", None, None, 1);
    bo.sees("seated", |r| r.you.is_some());
    let ann = server.sit(&opened.table, "Ann", Some(opened.owner.clone()), None, 2);
    ann.sees("her table", |r| r.yours);
    server.restart(&[&ann, &bo]);
    ann.sees("still hers", |r| r.yours && r.server && r.seats.iter().filter(|s| s.who == "person").count() == 2);
    assert!(!bo.room().yours);
    assert!(bo.manage(Manage::Games { games: 3 }).is_some());
    assert_eq!(ann.manage(Manage::Games { games: 3 }), None);
    bo.sees("three games", |r| r.games == 3);
    // and passes on to who sat down next, which was before her
    ann.client.leave();
    bo.sees("his table now", |r| r.yours);
}

/// What another version wrote is moved aside and the server runs; old folders that were moved aside are removed; no
/// number that a folder has is given again.
#[test]
fn a_folder_of_another_version_is_moved_aside() {
    let Some(mut server) = Program::new("version") else { return eprintln!("no cards here") };
    server.kill();
    let root = server.tables();
    let made = |name: &str, files: &[(&str, &str)]| {
        std::fs::create_dir_all(root.join(name)).unwrap();
        for (file, text) in files {
            std::fs::write(root.join(name).join(file), text).unwrap();
        }
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    made("3", &[("code", "K7MQ2-XRD4B"), ("room.json", "{\"version\":\"another\"}")]);
    made("4", &[("code", "not a code"), ("room.json", "{}")]);
    made("5", &[("code", "K7MQ2-XRD4B")]);
    made("7.aside-1000-0", &[]);
    made(&format!("8.aside-{now}-0"), &[]);
    server.start();
    for n in [3, 4] {
        assert_eq!(server.count(&format!("table {n}: not brought back")), 1, "{:?}", server.said);
    }
    let names = || -> Vec<String> {
        let mut all: Vec<String> =
            std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    };
    let kept = names();
    let starts: Vec<&str> = kept.iter().map(|n| &n[..8]).collect();
    assert_eq!(starts, ["3.aside-", "4.aside-", "8.aside-"], "{kept:?}");
    let opened = server.open(table(Kind::Duel, 1));
    assert!(root.join("9").join("code").is_file(), "{:?}", names());
    let ann = server.sit(&opened.table, "Ann", None, None, 1);
    ann.sees("seated", |r| r.you.is_some());
}

/// Ten tables with a game each: how long the program takes to be there again. Somebody who comes while it starts waits
/// and is let in: they are never told that there is no such table.
#[test]
fn ten_tables_come_back() {
    let Some(mut server) = Program::new("ten") else { return eprintln!("no cards here") };
    let empty = {
        server.kill();
        server.start()
    };
    let tables: Vec<(Opened, Player, Player)> = (0..10).map(|i| server.duel(1, 700 + i)).collect();
    for (_, a, b) in &tables {
        a.asked(4);
        a.holds(true);
        b.holds(true);
    }
    let size: u64 =
        (1..=10).map(|n| std::fs::metadata(server.tables().join(n.to_string()).join("room.json")).unwrap().len()).sum();
    server.kill();
    let early = {
        let (table, version, reach) = (tables[9].0.table.clone(), server.world.version(), server.reach());
        std::thread::spawn(move || {
            let began = Instant::now();
            loop {
                match dial_table(&table, "Early", version.clone(), &reach) {
                    // on a slow machine the cards take longer to read than an app waits: they try again
                    Err(why) if why == "No server answers there" && began.elapsed() < Duration::from_secs(90) => {
                        eprintln!("MEASURE nobody there after {:?}", began.elapsed());
                    }
                    said => break said.map(|_| ()),
                }
            }
        })
    };
    let ten = server.start();
    assert_eq!(early.join().unwrap(), Ok(()));
    eprintln!("MEASURE start: {empty:?} with no table, {ten:?} with 10 tables ({} bytes of room.json each)", size / 10);
}

// ---- events --------------------------------------------------------------------------------------------------------

fn limited() -> Arc<Limited> {
    static L: OnceLock<Arc<Limited>> = OnceLock::new();
    Arc::clone(L.get_or_init(|| Arc::new(Limited::load(world().unwrap(), &res().unwrap()))))
}

/// Picks, builds or says that they are ready, whatever there is to do.
fn act(p: &Player, hub: &Arc<Hub>, rng: &JavaRandom, builds: bool) {
    let Some(s) = p.state() else { return };
    if p.does.hold.load(Ordering::SeqCst) {
        return;
    }
    // not faster than a person
    std::thread::sleep(Duration::from_millis(50));
    let send = |m: &ToHost| p.client.send(m);
    let x = Screens { hub, inbox: &p.inbox, send: &send };
    let id = event_client::id_of(&s);
    let me = s.you as usize;
    match s.stage {
        Stage::Draft => {
            if let Some(at) = any_pick(&hub.limited.world, &s, rng) {
                // the server may be gone while it is said
                let _ = x.pick(&id, at, s.pool.len());
            }
        }
        Stage::Build | Stage::Rounds if builds && !event_client::playing(&s) && !s.people[me].ready => {
            if s.deck.is_empty() {
                let Ok(mut deck) = x.suggest(&id) else { return };
                let cards: usize = deck.main.iter().chain(&deck.commander).map(|l| l.count).sum();
                if cards < 40 {
                    deck.main.push(Line::new(40 - cards, "Forest"));
                }
                let _ = x.ready(&id, &deck);
            } else {
                let _ = x.next(&id);
            }
        }
        _ => {}
    }
}

/// A sealed event of three, one of whom has the bye and watches, and a Commander draft of two people and a computer:
/// killed in building and in a round.
#[test]
fn events_are_killed_in_building_and_in_a_round() {
    let Some(mut server) = Program::new("events") else { return eprintln!("no cards here") };
    let limited = limited();
    let commander = limited.products().iter().find(|p| p.commander && p.draft_packs > 0).expect("one").id.clone();
    let hub = Hub::new(limited, PathBuf::new(), Box::new(|| {}));
    let rng = JavaRandom::new(9);
    let open = |draft: bool, product: &str, pod: usize| {
        let event = OpenEvent { draft, product: product.to_owned(), packs: None, pod, pick_seconds: 0 };
        server.open(OpenTable { event: Some(event), ..table(Kind::Duel, 3) })
    };
    let sealed = open(false, "set:KHM", 3);
    let draft = open(true, &commander, 3);
    let come = |opened: &Opened, names: &[&str], computers: &[usize]| -> Vec<Player> {
        let people: Vec<Player> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let owner = (i == 0).then(|| opened.owner.clone());
                let p = server.sit(&opened.table, name, owner, None, 40 + i as u64);
                p.sees("seated", |r| r.you.is_some());
                p
            })
            .collect();
        for p in &people[1..] {
            p.client.ready(true);
        }
        people[0].sees("ready", |r| r.yours && r.seats.iter().filter(|s| s.ready).count() >= names.len() - 1);
        for &seat in computers {
            assert_eq!(people[0].manage(Manage::Computer { seat, ai: "Default".into(), deck: None }), None);
        }
        assert_eq!(people[0].manage(Manage::Start), None);
        people
    };
    let three = come(&sealed, &["Ann", "Bo", "Cy"], &[]);
    let two = come(&draft, &["Di", "Ed"], &[2]);
    let everybody: Vec<&Player> = three.iter().chain(&two).collect();
    let stage = |p: &Player| p.state().map(|s| s.stage);
    let pools = || -> Vec<usize> { everybody.iter().map(|p| p.state().map_or(0, |s| s.pool.len())).collect() };

    // to building, where nobody builds yet
    until("building", || {
        for p in &everybody {
            act(p, &hub, &rng, false);
        }
        everybody.iter().all(|p| stage(p) == Some(Stage::Build))
    });
    let had = pools();
    server.restart(&everybody);
    let all = || everybody.iter().map(|p| p.summary()).collect::<Vec<_>>().join(" | ");
    let end = Instant::now() + Duration::from_secs(120);
    until("building again", || {
        assert!(Instant::now() < end, "not building again: {}", all());
        everybody.iter().all(|p| stage(p) == Some(Stage::Build))
    });
    assert_eq!(pools(), had);

    // into the first round: one of the three has no opponent
    let playing = |p: &Player| p.state().is_some_and(|s| s.stage == Stage::Rounds && event_client::playing(&s));
    let in_game = |p: &Player| playing(p) && p.got().asks > 0;
    let end = Instant::now() + Duration::from_secs(240);
    until("a round", || {
        assert!(Instant::now() < end, "no round: {}", all());
        for p in &everybody {
            act(p, &hub, &rng, true);
        }
        two.iter().any(&in_game) && three.iter().filter(|p| playing(p)).count() == 2
    });
    let watcher = three.iter().find(|p| !playing(p) && stage(p) == Some(Stage::Rounds)).expect("a bye");
    until("the match to watch", || watcher.state().is_some_and(|s| !s.table.live.is_empty()));
    for p in &everybody {
        p.holds(true);
    }
    let id = watcher.state().unwrap().table.live[0].id;
    watcher.client.spectate(id);
    until("watching", || watcher.got().spectated > 0);
    let seen = watcher.got().spectated;
    server.restart(&everybody);
    until("the watcher is shown the table again, unasked", || watcher.got().spectated > seen);
    for p in &everybody {
        p.holds(false);
        p.gives_up();
    }
    let end = Instant::now() + Duration::from_secs(240);
    until("both events are over", || {
        assert!(Instant::now() < end, "never over: {}", all());
        for p in &everybody {
            act(p, &hub, &rng, true);
        }
        everybody.iter().all(|p| stage(p) == Some(Stage::Over))
    });
    all_fine(&everybody);
    until("both logged", || server.count("table 1: match over") + server.count("table 2: match over") == 2);
}

/// The program is killed in a tournament's lobby, in a round with its time running, and between two rounds.
#[test]
fn a_tournament_through_kills() {
    let Some(mut p) = Program::new("tour") else { return eprintln!("no cards here") };
    let tournament = OpenTour { rounds: 3, minutes: 50, plays: false };
    let opened = p.open(OpenTable { tournament: Some(tournament), ..table(Kind::Duel, 1) });
    let olga = p.sit(&opened.table, "Olga", Some(opened.owner.clone()), None, 99);
    olga.sees("hers", |r| r.yours);
    let players: Vec<Player> = (1..=3)
        .map(|i| {
            let deck = deck_text(&p.world, Kind::Duel, 60 + i);
            p.sit(&opened.table, &format!("P{i}"), None, Some(deck), i as u64)
        })
        .collect();
    let everybody: Vec<&Player> = players.iter().chain([&olga]).collect();
    olga.sees("ready", |r| r.seats.iter().filter(|s| s.ready).count() == 3);
    p.restart(&everybody);
    olga.sees("still ready", |r| r.seats.iter().filter(|s| s.ready).count() == 3);
    let tour = |o: &Player| o.got().tour.expect("a tournament");
    let hears = |o: &Player, what: &str, f: &dyn Fn(&TourState) -> bool| {
        until(what, || o.got.lock().unwrap().tour.as_ref().is_some_and(f));
    };
    // the games stand still while the program is killed
    for x in &players {
        x.holds(true);
    }
    assert_eq!(olga.manage(Manage::Start), None);
    hears(&olga, "round 1", &|t| t.rounds.len() == 1);
    until("a question", || players.iter().any(|x| x.got().open.is_some()));
    let before = tour(&olga);
    p.restart(&everybody);
    hears(&olga, "the same round", &|t| t.rounds == before.rounds);
    let left = tour(&olga).time_left.expect("a limit");
    assert!(left <= 3000 && left + 60 > before.time_left.expect("a limit"), "{left}");
    for x in &players {
        x.holds(false);
    }
    hears(&olga, "round 1 over", &|t| t.can_go_on);
    let between = tour(&olga);
    p.restart(&everybody);
    hears(&olga, "between rounds", &|t| t.can_go_on && t.rounds == between.rounds);
    while tour(&olga).stage != TourStage::Over {
        let rounds = tour(&olga).rounds.len();
        assert_eq!(olga.manage(Manage::NextRound), None);
        hears(&olga, "the next round", &|t| t.rounds.len() > rounds || t.stage == TourStage::Over);
        hears(&olga, "it over", &|t| t.can_go_on || t.stage == TourStage::Over);
    }
    assert_eq!(tour(&olga).rounds.len(), 3);
    all_fine(&players.iter().collect::<Vec<_>>());
}
