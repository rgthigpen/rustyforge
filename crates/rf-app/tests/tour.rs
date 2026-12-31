//! Tournaments at a server's table: the server is in this process (a real endpoint without relay or lookup), and robots
//! come to it on 127.0.0.1. They need Forge's `res` folder; without it they pass without checking anything.
//! (Stopping and killing the server program in a tournament is in `server_restart.rs`.)

mod support;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rf_app::formats::Kind;
use rf_app::online::client::{Client, Event, Opened, Reach, dial_table, open_table};
use rf_app::online::desk::OpenTable;
use rf_app::online::net::Link;
use rf_app::online::proto::{Manage, RoomView, why};
use rf_app::online::robot::Brain;
use rf_app::online::server::{Limits, Tables};
use rf_app::online::tour_msg::{OpenTour, TourStage, TourState, TourTable};
use rf_app::setup::Settings;
use rf_app::world::World;
use rf_net::{Address, RelayMode, ServerEndpoint, ServerOptions};
use serde_json::Value;
use support::*;

const PASSWORD: &str = "a password for tests";

struct Host {
    world: Arc<World>,
    net: Arc<ServerEndpoint>,
    tables: Arc<Tables>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Host {
    fn new(limits: Limits) -> Option<Host> {
        Self::at(limits, None, None)
    }

    fn at(limits: Limits, port: Option<u16>, keep: Option<PathBuf>) -> Option<Host> {
        let world = world()?;
        let opts = ServerOptions {
            key: [13; 32],
            version: world.version(),
            password: PASSWORD.into(),
            relay: RelayMode::Off,
            lookup: false,
            port,
            wait: false,
        };
        let net = Arc::new(ServerEndpoint::open(opts).expect("an endpoint"));
        let log = shared(Vec::new());
        let lines = Arc::clone(&log);
        let tables = Tables::start(
            Arc::clone(&world),
            res()?,
            Arc::clone(&net),
            limits,
            Settings { pace: "at once".into(), ..Settings::default() },
            keep,
            Box::new(move |n, what| lines.lock().unwrap().push(format!("table {n}: {what}"))),
        )
        .expect("a server");
        Some(Host { world, net, tables, log })
    }

    fn reach(&self) -> Reach {
        Reach { relay: RelayMode::Off, lookup: false, direct: self.net.local_addrs().to_vec() }
    }

    fn open(&self, ask: OpenTable) -> Opened {
        let address = Address::server(self.net.id()).to_string();
        open_table(&address, PASSWORD, self.world.version(), ask, &self.reach()).expect("a table")
    }

    fn dial(&self, table: &str, name: &str) -> Arc<dyn Link> {
        dial_table(table, name, self.world.version(), &self.reach()).expect("joined")
    }

    /// Who only organises it.
    fn organiser(&self, opened: &Opened) -> Bot {
        let bot = Bot::new(&self.world, self.dial(&opened.table, "Olga"), Some(opened.owner.clone()), None, 99);
        bot.sees("the table is hers", |r| r.yours && r.you.is_none());
        bot
    }

    /// A person with a deck of their own, who says ready by themselves.
    fn player(&self, opened: &Opened, name: &str, kind: Kind, seed: u64) -> Bot {
        let deck = deck_text(&self.world, kind, seed as i64 * 7 + 1);
        Bot::new(&self.world, self.dial(&opened.table, name), None, Some(deck), seed)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.net.shutdown();
        self.tables.shutdown();
    }
}

fn tour(kind: Kind, games: u32, rounds: u32, minutes: u32, plays: bool) -> OpenTable {
    OpenTable {
        kind: kind.key().into(),
        format: "Any".into(),
        games,
        planechase: false,
        communal: false,
        event: None,
        tournament: Some(OpenTour { rounds, minutes, plays }),
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Ends the whole run if a test hangs: nothing here may wait for ever. Dropping what it gives calls it off.
fn limit(test: &'static str, seconds: u64) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(seconds)) == Err(mpsc::RecvTimeoutError::Timeout) {
            eprintln!("{test} took more than {seconds} s");
            std::process::exit(101);
        }
    });
    tx
}

