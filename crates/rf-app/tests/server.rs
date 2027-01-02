//! A server with many tables, in this process: a real endpoint without relay or lookup, and robots that come to it on
//! 127.0.0.1. Who has to stay away sits at a table in memory, whose connection can be cut for good.

mod support;

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rf_app::formats::Kind;
use rf_app::limited::Limited;
use rf_app::limited::hub::Hub;
use rf_app::online::bot::{self, Options, Report};
use rf_app::online::client::{Client, Event, Opened, Reach, dial_table, open_table};
use rf_app::online::desk::{Ask, OpenEvent, OpenTable, Says};
use rf_app::online::event_client::{self, Inbox, Screens};
use rf_app::online::event_msg::Stage;
use rf_app::online::net::{Link, MemLink};
use rf_app::online::proto::{Manage, RoomView, ToHost};
use rf_app::online::rejoin::Saved;
use rf_app::online::robot::Brain;
use rf_app::online::room::Server;
use rf_app::online::server::{Limits, Tables};
use rf_app::setup::Settings;
use rf_app::world::World;
use rf_engine::rng::JavaRandom;
use rf_net::{Address, ClientEvent, RelayMode, ServerEndpoint, ServerOptions};
use serde_json::Value;
use support::*;

const PASSWORD: &str = "a password for tests";

struct Host {
    world: Arc<World>,
    net: Arc<ServerEndpoint>,
    tables: Arc<Tables>,
    log: Arc<Mutex<Vec<String>>>,
}

fn endpoint(world: &World, port: Option<u16>) -> Arc<ServerEndpoint> {
    let opts = ServerOptions {
        key: [11; 32],
        version: world.version(),
        password: PASSWORD.into(),
        relay: RelayMode::Off,
        lookup: false,
        port,
        wait: false,
    };
    Arc::new(ServerEndpoint::open(opts).expect("an endpoint"))
}

impl Host {
    fn new(limits: Limits) -> Option<Host> {
        Self::at(limits, None)
    }

    fn at(limits: Limits, port: Option<u16>) -> Option<Host> {
        let world = world()?;
        let net = endpoint(&world, port);
        let log = shared(Vec::new());
        let lines = Arc::clone(&log);
        let tables = Tables::start(
            Arc::clone(&world),
            res()?,
            Arc::clone(&net),
            limits,
            Settings { pace: "at once".into(), ..Settings::default() },
            None,
            Box::new(move |n, what| lines.lock().unwrap().push(format!("table {n}: {what}"))),
        )
        .expect("a server");
        Some(Host { world, net, tables, log })
    }

    fn address(&self) -> String {
        Address::server(self.net.id()).to_string()
    }

    fn reach(&self) -> Reach {
        Reach { relay: RelayMode::Off, lookup: false, direct: self.net.local_addrs().to_vec() }
    }

    fn open(&self, ask: OpenTable) -> Result<Opened, String> {
        open_table(&self.address(), PASSWORD, self.world.version(), ask, &self.reach())
    }

    fn dial(&self, table: &str, name: &str) -> Result<Arc<dyn Link>, String> {
        dial_table(table, name, self.world.version(), &self.reach())
    }

    fn said(&self, line: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|l| *l == line).count()
    }

    fn until(&self, what: &str, done: impl Fn(&Host) -> bool) {
        until(what, || done(self));
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.net.shutdown();
        self.tables.shutdown();
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(90);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(50));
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

// ---- a person who is driven by the test ----------------------------------------------------------------------------

#[derive(Default)]
struct Got {
    token: String,
    room: Option<RoomView>,
    managed: Vec<(u32, Option<String>)>,
    gone: Option<String>,
}

struct Hand {
    client: Arc<Client>,
    got: Arc<Mutex<Got>>,
    inbox: Arc<Inbox>,
    stop: mpsc::Sender<()>,
}

