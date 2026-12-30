//! A room on disk (`online/save.rs`): robots play, the server is dropped without a word, as if it was killed, and
//! brought back from its folder; the robots come back with their tokens, the matches end, and their programs find the
//! games as they saw them. They need Forge's `res` folder; without it they pass without checking anything.

mod support;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rf_app::decks::{Deck, Line};
use rf_app::formats::Kind;
use rf_app::limited::Limited;
use rf_app::limited::hub::Hub;
use rf_app::online::bot::{self, Options, Report};
use rf_app::online::client::{Client, Event};
use rf_app::online::event::{Spec, Truth};
use rf_app::online::event_client::{self, Inbox, Screens};
use rf_app::online::event_msg::{Stage, State};
use rf_app::online::net::{Link, MemLink};
use rf_app::online::proto::{self, ToClient, ToHost};
use rf_app::online::room::{Phase, Server};
use rf_app::online::save::{self, Store};
use rf_app::online::table::Spy;
use rf_app::online::witness::Checked;
use rf_app::world::World;
use rf_engine::Game;
use rf_engine::rng::JavaRandom;
use rf_net::ClientEvent;
use serde_json::Value;
use support::*;

const VERSION: &str = "this version";

// ---- a link that outlives the server -----------------------------------------------------------------------------

struct Way {
    inner: Arc<MemLink>,
    /// Ends the thread that carries what the server says.
    stop: Arc<AtomicBool>,
    carrier: Option<JoinHandle<()>>,
}

/// A person's way to the host that stays when the server is replaced, as a connection that is made again does.
struct Moving {
    way: Mutex<Way>,
    to_client: Sender<ClientEvent>,
    events: Mutex<Option<Receiver<ClientEvent>>>,
    token: Arc<Mutex<Option<String>>>,
    welcomed: Arc<AtomicBool>,
    name: String,
}

impl Moving {
    fn new(server: &Server, name: &str) -> Arc<Self> {
        let (to_client, events) = mpsc::channel();
        let token: Arc<Mutex<Option<String>>> = Arc::default();
        let welcomed: Arc<AtomicBool> = Arc::default();
        let way = carry(server, name, &to_client, &token, &welcomed);
        Arc::new(Self {
            way: Mutex::new(way),
            to_client,
            events: Mutex::new(Some(events)),
            token,
            welcomed,
            name: name.into(),
        })
    }

    /// Lets go of the server, which is gone: everything that it had sent has arrived.
    fn let_go(&self) {
        let mut way = self.way.lock().unwrap();
        way.stop.store(true, Ordering::SeqCst);
        if let Some(t) = way.carrier.take() {
            t.join().unwrap();
        }
    }

    /// Comes to the server that took its place, with the token.
    fn come_to(&self, server: &Server) {
        // what the person says once they hear from the new server waits until it goes there
        let mut now = self.way.lock().unwrap();
        let way = carry(server, &self.name, &self.to_client, &self.token, &self.welcomed);
        let token = self.token.lock().unwrap().clone();
        assert!(token.is_some(), "{} was never welcomed", self.name);
        way.inner.send(&proto::write(&ToHost::Hello { token, owner: None, again: false }));
        *now = way;
    }
}

fn carry(
    server: &Server,
    name: &str,
    to: &Sender<ClientEvent>,
    token: &Arc<Mutex<Option<String>>>,
    welcomed: &Arc<AtomicBool>,
) -> Way {
    let inner = Arc::new(server.gateway.memory.join(name));
    let from = inner.events().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (to, token, welcomed, over) = (to.clone(), Arc::clone(token), Arc::clone(welcomed), Arc::clone(&stop));
    let carrier = std::thread::spawn(move || {
        let pass = |ev: ClientEvent| {
            if let ClientEvent::Message(bytes) = &ev
                && let Ok(ToClient::Welcome { token: t, .. }) = serde_json::from_slice(bytes)
            {
                *token.lock().unwrap() = Some(t);
                // a program that only lost its connection does not begin again
                if welcomed.swap(true, Ordering::SeqCst) {
                    return;
                }
            }
            let _ = to.send(ev);
        };
        loop {
            match from.recv_timeout(Duration::from_millis(20)) {
                Ok(ev) => pass(ev),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if over.load(Ordering::SeqCst) {
                        from.try_iter().for_each(pass);
                        break;
                    }
                }
            }
        }
    });
    Way { inner, stop, carrier: Some(carrier) }
}