// ---- a person ------------------------------------------------------------------------------------------------------

#[derive(Default, Clone)]
struct Got {
    room: Option<RoomView>,
    tour: Option<TourState>,
    /// The most turns left that was told once the time was over, and whether that was told at all.
    more_turns: Option<u32>,
    time_over: bool,
    managed: Vec<Option<String>>,
    gone: Option<String>,
    asks: u64,
    /// Games that ended, by what was said of them.
    ended: Vec<String>,
    last_over: Option<Value>,
    fine: u32,
    wrong: Vec<String>,
    spectated: usize,
    back: usize,
}

#[derive(Default)]
struct Does {
    /// Gives up each game at its first question.
    gives_up: AtomicBool,
    /// Does not say that it is ready for a match's next game.
    waits: AtomicBool,
    /// Waits so long before each answer, in milliseconds.
    slow: AtomicU64,
}

struct Bot {
    client: Arc<Client>,
    got: Arc<Mutex<Got>>,
    does: Arc<Does>,
    stop: Arc<AtomicBool>,
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Bot {
    fn new(world: &Arc<World>, link: Arc<dyn Link>, owner: Option<String>, deck: Option<String>, seed: u64) -> Bot {
        let (tx, events) = mpsc::channel();
        let client = Client::start_owning(link, None, owner, Some(Arc::clone(world)), move |ev, _| {
            let _ = tx.send(ev);
        });
        let client = Arc::new(client.expect("a client"));
        let got: Arc<Mutex<Got>> = Arc::default();
        let does: Arc<Does> = Arc::default();
        let stop: Arc<AtomicBool> = Arc::default();
        let (c, g, d, s) = (Arc::clone(&client), Arc::clone(&got), Arc::clone(&does), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut brain = Brain::new(seed);
            let mut last_q = 0;
            // ready is said once for each game, as a person does
            let mut readied = None;
            while !s.load(Ordering::SeqCst) {
                let Ok(ev) = events.recv_timeout(Duration::from_millis(20)) else { continue };
                match ev {
                    Event::Welcome { .. } => {
                        if let Some(deck) = deck.as_ref().filter(|_| g.lock().unwrap().tour.is_none()) {
                            c.deck(deck);
                        }
                    }
                    Event::Verdict { ok: true, .. } => {
                        c.ready(true);
                    }
                    Event::Room(r) => {
                        let ready = r.you.and_then(|x| r.seats.get(x)).is_none_or(|s| s.ready || !s.deck_ok);
                        // (in the lobby it is said when the deck is taken)
                        let waits = r.phase == "between" && !d.waits.load(Ordering::SeqCst);
                        if r.phase != "between" {
                            readied = None;
                        }
                        if waits && !ready && readied != Some(r.played) {
                            readied = Some(r.played);
                            c.ready(true);
                        }
                        g.lock().unwrap().room = Some(r);
                    }
                    Event::Tour(t) => {
                        let mut g = g.lock().unwrap();
                        g.time_over |= t.time_over;
                        g.more_turns = g.more_turns.max(t.more_turns);
                        g.tour = Some(*t);
                    }
                    Event::Ask(ask) => {
                        let q = ask["q"].as_u64().unwrap_or(0);
                        {
                            let mut g = g.lock().unwrap();
                            g.asks += 1;
                            g.last_over = None;
                        }
                        if q == last_q {
                            continue;
                        }
                        last_q = q;
                        std::thread::sleep(Duration::from_millis(d.slow.load(Ordering::SeqCst)));
                        if d.gives_up.load(Ordering::SeqCst) {
                            c.concede();
                        }
                        c.answer(q, brain.answer(&ask));
                    }
                    Event::Watch(_) => g.lock().unwrap().last_over = None,
                    Event::Over(o) => {
                        // the next game counts its questions from the start again
                        last_q = 0;
                        let mut g = g.lock().unwrap();
                        // the end of a game is said again to who comes back
                        if g.last_over.replace(o.clone()).as_ref() != Some(&o) {
                            g.ended.push(o["text"].as_str().unwrap_or_default().to_owned());
                        }
                    }
                    Event::Managed { error, .. } => g.lock().unwrap().managed.push(error),
                    Event::Checked(checked) => {
                        let mut g = g.lock().unwrap();
                        g.fine += checked.fine;
                        g.wrong.extend(checked.wrong.iter().map(|w| format!("{w:?}")));
                    }
                    Event::Spectated(_) => g.lock().unwrap().spectated += 1,
                    Event::Back => g.lock().unwrap().back += 1,
                    Event::Gone(why) | Event::Closed(why) => g.lock().unwrap().gone = Some(why),
                    _ => {}
                }
            }
        });
        Bot { client, got, does, stop }
    }