impl Hand {
    /// Answers every question it is asked, if `plays`.
    fn new(link: Arc<dyn Link>, owner: Option<String>, plays: bool, seed: u64) -> Hand {
        let (tx, events) = mpsc::channel();
        let client = Client::start_owning(link, None, owner, None, move |ev, _| {
            let _ = tx.send(ev);
        });
        let client = Arc::new(client.expect("a client"));
        let got = shared(Got::default());
        let inbox = Arc::new(Inbox::default());
        let (stop, stopped) = mpsc::channel::<()>();
        let (c, g, i) = (Arc::clone(&client), Arc::clone(&got), Arc::clone(&inbox));
        std::thread::spawn(move || {
            let mut brain = Brain::new(seed);
            let mut last = 0;
            while stopped.try_recv() == Err(mpsc::TryRecvError::Empty) {
                let Ok(ev) = events.recv_timeout(Duration::from_millis(100)) else { continue };
                match ev {
                    Event::Welcome { token, .. } => g.lock().unwrap().token = token,
                    Event::Room(r) => g.lock().unwrap().room = Some(r),
                    Event::Managed { seq, error } => g.lock().unwrap().managed.push((seq, error)),
                    Event::Limited(state) => {
                        i.receive(*state);
                    }
                    Event::Gone(why) | Event::Closed(why) => g.lock().unwrap().gone = Some(why),
                    Event::Ask(ask) if plays => {
                        let q = ask["q"].as_u64().unwrap_or(0);
                        if q != last {
                            last = q;
                            c.answer(q, brain.answer(&ask));
                        }
                    }
                    _ => {}
                }
            }
        });
        Hand { client, got, inbox, stop }
    }

    fn room(&self) -> RoomView {
        self.got.lock().unwrap().room.clone().expect("a room")
    }

    fn sees(&self, what: &str, f: impl Fn(&RoomView) -> bool) {
        until(what, || self.got.lock().unwrap().room.as_ref().is_some_and(&f));
    }

    fn gone(&self) -> String {
        until("gone", || self.got.lock().unwrap().gone.is_some());
        self.got.lock().unwrap().gone.clone().unwrap()
    }

    /// The answer to the next thing that `ask` asks.
    fn answer(&self, ask: impl FnOnce(&Client)) -> Option<String> {
        // not faster than a person
        std::thread::sleep(Duration::from_millis(120));
        let had = self.got.lock().unwrap().managed.len();
        ask(&self.client);
        until("an answer", || self.got.lock().unwrap().managed.len() > had);
        self.got.lock().unwrap().managed[had].1.clone()
    }

    fn manage(&self, what: Manage) -> Option<String> {
        self.answer(|c| {
            c.manage(what);
        })
    }

    /// Sends a deck and says ready.
    fn ready(&self, world: &World, kind: Kind, seed: i64) {
        self.client.deck(&deck_text(world, kind, seed));
        self.client.ready(true);
        self.sees("ready", |r| r.you.and_then(|i| r.seats.get(i)).is_some_and(|s| s.ready));
    }