impl Link for Moving {
    fn send(&self, bytes: &[u8]) -> bool {
        self.way.lock().unwrap().inner.send(bytes)
    }

    fn events(&self) -> Option<Receiver<ClientEvent>> {
        self.events.lock().unwrap().take()
    }

    fn leave(&self) {
        self.way.lock().unwrap().inner.leave();
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rf-saved-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn store(dir: &Path) -> Store {
    Store::open(dir, VERSION).expect("a folder")
}

/// Drops the server without a word and brings the room back from its folder; everybody comes back.
fn restart(
    world: &Arc<World>,
    server: Server,
    dir: &Path,
    limited: Option<Arc<Limited>>,
    ways: &[Arc<Moving>],
) -> Server {
    server.suspend();
    for w in ways {
        w.let_go();
    }
    let server = Server::resume(Arc::clone(world), None, store(dir), limited, None, None).expect("brought back");
    for w in ways {
        w.come_to(&server);
    }
    server
}

fn journals(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default();
    files.into_iter().filter(|p| p.extension().is_some_and(|x| x == "journal")).collect()
}

// ---- ordinary matches --------------------------------------------------------------------------------------------

#[derive(Default)]
struct Count {
    asks: AtomicU64,
    overs: AtomicU64,
    /// The highest turn that anybody was shown, and how often something of a game was shown.
    turn: AtomicU64,
    shown: AtomicU64,
    undos: AtomicU64,
}

struct Table {
    world: Arc<World>,
    server: Option<Server>,
    dir: PathBuf,
    ways: Vec<Arc<Moving>>,
    bots: Vec<JoinHandle<Report>>,
    count: Arc<Count>,
}

impl Table {
    /// A kept room with these robots in it; `tweak` changes what they do.
    fn new(
        name: &str,
        kind: Kind,
        people: usize,
        computers: &[&str],
        games: u32,
        seed: i64,
        tweak: impl Fn(usize, &mut Options, &Arc<Moving>),
    ) -> Option<Self> {
        let world = world()?;
        let dir = folder(name);
        let server = Server::start(Arc::clone(&world), None, config(kind, people, computers, games, None), None)
            .expect("a room");
        server.keep_in(store(&dir));
        server.lock().auto = true;
        let count: Arc<Count> = Arc::default();
        let mut ways = Vec::new();
        let mut bots = Vec::new();
        for i in 0..people {
            let way = Moving::new(&server, &format!("bot{i}"));
            let deck = deck_text(&world, kind, seed * 100 + i as i64);
            let mut o = Options::new(&format!("bot{i}"), &deck, (seed * 7 + i as i64) as u64);
            o.patience = Duration::from_secs(150);
            o.world = Some(Arc::clone(&world));
            tweak(i, &mut o, &way);
            let (c, mut more) = (Arc::clone(&count), o.watch.take());
            let mut last_over = None::<Value>;
            o.watch = Some(Box::new(move |ev, n| {
                let board = match ev {
                    Event::Ask(a) => {
                        c.asks.fetch_add(1, Ordering::SeqCst);
                        if a["asks"] == "undo" {
                            c.undos.fetch_add(1, Ordering::SeqCst);
                        }
                        Some(&a["board"])
                    }
                    Event::Watch(w) => Some(&w["board"]),
                    Event::Over(o) => {
                        // the end of a game is said again to who comes back, as after a cut connection
                        if last_over.replace(o.clone()).as_ref() != Some(o) {
                            c.overs.fetch_add(1, Ordering::SeqCst);
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(b) = board {
                    c.shown.fetch_add(1, Ordering::SeqCst);
                    c.turn.fetch_max(b["turn"].as_u64().unwrap_or(0), Ordering::SeqCst);
                }
                if let Some(more) = &mut more {
                    more(ev, n);
                }
            }));
            let link: Arc<dyn Link> = way.clone();
            ways.push(way);
            bots.push(std::thread::spawn(move || bot::run(link, o)));
        }
        Some(Self { world, server: Some(server), dir, ways, bots, count })
    }

    fn server(&self) -> &Server {
        self.server.as_ref().unwrap()
    }

    /// Waits until this holds; false if the robots are done first.
    fn until(&self, ok: impl Fn(&Count, &Server) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(600);
        while !ok(&self.count, self.server()) {
            if self.bots.iter().all(JoinHandle::is_finished) {
                return false;
            }
            assert!(Instant::now() < end, "it never happened");
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    /// When so many more questions were asked.
    fn after(&self, asks: u64) -> bool {
        let at = self.count.asks.load(Ordering::SeqCst) + asks;
        self.until(|c, _| c.asks.load(Ordering::SeqCst) >= at)
    }

    fn restart(&mut self) {
        self.restart_with(|_| {});
    }

    fn restart_with(&mut self, between: impl FnOnce(&Path)) {
        let server = self.server.take().unwrap();
        server.suspend();
        for w in &self.ways {
            w.let_go();
        }
        between(&self.dir);
        let server = Server::resume(Arc::clone(&self.world), None, store(&self.dir), None, None, None).expect("back");
        for w in &self.ways {
            w.come_to(&server);
        }
        self.server = Some(server);
    }

    /// The matches end, everybody's program has checked every game and found it as it was shown, and the room's files
    /// go with the room.
    fn finish(mut self) -> Vec<Report> {
        let reports = finish(std::mem::take(&mut self.bots));
        for r in &reports {
            assert_eq!(r.ended, "the match is over", "{}: {:?}", r.name, r.room);
            let games = distinct(&r.overs);
            assert_eq!(r.checked, [Checked { fine: games, ..Checked::default() }], "{}", r.name);
        }
        assert!(journals(&self.dir).is_empty(), "{:?}", journals(&self.dir));
        self.server.take().unwrap().end();
        assert!(!self.dir.exists(), "nothing is left of a room that is over");
        reports
    }
}

/// How many games ended: one that is said twice over is one.
fn distinct(overs: &[Value]) -> u32 {
    let mut all = overs.to_vec();
    all.dedup();
    all.len() as u32
}

/// The deck with one card changed places with the sideboard's.
fn swapped(text: &str) -> String {
    let mut deck = Deck::parse(text, "Deck");
    let at = deck.main.iter().position(|l| l.count > 1 && l.name != "Wastes").expect("a line");
    let out = deck.main[at].name.clone();
    deck.main[at].count -= 1;
    deck.main.push(Line::new(1, "Wastes"));
    deck.sideboard = vec![Line::new(1, out.as_str())];
    deck.text()
}

#[test]
fn four_play_commander_with_computers_and_two_restarts_in_one_game() {
    let Some(mut table) = Table::new("commander", Kind::Commander, 2, &["Default", "Default"], 1, 12, |_, _, _| {})
    else {
        return eprintln!("no cards here");
    };
    assert!(table.after(15));
    table.restart();
    assert!(table.after(25));
    table.restart();
    assert!(table.after(10));
    assert_eq!(table.count.overs.load(Ordering::SeqCst), 0, "both restarts were in the game");
    table.finish();
}

#[test]
fn an_answer_taken_back_before_the_restart_and_one_after_it() {
    let Some(mut table) = Table::new("undo", Kind::Duel, 2, &[], 1, 13, |i, o, _| {
        if i == 0 {
            o.undo_every = Some(4);
            o.pays_by_hand = true;
        }
    }) else {
        return eprintln!("no cards here");
    };
    assert!(table.after(40));
    table.restart();
    assert!(table.after(30));
    table.restart();
    let reports = table.finish();
    assert!(reports[0].undos >= 2, "{}", reports[0].undos);
}

#[test]
fn a_line_that_was_being_written_is_left_out() {
    let Some(mut table) = Table::new("torn", Kind::Duel, 2, &[], 1, 14, |_, _, _| {}) else {
        return eprintln!("no cards here");
    };
    assert!(table.after(20));
    table.restart_with(|dir| {
        let journal = journals(dir).pop().expect("a journal");
        let mut f = std::fs::OpenOptions::new().append(true).open(journal).unwrap();
        f.write_all(b"E 3,1").unwrap();
    });
    table.finish();
}

#[test]
fn what_another_version_wrote_is_moved_aside() {
    let Some(mut table) = Table::new("version", Kind::Duel, 2, &[], 1, 15, |_, _, _| {}) else {
        return eprintln!("no cards here");
    };
    assert!(table.after(5));
    let server = table.server.take().unwrap();
    server.suspend();
    let root = table.dir.parent().unwrap();
    assert!(save::rooms(root).contains(&table.dir));
    let other = Store::open(&table.dir, "another").unwrap();
    let said = Server::resume(Arc::clone(&table.world), None, other, None, None, None).err().expect("refused");
    assert!(said.contains("another version"), "{said}");
    assert!(!table.dir.exists() && !save::rooms(root).contains(&table.dir));
    // and what can't be read
    std::fs::create_dir_all(&table.dir).unwrap();
    std::fs::write(table.dir.join("room.json"), "{\"version\":\"this version\"}").unwrap();
    let said =
        Server::resume(Arc::clone(&table.world), None, store(&table.dir), None, None, None).err().expect("refused");
    assert!(said.contains("can't be read"), "{said}");
    assert!(!table.dir.exists());
    // the robots are left to their patience
    for w in &table.ways {
        w.let_go();
    }
}

/// How long a long game takes to come back, and how large its journal is. It says so on the terminal.
#[test]
fn a_long_commander_game_comes_back() {
    let mut said = String::new();
    for seed in 21..26 {
        let Some(mut table) =
            Table::new("long", Kind::Commander, 1, &["Default", "Default", "Default"], 1, seed, |_, _, _| {})
        else {
            return eprintln!("no cards here");
        };
        if !table.until(|c, _| c.turn.load(Ordering::SeqCst) >= 24) {
            said = format!("seed {seed}: over by turn {}", table.count.turn.load(Ordering::SeqCst));
            table.finish();
            continue;
        }
        let (turn, asks) = (table.count.turn.load(Ordering::SeqCst), table.count.asks.load(Ordering::SeqCst));
        let server = table.server.take().unwrap();
        server.suspend();
        table.ways[0].let_go();
        let journal = journals(&table.dir).pop().expect("a journal");
        let text = std::fs::read_to_string(&journal).unwrap();
        let entries = text.lines().filter(|l| l.starts_with("E ")).count();
        let snapshot = std::fs::metadata(table.dir.join("room.json")).unwrap().len();
        let shown = table.count.shown.load(Ordering::SeqCst);
        let start = Instant::now();
        let server = Server::resume(Arc::clone(&table.world), None, store(&table.dir), None, None, None).expect("back");
        let resumed = start.elapsed();
        table.ways[0].come_to(&server);
        table.server = Some(server);
        assert!(table.until(|c, _| c.shown.load(Ordering::SeqCst) > shown));
        let live = start.elapsed();
        writeln!(
            std::io::stderr(),
            "MEASURE saved game: turn {turn}, {asks} questions to the person, {entries} entries, journal {} bytes, \
             room.json {snapshot} bytes; resume {resumed:?}, first board or question after {live:?}",
            text.len()
        )
        .unwrap();
        table.finish();
        return;
    }
    panic!("no game got long enough; {said}");
}

// ---- a draft event -----------------------------------------------------------------------------------------------

struct Base {
    world: Arc<World>,
    limited: Arc<Limited>,
}

fn base() -> Option<&'static Base> {
    static B: OnceLock<Option<Base>> = OnceLock::new();
    B.get_or_init(|| {
        let world = world()?;
        let limited = Arc::new(Limited::load(Arc::clone(&world), &res()?));
        limited.set_cubes_dir(folder("cubes"));
        Some(Base { world, limited })
    })
    .as_ref()
}

#[derive(Default)]
struct Got {
    overs: usize,
    last_over: Option<Value>,
    checked: Vec<Checked>,
    gone: Option<String>,
}

/// A person at an event: it answers the games' questions by itself, and picks and builds when it is told to.
struct Person {
    client: Arc<Client>,
    way: Arc<Moving>,
    inbox: Arc<Inbox>,
    got: Arc<Mutex<Got>>,
    hub: Arc<Hub>,
    stop: Arc<AtomicBool>,
    rng: JavaRandom,
}

impl Drop for Person {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// What a person of an ordinary room brings: a deck, and another for after the first game.
#[derive(Default)]
struct Brings {
    deck: Option<String>,
    sideboarded: Option<String>,
}

impl Person {
    fn new(server: &Server, name: &str, seed: u64, mut brings: Brings) -> Self {
        let base = base().unwrap();
        let way = Moving::new(server, name);
        let (tx, events) = mpsc::channel();
        let client =
            Client::start_checking(way.clone() as Arc<dyn Link>, None, Some(Arc::clone(&base.world)), move |ev, _| {
                let _ = tx.send(ev);
            });
        let client = Arc::new(client.expect("a client"));
        let (inbox, got): (Arc<Inbox>, Arc<Mutex<Got>>) = (Arc::default(), Arc::default());
        let stop: Arc<AtomicBool> = Arc::default();
        let (c, i, g, s) = (Arc::clone(&client), Arc::clone(&inbox), Arc::clone(&got), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut brain = rf_app::online::robot::Brain::new(seed);
            let (mut room, mut said, mut last_q) = (None::<rf_app::online::proto::RoomView>, 0, 0);
            while !s.load(Ordering::SeqCst) {
                match events.recv_timeout(Duration::from_millis(30)).ok() {
                    Some(Event::Welcome { .. }) => {
                        if let Some(deck) = &brings.deck {
                            c.deck(deck);
                        }
                    }
                    Some(Event::Verdict { ok: true, .. }) => {
                        c.ready(true);
                    }
                    Some(Event::Limited(state)) => {
                        i.receive(*state);
                    }
                    Some(Event::Ask(ask)) => {
                        let ask: Value = ask;
                        let q = ask["q"].as_u64().unwrap_or(0);
                        if q != last_q {
                            last_q = q;
                            c.answer(q, brain.answer(&ask));
                        }
                    }
                    Some(Event::Room(r)) => room = Some(r),
                    Some(Event::Over(o)) => {
                        let mut g = g.lock().unwrap();
                        if g.last_over.replace(o.clone()).as_ref() != Some(&o) {
                            g.overs += 1;
                            if let Some(text) = brings.sideboarded.take() {
                                c.send(&ToHost::Sideboard { text });
                            }
                        }
                    }
                    Some(Event::Checked(c)) => g.lock().unwrap().checked.push(c),
                    Some(Event::Gone(why) | Event::Closed(why)) => g.lock().unwrap().gone = Some(why),
                    _ => {}
                }
                let between = room.as_ref().is_some_and(|r| {
                    r.phase == "between" && r.you.and_then(|x| r.seats.get(x)).is_some_and(|s| !s.ready && s.deck_ok)
                });
                let overs = g.lock().unwrap().overs;
                if between && overs > said {
                    said = overs;
                    c.ready(true);
                }
            }
        });
        let hub = Hub::new(Arc::clone(&base.limited), PathBuf::new(), Box::new(|| {}));
        Self { client, way, inbox, got, hub, stop, rng: JavaRandom::new(seed as i64) }
    }

    fn screens<T>(&self, f: impl FnOnce(&Screens) -> T) -> T {
        // a person is not faster than this
        std::thread::sleep(Duration::from_millis(45));
        let send = |m: &ToHost| self.client.send(m);
        f(&Screens { hub: &self.hub, inbox: &self.inbox, send: &send })
    }

    fn state(&self) -> Option<State> {
        self.inbox.state()
    }

    /// Picks, builds or says it is ready, whatever there is to do.
    fn act(&mut self) {
        let Some(s) = self.state() else { return };
        let id = event_client::id_of(&s);
        let me = s.you as usize;
        match s.stage {
            Stage::Draft => {
                let n = s.drafting.as_ref().map_or(0, |d| d.pack.len());
                if n > 0 {
                    let at = self.rng.below(n);
                    // the server may be gone while it is said
                    let _ = self.screens(|x| x.pick(&id, at, s.pool.len()));
                }
            }
            Stage::Build | Stage::Rounds if !event_client::playing(&s) && !s.people[me].ready => {
                if s.deck.is_empty() {
                    let Ok(mut deck) = self.screens(|x| x.suggest(&id)) else { return };
                    let cards: usize = deck.main.iter().chain(&deck.commander).map(|l| l.count).sum();
                    if cards < 40 {
                        deck.main.push(Line::new(40 - cards, "Forest"));
                    }
                    let _ = self.screens(|x| x.ready(&id, &deck));
                } else {
                    let _ = self.screens(|x| x.next(&id));
                }
            }
            _ => {}
        }
    }
}

fn go(people: &mut [Person], server: &Server, what: &str, done: impl Fn(&[Person], &Server) -> bool) {
    let end = Instant::now() + Duration::from_secs(600);
    while !done(people, server) {
        let states = || people.iter().map(|p| p.state().map(|s| (s.stage, s.pool.len()))).collect::<Vec<_>>();
        assert!(Instant::now() < end, "never: {what}; {:?}", states());
        for p in people.iter_mut() {
            p.act();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_draft_event_stopped_in_the_draft_in_building_and_in_a_round() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let dir = folder("event");
    let server =
        Server::start(Arc::clone(&base.world), None, config(Kind::Duel, 2, &[], 3, None), None).expect("a room");
    server.lock().auto_next = true;
    server.keep_in(store(&dir));
    let product = base.limited.product("set:KHM").expect("a product");
    let mut plan = product.plans(true).remove(0);
    plan.truncate(1);
    let spec = Spec { draft: true, product, plan, pick_seconds: 0 };
    server.lock().host_event(Arc::clone(&base.limited), spec, 4).expect("an event");
    let mut people = vec![Person::new(&server, "Ann", 1, Brings::default())];
    assert!(wait_for(10, || server.lock().people() == 1));
    people.push(Person::new(&server, "Bo", 2, Brings::default()));
    assert!(wait_for(10, || server.lock().people() == 2));
    for seat in 2..4 {
        server.lock().seat_computer(seat, "Default", None).expect("a computer");
    }
    // nobody is the host's own, so both say that they are ready
    for p in &people {
        p.client.ready(true);
    }
    assert!(wait_for(10, || server.lock().start().is_ok()));
    let ways: Vec<Arc<Moving>> = people.iter().map(|p| Arc::clone(&p.way)).collect();
    let pool = |p: &[Person]| p[0].state().map_or(0, |s| s.pool.len());

    go(&mut people, &server, "some picks", |p, _| pool(p) >= 4);
    let had = people[0].state().unwrap().pool;
    let server = restart(&base.world, server, &dir, Some(Arc::clone(&base.limited)), &ways);
    assert_eq!(server.lock().event_stage(), Some(Stage::Draft));
    go(&mut people, &server, "building", |_, s| s.lock().event_stage() == Some(Stage::Build));
    let now = people[0].state().unwrap().pool;
    let names = |c: &[rf_app::limited::packs::Card]| c.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&now[..had.len()]), names(&had), "the picks are kept");

    let server = restart(&base.world, server, &dir, Some(Arc::clone(&base.limited)), &ways);
    assert_eq!(server.lock().event_stage(), Some(Stage::Build));
    // the decks are sent only now, so that building was not over before the restart
    go(&mut people, &server, "a game", |p, s| {
        s.lock().event_stage() == Some(Stage::Rounds) && p.iter().any(|p| event_client::playing(&p.state().unwrap()))
    });
    std::thread::sleep(Duration::from_millis(400));
    let server = restart(&base.world, server, &dir, Some(Arc::clone(&base.limited)), &ways);
    go(&mut people, &server, "the end", |p, _| p.iter().all(|p| p.state().is_some_and(|s| s.stage == Stage::Over)));
    for p in &people {
        let checked = || p.got.lock().unwrap().checked.clone();
        assert!(wait_for(120, || !checked().is_empty()), "no check");
        let got = p.got.lock().unwrap();
        assert_eq!(got.gone, None);
        assert_eq!(got.checked, [Checked { fine: got.overs as u32, ..Checked::default() }]);
    }
    server.end();
    assert!(!dir.exists());
}

#[test]
fn a_match_of_three_games_with_sideboards_through_restarts() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let dir = folder("duel");
    let server =
        Server::start(Arc::clone(&base.world), None, config(Kind::Duel, 2, &[], 3, None), None).expect("a room");
    server.keep_in(store(&dir));
    server.lock().auto = true;
    let deck = |seed| deck_text(&base.world, Kind::Duel, seed) + "\n[Sideboard]\n1 Wastes\n";
    let mine = deck(1100);
    let brings = Brings { sideboarded: Some(swapped(&mine)), deck: Some(mine) };
    let mut people = vec![Person::new(&server, "Ann", 1, brings)];
    people.push(Person::new(&server, "Bo", 2, Brings { deck: Some(deck(1101)), sideboarded: None }));
    let ways: Vec<Arc<Moving>> = people.iter().map(|p| Arc::clone(&p.way)).collect();
    let overs = |p: &[Person]| p.iter().map(|p| p.got.lock().unwrap().overs).min().unwrap_or(0);

    // as the first game begins, and in it
    go(&mut people, &server, "a game", |_, s| s.lock().phase() == Phase::Playing);
    let server = restart(&base.world, server, &dir, None, &ways);
    std::thread::sleep(Duration::from_millis(300));
    let server = restart(&base.world, server, &dir, None, &ways);
    // between two games, and in the one after it
    go(&mut people, &server, "the second game's end", |p, s| overs(p) >= 2 || s.lock().phase() == Phase::Over);
    let server = restart(&base.world, server, &dir, None, &ways);
    std::thread::sleep(Duration::from_millis(300));
    let server = restart(&base.world, server, &dir, None, &ways);
    go(&mut people, &server, "the match's end", |_, s| s.lock().phase() == Phase::Over);
    for p in &people {
        let checked = || p.got.lock().unwrap().checked.clone();
        assert!(wait_for(120, || !checked().is_empty()), "no check");
        let got = p.got.lock().unwrap();
        assert!(got.overs >= 2, "{}", got.overs);
        assert_eq!(got.checked, [Checked { fine: got.overs as u32, ..Checked::default() }]);
    }
    assert!(journals(&dir).is_empty());
    server.end();
    assert!(!dir.exists());
}

/// A server's table: the program that was not there is nobody's time away, and the table is still its owner's.
#[test]
fn a_server_tables_away_times_begin_anew() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let dir = folder("away");
    let server = Server::start(Arc::clone(&world), None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let owner = [7; 16];
    server.lock().serve_as_table(owner, Duration::from_secs(2));
    server.keep_in(store(&dir));
    let links: Vec<_> = ["Ann", "Bo"].iter().map(|n| server.gateway.memory.join(n)).collect();
    for (i, link) in links.iter().enumerate() {
        let owner = (i == 0).then(|| "07".repeat(16));
        link.send(&proto::write(&ToHost::Hello { token: None, owner, again: false }));
    }
    assert!(wait_for(10, || server.lock().people() == 2 && server.lock().view_of(0).yours));
    links[1].cut_now();
    assert!(wait_for(10, || server.lock().view_of(0).seats[1].removable));
    server.suspend();
    std::thread::sleep(Duration::from_secs(1));
    let server = Server::resume(world, None, store(&dir), None, None, None).expect("back");
    let view = server.lock().view_of(0);
    assert!(view.server && view.yours, "{view:?}");
    assert_eq!(server.lock().owner_token(), Some(owner));
    for seat in &view.seats {
        assert!(seat.away && !seat.removable && seat.away_for.is_some_and(|s| s < 1), "{seat:?}");
    }
    assert!(wait_for(10, || server.lock().view_of(0).seats[1].removable));
    server.end();
    assert!(!dir.exists());
}

/// What a person is told of an event is on disk by then, so that a program that is killed comes back no further behind
/// than they have seen.
#[test]
fn what_is_told_of_an_event_is_on_disk() {
    /// The stages that were told while the disk had another.
    struct Check {
        file: PathBuf,
        told: Mutex<(usize, Vec<String>)>,
    }
    impl Spy for Check {
        fn sent(&self, _: usize, _: &Game, _: &Value, _: &str) {}
        fn event(&self, _: usize, _: &Truth, state: &State) {
            let room = std::fs::read(&self.file).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok());
            let kept = room.map(|r| r["event"]["stage"].clone()).unwrap_or_default();
            let now = serde_json::to_value(state.stage).unwrap_or_default();
            let mut told = self.told.lock().unwrap();
            told.0 += 1;
            if kept != now {
                told.1.push(format!("told {now}, kept {kept}"));
            }
        }
    }

    let Some(base) = base() else { return eprintln!("no cards here") };
    let dir = folder("told");
    let check = Arc::new(Check { file: dir.join("room.json"), told: Mutex::default() });
    let spy: Arc<dyn Spy> = Arc::clone(&check) as Arc<dyn Spy>;
    let server =
        Server::start(Arc::clone(&base.world), None, config(Kind::Duel, 2, &[], 3, Some(spy)), None).expect("a room");
    server.keep_in(store(&dir));
    let product = base.limited.product("set:KHM").expect("a product");
    let mut plan = product.plans(true).remove(0);
    plan.truncate(1);
    let spec = Spec { draft: true, product, plan, pick_seconds: 0 };
    server.lock().host_event(Arc::clone(&base.limited), spec, 4).expect("an event");
    let mut people = vec![Person::new(&server, "Ann", 1, Brings::default())];
    assert!(wait_for(10, || server.lock().people() == 1));
    people.push(Person::new(&server, "Bo", 2, Brings::default()));
    assert!(wait_for(10, || server.lock().people() == 2));
    for seat in 2..4 {
        server.lock().seat_computer(seat, "Default", None).expect("a computer");
    }
    for p in &people {
        p.client.ready(true);
    }
    assert!(wait_for(10, || server.lock().start().is_ok()));
    go(&mut people, &server, "building", |p, _| p.iter().all(|p| p.state().is_some_and(|s| s.stage == Stage::Build)));
    let told = check.told.lock().unwrap();
    assert!(told.0 > 10 && told.1.is_empty(), "{told:?}");
    server.end();
}