    fn got(&self) -> Got {
        self.got.lock().unwrap().clone()
    }

    fn sees(&self, what: &str, f: impl Fn(&RoomView) -> bool) {
        until(what, || self.got.lock().unwrap().room.as_ref().is_some_and(&f));
    }

    fn tour(&self) -> TourState {
        self.got().tour.expect("a tournament")
    }

    fn hears(&self, what: &str, f: impl Fn(&TourState) -> bool) {
        let end = Instant::now() + Duration::from_secs(300);
        while !self.got.lock().unwrap().tour.as_ref().is_some_and(&f) {
            assert!(Instant::now() < end, "never: {what}: {:#?}", self.got.lock().unwrap().tour);
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn manage(&self, what: Manage) -> Option<String> {
        // not faster than a person
        std::thread::sleep(Duration::from_millis(120));
        let had = self.got().managed.len();
        self.client.manage(what);
        until("an answer", || self.got().managed.len() > had);
        self.got().managed[had].clone()
    }

    fn gone(&self) -> String {
        until("gone", || self.got().gone.is_some());
        self.got().gone.unwrap()
    }

    fn gives_up(&self) {
        self.does.gives_up.store(true, Ordering::SeqCst);
    }

    /// Every game that they played was played again on their side, and was as they saw it.
    fn all_fine(&self) {
        until("the checks", || {
            let g = self.got();
            assert!(g.wrong.is_empty(), "{:?} after {:?}", g.wrong, g.ended);
            g.fine as usize >= g.ended.len()
        });
    }
}

/// The host goes on until nothing is left to play.
fn to_the_end(host: &Bot) {
    loop {
        host.hears("a round over", |t| t.can_go_on || t.stage == TourStage::Over);
        if host.tour().stage == TourStage::Over {
            break;
        }
        let rounds = host.tour().rounds.len();
        assert_eq!(host.manage(Manage::NextRound), None);
        host.hears("the next round", |t| t.rounds.len() > rounds || t.stage == TourStage::Over);
    }
}

fn pairs(round: &[TourTable]) -> Vec<Vec<u32>> {
    round
        .iter()
        .map(|t| {
            let mut s = t.seats.clone();
            s.sort_unstable();
            s
        })
        .collect()
}

// ---- tests ---------------------------------------------------------------------------------------------------------

/// Four people and an organiser who does not play, from the desk to the end, with what is refused on the way.
#[test]
fn duels_with_an_organiser() {
    let _limit = limit("duels_with_an_organiser", 600);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let opened = host.open(tour(Kind::Duel, 1, 0, 0, false));
    let olga = host.organiser(&opened);
    assert_eq!(olga.manage(Manage::Start).as_deref(), Some("Two have to play."));
    let players: Vec<Bot> =
        ["Ann", "Bo", "Cy"].iter().zip(1..).map(|(n, i)| host.player(&opened, n, Kind::Duel, i)).collect();
    // one comes with a deck that is none
    let dee = Bot::new(&host.world, host.dial(&opened.table, "Dee"), None, Some("1 Forest".into()), 4);
    dee.sees("refused", |r| r.you.is_some_and(|i| r.seats[i].deck_bad));
    olga.sees("three ready", |r| r.seats.iter().filter(|s| s.ready).count() == 3);
    assert_eq!(olga.manage(Manage::Start).as_deref(), Some("Not everybody has a deck."));
    // not faster than a person: a deck that comes right after another is not taken
    std::thread::sleep(Duration::from_millis(300));
    dee.client.deck(&deck_text(&host.world, Kind::Duel, 41));
    olga.sees("four ready", |r| r.seats.iter().filter(|s| s.ready).count() == 4);
    olga.sees("the lobby", |r| r.tour.as_ref().is_some_and(|t| t.rounds_now == 3 && !t.started));
    // only the owner manages
    assert!(players[0].manage(Manage::Start).is_some());
    assert_eq!(olga.manage(Manage::NextRound).as_deref(), Some("The tournament has not begun."));
    for p in players.iter().chain([&dee]) {
        p.does.slow.store(100, Ordering::SeqCst);
    }
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("round 1", |t| t.rounds.len() == 1 && t.rounds[0].iter().all(|x| x.id.is_some()));
    let t = olga.tour();
    assert_eq!((t.total, t.you, t.host, t.people.len()), (3, None, true, 4));
    assert!(olga.manage(Manage::NextRound).is_some(), "too early");
    // the organiser watches any table
    let id = t.rounds[0][0].id.expect("a match");
    olga.client.spectate(id);
    until("she watches", || olga.got().spectated > 0);
    // somebody who comes late
    let late = Bot::new(&host.world, host.dial(&opened.table, "Eve"), None, None, 5);
    assert_eq!(late.gone(), why::BEGUN);
    for p in players.iter().chain([&dee]) {
        p.does.slow.store(0, Ordering::SeqCst);
    }
    to_the_end(&olga);
    let t = olga.tour();
    assert_eq!((t.rounds.len(), t.standings.len(), t.can_go_on), (3, 4, false));
    let mut met: Vec<Vec<u32>> = t.rounds.iter().flat_map(|r| pairs(r)).collect();
    met.sort();
    met.dedup();
    assert_eq!(met.len(), 6, "nobody met twice: {:?}", t.rounds);
    let points: u32 = t.standings.iter().map(|p| p.points).sum();
    assert!((12..=18).contains(&points), "{:?}", t.standings);
    assert!(t.standings.windows(2).all(|w| w[0].points >= w[1].points));
    for p in players.iter().chain([&dee]) {
        p.all_fine();
        assert_eq!(p.got().ended.len(), 3, "{:?}", p.got().ended);
        assert!(p.got().tour.is_some_and(|t| t.stage == TourStage::Over && t.you.is_some() && !t.host));
    }
    until("logged", || host.log.lock().unwrap().iter().any(|l| l == "table 1: match over"));
    let log = host.log.lock().unwrap().join("\n");
    assert!(!log.contains("Ann") && !log.contains(&opened.owner), "{log}");
    assert_eq!(olga.manage(Manage::Close), None);
    assert_eq!(players[0].gone(), why::CLOSED);
    until("closed", || host.tables.numbers().is_empty());
}

/// Three play, so one has a bye; one of them leaves in the first round and forfeits.
#[test]
fn a_bye_and_somebody_who_leaves() {
    let _limit = limit("a_bye_and_somebody_who_leaves", 600);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let opened = host.open(tour(Kind::Duel, 3, 3, 0, true));
    let ann = Bot::new(
        &host.world,
        host.dial(&opened.table, "Ann"),
        Some(opened.owner.clone()),
        Some(deck_text(&host.world, Kind::Duel, 11)),
        1,
    );
    ann.sees("hers", |r| r.yours);
    let bo = host.player(&opened, "Bo", Kind::Duel, 2);
    let cy = host.player(&opened, "Cy", Kind::Duel, 3);
    ann.sees("all ready", |r| {
        r.seats.iter().filter(|s| s.ready).count() >= 2 && r.seats.iter().filter(|s| s.deck_ok).count() == 3
    });
    for p in [&ann, &bo, &cy] {
        p.does.slow.store(200, Ordering::SeqCst);
    }
    assert_eq!(ann.manage(Manage::Start), None);
    ann.hears("round 1", |t| t.rounds.len() == 1 && t.rounds[0].iter().any(|x| x.id.is_some()));
    let t = ann.tour();
    let bye = t.rounds[0].iter().find(|x| x.seats.len() == 1).expect("a bye");
    assert!(bye.done && bye.wins == [2], "{bye:?}");
    let game = t.rounds[0].iter().find(|x| x.seats.len() == 2).expect("a match").clone();
    let name = |n: u32| t.people[n as usize].name.clone();
    // one who plays and does not own the table goes
    let (goes, stays) = {
        let a = name(game.seats[0]);
        if a == "Ann" { (game.seats[1], game.seats[0]) } else { (game.seats[0], game.seats[1]) }
    };
    let leaver = if name(goes) == "Bo" { &bo } else { &cy };
    leaver.client.leave();
    for p in [&ann, &bo, &cy] {
        p.does.slow.store(0, Ordering::SeqCst);
    }
    ann.hears("forfeited", |t| t.people[goes as usize].left && t.rounds[0].iter().all(|x| x.done));
    let done = ann.tour().rounds[0].iter().find(|x| x.seats == game.seats).cloned().expect("it");
    let of = |who: u32| done.wins[done.seats.iter().position(|s| *s == who).unwrap()];
    assert_eq!(of(stays), 2, "{done:?}");
    assert!(of(goes) < 2);
    to_the_end(&ann);
    let t = ann.tour();
    eprintln!("MEASURE goes {} stays {} rounds {:?}", name(goes), name(stays), t.rounds);
    assert_eq!(t.standings.len(), 3);
    for round in &t.rounds[1..] {
        assert!(round.iter().all(|x| !x.seats.contains(&goes)), "{round:?}");
    }
    eprintln!("MEASURE checking Ann");
    ann.all_fine();
    eprintln!("MEASURE checking the other");
    let other = if name(goes) == "Bo" { &cy } else { &bo };
    other.all_fine();
}

/// Seven people play Commander at a table of four and one of three.
#[test]
fn commander_for_seven() {
    let _limit = limit("commander_for_seven", 900);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let opened = host.open(tour(Kind::Commander, 1, 3, 0, false));
    let olga = host.organiser(&opened);
    let players: Vec<Bot> = (1..=7).map(|i| host.player(&opened, &format!("P{i}"), Kind::Commander, i)).collect();
    olga.sees("seven ready", |r| r.seats.iter().filter(|s| s.ready).count() == 7);
    // all but one of each table give up after a while, so that the games end
    for p in &players[2..] {
        p.gives_up();
    }
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("round 1", |t| t.rounds.len() == 1);
    let t = olga.tour();
    let mut sizes: Vec<usize> = t.rounds[0].iter().map(|x| x.seats.len()).collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [3, 4]);
    assert!(t.people.iter().all(|p| !p.commanders.is_empty()));
    to_the_end(&olga);
    let t = olga.tour();
    assert_eq!(t.rounds.len(), 3);
    for r in &t.rounds {
        for table in r {
            assert!(table.done && table.points.len() == table.seats.len(), "{table:?}");
        }
    }
    assert!(t.standings.windows(2).all(|w| w[0].points >= w[1].points), "{:?}", t.standings);
    for p in &players {
        p.all_fine();
    }
}

/// The round's time runs out: in a game, which goes on for some turns and is then a draw, and between two games of a
/// match, which the one with more games has won.
#[test]
fn the_time_of_a_round_runs_out() {
    let _limit = limit("the_time_of_a_round_runs_out", 600);
    let limits = Limits { round_time: Some(Duration::from_secs(8)), ..Limits::default() };
    let Some(host) = Host::new(limits) else { return eprintln!("no cards here") };
    let opened = host.open(tour(Kind::Duel, 3, 3, 50, false));
    let olga = host.organiser(&opened);
    let players: Vec<Bot> = (1..=4).map(|i| host.player(&opened, &format!("P{i}"), Kind::Duel, i)).collect();
    olga.sees("ready", |r| r.seats.iter().filter(|s| s.ready).count() == 4);
    for p in &players {
        p.does.waits.store(true, Ordering::SeqCst);
    }
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("round 1", |t| t.rounds.len() == 1 && t.rounds[0].iter().all(|x| x.id.is_some()));
    let t = olga.tour();
    assert!(t.time_left.is_some_and(|s| s <= 8), "{:?}", t.time_left);
    let at = |name: &str| t.people.iter().position(|p| p.name == name).unwrap() as u32;
    // at one table a game is won and the next is never begun; at the other a game is played slowly to the end
    let quick: Vec<u32> = t.rounds[0][0].seats.clone();
    let slow: Vec<u32> = t.rounds[0][1].seats.clone();
    let bot = |n: u32| &players[(1..=4).find(|i| at(&format!("P{i}")) == n).unwrap() - 1];
    bot(quick[0]).gives_up();
    for &n in &slow {
        bot(n).does.slow.store(150, Ordering::SeqCst);
    }
    olga.hears("the round over", |t| t.can_go_on);
    let t = olga.tour();
    assert!(t.time_over && t.time_left.is_none());
    assert_eq!(t.rounds[0][0].wins, [0, 1], "{:?}", t.rounds[0]);
    assert_eq!(t.rounds[0][1].wins, [0, 0], "{:?}", t.rounds[0]);
    let of = |n: u32| t.standings.iter().find(|p| p.player == n).cloned().unwrap();
    assert_eq!((of(quick[1]).points, of(slow[0]).points, of(slow[0]).drawn), (3, 1, 1));
    for &n in &slow {
        let g = bot(n).got();
        assert!(g.time_over && g.more_turns == Some(5), "{:?} {}", g.more_turns, g.time_over);
    }
    // the next rounds are played out quickly
    for p in &players {
        p.does.slow.store(0, Ordering::SeqCst);
        p.does.waits.store(false, Ordering::SeqCst);
        p.gives_up();
    }
    to_the_end(&olga);
    for p in &players {
        p.all_fine();
    }
    let drawn = bot(slow[0]).got().ended;
    assert!(drawn[0].starts_with("Time is up"), "{drawn:?}");
}

/// The server is stopped after a round's time was over and started again: the game that was cut short still is.
#[test]
fn stopped_after_the_time_was_over() {
    let _limit = limit("stopped_after_the_time_was_over", 600);
    let dir = std::env::temp_dir().join(format!("rf-tour-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let limits = || Limits { round_time: Some(Duration::from_secs(6)), ..Limits::default() };
    let Some(first) = Host::at(limits(), None, Some(dir.clone())) else { return eprintln!("no cards here") };
    let port = first.net.local_addrs()[0].port();
    let opened = first.open(tour(Kind::Duel, 1, 3, 50, false));
    let olga = first.organiser(&opened);
    let players: Vec<Bot> = (1..=2).map(|i| first.player(&opened, &format!("P{i}"), Kind::Duel, i)).collect();
    olga.sees("ready", |r| r.seats.iter().filter(|s| s.ready).count() == 2);
    for p in &players {
        p.does.slow.store(400, Ordering::SeqCst);
    }
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("the time over", |t| t.time_over);
    drop(first);
    std::thread::sleep(Duration::from_secs(1));
    let second = Host::at(limits(), Some(port), Some(dir.clone())).expect("cards");
    until("everybody is back", || players.iter().chain([&olga]).all(|p| p.got().back > 0));
    for p in &players {
        p.does.slow.store(0, Ordering::SeqCst);
    }
    olga.hears("the round over", |t| t.can_go_on && t.rounds[0][0].done);
    assert_eq!(olga.tour().rounds[0][0].wins, [0, 0]);
    for p in &players {
        p.gives_up();
    }
    to_the_end(&olga);
    for p in &players {
        p.all_fine();
        assert!(p.got().ended[0].starts_with("Time is up"), "{:?}", p.got().ended);
    }
    drop(second);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Somebody who is away for long, or keeps a question open after the round's time, is taken out by the host.
#[test]
fn the_host_removes_who_is_away() {
    let _limit = limit("the_host_removes_who_is_away", 600);
    let limits = Limits { away: Duration::from_secs(3), round_time: Some(Duration::from_secs(4)), ..Limits::default() };
    let Some(host) = Host::new(limits) else { return eprintln!("no cards here") };
    let opened = host.open(tour(Kind::Duel, 1, 3, 50, false));
    let olga = host.organiser(&opened);
    let players: Vec<Bot> = (1..=2).map(|i| host.player(&opened, &format!("P{i}"), Kind::Duel, i)).collect();
    olga.sees("ready", |r| r.seats.iter().filter(|s| s.ready).count() == 2);
    for p in &players {
        // one of them will be asked, and says nothing for long
        p.does.slow.store(30_000, Ordering::SeqCst);
    }
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("round 1", |t| t.rounds.len() == 1);
    assert!(olga.manage(Manage::RemoveFromEvent { seat: 0 }).is_some(), "not yet");
    olga.hears("one can be removed", |t| t.people.iter().any(|p| p.removable && p.away_for.is_some() && !p.away));
    let n = olga.tour().people.iter().position(|p| p.removable).unwrap();
    assert_eq!(olga.manage(Manage::RemoveFromEvent { seat: n }), None);
    olga.hears("the end", |t| t.stage == TourStage::Over);
    let t = olga.tour();
    assert!(t.people[n].left);
    assert_eq!(t.standings[1].player, n as u32);
    assert_eq!(t.standings[0].points, 3);
}

/// Thirty-two come at the same moment, one more is told that it is full, and all play to the end at sixteen tables.
#[test]
fn thirty_two_at_sixteen_tables() {
    let _limit = limit("thirty_two_at_sixteen_tables", 900);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let began = Instant::now();
    let opened = host.open(tour(Kind::Duel, 1, 0, 0, false));
    let olga = host.organiser(&opened);
    let decks: Vec<String> = (0..4).map(|i| deck_text(&host.world, Kind::Duel, 100 + i)).collect();
    let players: Vec<Bot> = std::thread::scope(|s| {
        let joins: Vec<_> = (0..32)
            .map(|i: usize| {
                let (host, opened, deck) = (&host, &opened, decks[i % 4].clone());
                s.spawn(move || {
                    let link = host.dial(&opened.table, &format!("P{i}"));
                    let bot = Bot::new(&host.world, link, None, Some(deck), i as u64 + 1);
                    bot.gives_up();
                    bot
                })
            })
            .collect();
        joins.into_iter().map(|j| j.join().expect("joined")).collect()
    });
    eprintln!("MEASURE 32 joined after {:.1?}", began.elapsed());
    olga.sees("32 ready", |r| r.seats.iter().filter(|s| s.ready).count() == 32);
    eprintln!("MEASURE 32 ready after {:.1?}", began.elapsed());
    let extra = Bot::new(&host.world, host.dial(&opened.table, "Extra"), None, None, 40);
    assert_eq!(extra.gone(), why::FULL);
    assert_eq!(olga.manage(Manage::Start), None);
    olga.hears("round 1", |t| t.rounds.len() == 1);
    eprintln!("MEASURE round 1 paired after {:.1?}", began.elapsed());
    assert_eq!((olga.tour().rounds[0].len(), olga.tour().total), (16, 5));
    olga.hears("round 1 over", |t| t.can_go_on);
    eprintln!("MEASURE the first round of 32 after {:.1?}", began.elapsed());
    to_the_end(&olga);
    let t = olga.tour();
    assert_eq!((t.rounds.len(), t.standings.len()), (5, 32));
    let mut met: Vec<Vec<u32>> = t.rounds.iter().flat_map(|r| pairs(r)).collect();
    let all = met.len();
    met.sort();
    met.dedup();
    assert_eq!((all, met.len()), (80, 80), "nobody met twice");
    for p in &players {
        p.all_fine();
    }
    eprintln!("MEASURE all of 32 after {:.1?}", began.elapsed());
}