    fn seat_of(&self, name: &str) -> usize {
        self.room().seats.iter().position(|s| s.name == name).expect("a seat")
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

/// Somebody in memory at the server's table of this number.
fn sit(host: &Host, number: u32, name: &str) -> Arc<MemLink> {
    Arc::new(host.tables.gateway(number).expect("a table").memory.join(name))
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

// ---- tests ---------------------------------------------------------------------------------------------------------

fn play(host: &Host, opened: &Opened, seed: i64, cuts: bool) -> Vec<std::thread::JoinHandle<Report>> {
    [true, false]
        .into_iter()
        .enumerate()
        .map(|(i, owns)| {
            let name = if owns { "Ann" } else { "Bo" };
            let link = host.dial(&opened.table, name).expect("joined");
            let mut o = Options::new(name, &deck_text(&host.world, Kind::Duel, seed * 10 + i as i64), seed as u64 + 1);
            o.patience = Duration::from_secs(90);
            o.world = Some(Arc::clone(&host.world));
            if owns {
                o.owner = Some(opened.owner.clone());
                o.start_with = Some(2);
            } else if cuts {
                o.cut_every = Some(Duration::from_millis(700));
            }
            std::thread::spawn(move || bot::run(link, o))
        })
        .collect()
}

#[test]
fn two_tables_at_once() {
    let _limit = limit("two_tables_at_once", 400);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let a = host.open(table(Kind::Duel, 1)).expect("a table");
    let b = host.open(table(Kind::Duel, 3)).expect("another");
    assert_eq!(host.tables.numbers(), vec![1, 2]);
    assert_ne!(a.table, b.table);
    let mut bots = play(&host, &a, 1, false);
    bots.extend(play(&host, &b, 2, true));
    for r in bots.into_iter().map(|h| h.join().expect("a bot")) {
        assert_eq!(r.ended, "the match is over", "{r:?}");
        assert!(r.questions > 5 && !r.checked.is_empty(), "{r:?}");
        for c in &r.checked {
            assert!(c.wrong.is_empty(), "{c:?}");
        }
    }
    // over, and nobody there: closed at once
    host.until("closed", |h| h.tables.numbers().is_empty());
    for n in [1, 2] {
        for what in ["opened", "match begun", "match over", "closed"] {
            assert_eq!(host.said(&format!("table {n}: {what}")), 1, "{what}: {:?}", host.log.lock().unwrap());
        }
    }
    let log = host.log.lock().unwrap().join("\n");
    assert!(!log.contains("Ann") && !log.contains(&a.owner), "{log}");
}

#[test]
fn what_the_desk_refuses() {
    let _limit = limit("what_the_desk_refuses", 200);
    let limits = Limits { tables: 2, opens_per_minute: 1, ..Limits::default() };
    let Some(host) = Host::new(limits) else { return eprintln!("no cards here") };
    let wrong = open_table(&host.address(), "a guess", host.world.version(), table(Kind::Duel, 1), &host.reach());
    assert_eq!(wrong.err().as_deref(), Some("Wrong password"));
    assert_eq!(host.open(table(Kind::Duel, 2)).err().as_deref(), Some("A match is one, three or five games."));
    let cube = OpenEvent { draft: true, product: "cube:own/1".into(), packs: None, pod: 4, pick_seconds: 0 };
    let e = host.open(OpenTable { event: Some(cube), ..table(Kind::Duel, 3) }).err().expect("refused");
    assert!(e.contains("your own cubes"), "{e}");
    assert!(host.tables.numbers().is_empty());

    // many from one connection
    let desk = rf_net::Client::join_desk(
        host.net.id(),
        PASSWORD,
        rf_net::Options {
            version: host.world.version(),
            relay: RelayMode::Off,
            lookup: false,
            direct: host.net.local_addrs().to_vec(),
            ..rf_net::Options::default()
        },
    )
    .expect("at the desk");
    let ask = serde_json::to_vec(&Ask::Open(table(Kind::Duel, 1))).unwrap();
    let mut says = Vec::new();
    for _ in 0..2 {
        desk.send(&ask).unwrap();
        let Some(ClientEvent::Message(bytes)) = desk.next(Duration::from_secs(30)) else { panic!("no answer") };
        says.push(serde_json::from_slice::<Says>(&bytes).unwrap());
    }
    let Says::Opened { code, .. } = &says[0] else { panic!("not opened") };
    assert!(matches!(&says[1], Says::No { why } if why.contains("minute")));

    // a table that is there, and one that is not
    let opened = Address::server(host.net.id()).table(code.parse().unwrap()).to_string();
    assert!(host.dial(&opened, "Ann").is_ok());
    let other = Address::server(host.net.id()).table(rf_net::Code::generate()).to_string();
    let words = host.dial(&other, "Ann").err().expect("no such table");
    assert_eq!(words, "No table has that code");
    assert!(Saved::lost_by(&words));
    // a server that is not running may still have the table: who goes back to it later must not have lost their seat
    let stopped = Address::server(rf_net::ServerId([7; 32])).table(rf_net::Code::generate()).to_string();
    let words = host.dial(&stopped, "Ann").err().expect("no such server");
    assert!(!Saved::lost_by(&words), "{words}");
    host.open(table(Kind::Duel, 1)).expect("the second");
    assert!(host.open(table(Kind::Duel, 1)).err().is_some_and(|e| e.contains("as many tables")));
}

#[test]
fn only_the_owner_manages_and_the_table_passes_on() {
    let _limit = limit("owner", 200);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let opened = host.open(table(Kind::FreeForAll, 1)).expect("a table");
    let join =
        |name: &str, owner: Option<String>| Hand::new(host.dial(&opened.table, name).expect("joined"), owner, false, 1);
    // somebody is there before who opened it
    let bo = join("Bo", None);
    bo.sees("seated", |r| r.you.is_some());
    assert!(bo.room().server && !bo.room().yours);
    let ann = join("Ann", Some(opened.owner.clone()));
    ann.sees("her own table", |r| r.yours);
    let cy = join("Cy", Some("0123456789abcdef0123456789abcdef".into()));
    cy.sees("three", |r| r.seats.iter().filter(|s| s.who == "person").count() == 3);
    assert!(!cy.room().yours, "a made-up token");

    let e = bo.manage(Manage::Games { games: 3 }).expect("refused");
    assert_eq!(e, "Only who opened the table can do that.");
    assert!(bo.manage(Manage::Start).is_some());
    assert_eq!(ann.room().games, 1);
    assert_eq!(ann.manage(Manage::Games { games: 3 }), None);
    bo.sees("three games", |r| r.games == 3);
    assert!(ann.manage(Manage::Start).is_some(), "nobody is ready");
    assert!(ann.manage(Manage::Remove { seat: ann.seat_of("Ann") }).is_some(), "not herself");
    assert_eq!(ann.manage(Manage::Remove { seat: ann.seat_of("Cy") }), None);
    assert_eq!(cy.gone(), "removed");

    // Bo sat down first
    let di = join("Di", None);
    di.sees("seated", |r| r.you.is_some());
    ann.client.leave();
    bo.sees("his table now", |r| r.yours);
    assert!(!di.room().yours);
    assert_eq!(bo.manage(Manage::Games { games: 5 }), None);
    di.sees("five games", |r| r.games == 5);
}

/// In a room of an app, the window does these things: a message that asks them is not one of ours.
#[test]
fn a_room_of_an_app_takes_no_orders() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(world, None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let owner = Some("0123456789abcdef0123456789abcdef".into());
    let ann = Hand::new(Arc::new(server.gateway.memory.join("Ann")) as Arc<dyn Link>, owner, false, 1);
    ann.sees("seated", |r| r.you.is_some());
    assert!(!ann.room().server && !ann.room().yours);
    ann.client.manage(Manage::Games { games: 3 });
    ann.client.send(&ToHost::RemoveAway { seat: 1 });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(ann.room().games, 1);
    assert!(ann.got.lock().unwrap().managed.is_empty());
}

/// Claude plays only at a table that its key's owner hosts from the app: a server has none, whoever asks it.
#[test]
fn a_server_seats_no_claude() {
    let _limit = limit("claude", 120);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let opened = host.open(table(Kind::Duel, 1)).expect("a table");
    let ann = Hand::new(host.dial(&opened.table, "Ann").expect("joined"), Some(opened.owner.clone()), false, 1);
    ann.sees("her table", |r| r.yours);
    assert!(ann.manage(Manage::Computer { seat: 1, ai: "Claude".into(), deck: None }).is_some());
    assert!(ann.room().seats.iter().all(|s| s.ai.as_deref() != Some("Claude")));
}

#[test]
fn who_stays_away_can_be_taken_out_and_nobody_else() {
    let _limit = limit("away", 400);
    let limits = Limits { away: Duration::from_secs(3), ..Limits::default() };
    let Some(host) = Host::new(limits) else { return eprintln!("no cards here") };
    let opened = host.open(table(Kind::FreeForAll, 1)).expect("a table");
    let links: Vec<Arc<MemLink>> = ["Ann", "Bo", "Cy"].iter().map(|n| sit(&host, 1, n)).collect();
    let owners = [Some(opened.owner.clone()), None, None];
    let hands: Vec<Hand> = links
        .iter()
        .zip(owners)
        .enumerate()
        .map(|(i, (link, owner))| {
            let hand = Hand::new(Arc::clone(link) as Arc<dyn Link>, owner, false, i as u64);
            hand.sees("seated", |r| r.you.is_some());
            hand.ready(&host.world, Kind::FreeForAll, 30 + i as i64);
            hand
        })
        .collect();
    let (ann, bo, cy) = (&hands[0], &hands[1], &hands[2]);
    ann.sees("all ready", |r| r.seats.iter().filter(|s| s.ready).count() == 3);
    assert_eq!(ann.manage(Manage::Nobody { seat: 3 }), None);
    assert_eq!(ann.manage(Manage::Start), None);
    ann.sees("playing", |r| r.phase == "playing");

    let seat = ann.seat_of("Bo");
    let e = ann.manage(Manage::Remove { seat }).expect("the owner cannot, in a match");
    assert!(e.starts_with("Nobody can be removed during a match"), "{e}");
    assert!(
        ann.answer(|c| {
            c.remove_away(seat);
        })
        .is_some(),
        "he is here"
    );

    let cut = Instant::now();
    links[1].cut_now();
    cy.sees("away", |r| r.seats[seat].away);
    let s = &cy.room().seats[seat];
    assert!(s.away_for.is_some_and(|t| t < 3) && !s.removable, "{s:?}");
    assert!(
        cy.answer(|c| {
            c.remove_away(seat);
        })
        .is_some(),
        "not long enough"
    );
    // the room says so by itself when it is time
    cy.sees("removable", |r| r.seats[seat].removable);
    assert!(cut.elapsed() >= Duration::from_secs(3));
    assert!(
        ann.answer(|c| {
            c.remove_away(ann.seat_of("Ann"));
        })
        .is_some(),
        "not herself"
    );
    assert!(ann.manage(Manage::Remove { seat }).is_some(), "still not by the owner's command");
    // anybody at the match may
    assert_eq!(
        cy.answer(|c| {
            c.remove_away(seat);
        }),
        None
    );
    assert_eq!(bo.gone(), "removed");
    // the game goes on for the two who are left
    let room = host.tables.room(1).expect("the table");
    assert_eq!(room.lock().unwrap().table_state().phase, rf_app::online::room::Phase::Playing);
    assert_eq!(room.lock().unwrap().table_state().here, 2);
}

#[test]
fn a_table_that_nobody_is_at_is_closed() {
    let limits = Limits { idle: Duration::from_secs(3), ..Limits::default() };
    let Some(host) = Host::new(limits) else { return eprintln!("no cards here") };
    host.open(table(Kind::Duel, 1)).expect("one that nobody comes to");
    host.open(table(Kind::Duel, 1)).expect("one with somebody who goes away");
    host.open(table(Kind::Duel, 1)).expect("one with somebody who stays");
    let (away, stays) = (sit(&host, 2, "Ann"), sit(&host, 3, "Bo"));
    let _a = Hand::new(Arc::clone(&away) as Arc<dyn Link>, None, false, 1);
    let b = Hand::new(Arc::clone(&stays) as Arc<dyn Link>, None, false, 2);
    b.sees("seated", |r| r.you.is_some());
    away.cut_now();
    host.until("two closed", |h| h.tables.numbers() == vec![3]);
    assert_eq!(host.said("table 1: closed") + host.said("table 2: closed"), 2);
}

/// The server is stopped and started again. A client comes back by itself and says who it was; here the table is new
/// (saving it is not this part), so it is told that its seat is gone, and is not seated as somebody else.
#[test]
fn a_client_finds_the_server_again_after_a_restart() {
    let _limit = limit("restart", 200);
    let Some(first) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let port = first.net.local_addrs()[0].port();
    let opened = first.open(table(Kind::Duel, 1)).expect("a table");
    let ann = Hand::new(first.dial(&opened.table, "Ann").expect("joined"), Some(opened.owner.clone()), false, 1);
    ann.sees("seated", |r| r.yours);
    drop(first);
    std::thread::sleep(Duration::from_secs(1));

    let second = Host::at(Limits::default(), Some(port)).expect("cards");
    let code = opened.table.parse::<Address>().unwrap().code.unwrap();
    second
        .tables
        .adopt(7, code, None, |net, notes| {
            let cfg = config(Kind::Duel, 2, &[], 1, None);
            let server = Server::start(Arc::clone(&second.world), Some(net), cfg, Some(notes))?;
            server.lock().serve_as_table([1; 16], Duration::from_secs(300));
            Ok(server)
        })
        .expect("the table");
    assert_eq!(ann.gone(), "Your seat at this table is gone.");
    let room = second.tables.room(7).expect("there");
    assert_eq!(room.lock().unwrap().table_state().people, 0);
}

#[test]
fn a_draft_on_a_server() {
    let _limit = limit("draft", 900);
    let Some(host) = Host::new(Limits::default()) else { return eprintln!("no cards here") };
    let event = OpenEvent {
        draft: true,
        product: String::new(),
        packs: Some(vec![Some("KHM".into())]),
        pod: 3,
        pick_seconds: 0,
    };
    let opened = host.open(OpenTable { event: Some(event), ..table(Kind::Duel, 3) }).expect("a table");
    let limited = Arc::new(Limited::load(Arc::clone(&host.world), &res().unwrap()));
    let hub = Hub::new(limited, std::path::PathBuf::new(), Box::new(|| {}));
    let join = |name: &str, owner: Option<String>, seed: u64| {
        Hand::new(host.dial(&opened.table, name).expect("joined"), owner, true, seed)
    };
    let ann = join("Ann", Some(opened.owner.clone()), 1);
    ann.sees("her table", |r| r.yours && r.limited.is_some());
    let bo = join("Bo", None, 2);
    bo.sees("seated", |r| r.you.is_some());
    bo.client.ready(true);
    ann.sees("Bo is ready", |r| r.seats.iter().any(|s| s.name == "Bo" && s.ready));
    assert_eq!(ann.manage(Manage::Computer { seat: 2, ai: "Default".into(), deck: None }), None);
    assert_eq!(ann.manage(Manage::Start), None);

    let rng = JavaRandom::new(5);
    let mut over = 0;
    let end = Instant::now() + Duration::from_secs(800);
    while over < 2 {
        assert!(Instant::now() < end, "the event never ended: {:?}", ann.inbox.state().map(|s| s.stage));
        over = 0;
        for hand in [&ann, &bo] {
            // not faster than a person
            std::thread::sleep(Duration::from_millis(100));
            let Some(s) = hand.inbox.state() else { continue };
            let send = |m: &ToHost| hand.client.send(m);
            let x = Screens { hub: &hub, inbox: &hand.inbox, send: &send };
            let id = event_client::id_of(&s);
            let me = s.you as usize;
            match s.stage {
                Stage::Draft => {
                    let n = s.drafting.as_ref().map_or(0, |d| d.pack.len());
                    if n > 0 {
                        // the pack may have moved on meanwhile
                        let _ = x.pick(&id, rng.below(n), s.pool.len());
                    }
                }
                Stage::Build | Stage::Rounds if !event_client::playing(&s) && !s.people[me].ready => {
                    if s.deck.is_empty() {
                        let mut deck = x.suggest(&id).expect("a deck");
                        let cards: usize = deck.main.iter().map(|l| l.count).sum();
                        if cards < 40 {
                            deck.main.push(rf_app::decks::Line::new(40 - cards, "Forest"));
                        }
                        let _ = x.ready(&id, &deck);
                    } else {
                        let _: Result<Value, String> = x.next(&id);
                    }
                }
                Stage::Over => over += 1,
                _ => {}
            }
            // between the games of a match
            let room = hand.room();
            if room.phase == "between"
                && room.you.and_then(|i| room.seats.get(i)).is_some_and(|s| !s.ready && s.deck_ok)
            {
                hand.client.ready(true);
            }
        }
    }
    host.until("logged", |h| h.said("table 1: match over") == 1);
    assert_eq!(host.said("table 1: match begun"), 1);
    ann.client.leave();
    bo.client.leave();
    host.until("closed", |h| h.tables.numbers().is_empty());
}
