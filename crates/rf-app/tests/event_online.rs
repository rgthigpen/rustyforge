//! Draft and sealed with friends, whole events in memory: robots that pick, build and play through the same functions
//! as the window's commands (`online/event_client.rs`). Every message to every person is read for what they may not
//! know. They need Forge's `res` folder; without it they pass without checking anything.

mod support;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rf_app::decks::Line;
use rf_app::formats::Kind;
use rf_app::limited::Limited;
use rf_app::limited::hub::Hub;
use rf_app::limited::packs::Card;
use rf_app::limited::pods::{self, PodRound};
use rf_app::limited::rounds::{self, Round};
use rf_app::online::client::{Client, Event};
use rf_app::online::event::{Spec, Truth};
use rf_app::online::event_client::{self, Inbox, Screens};
use rf_app::online::event_msg::{Act, DeckSent, Stack, Stage, State};
use rf_app::online::net::{Link, MemLink};
use rf_app::online::proto::{ToClient, ToHost};
use rf_app::online::room::Server;
use rf_app::online::table::Spy;
use rf_app::online::witness::Checked;
use rf_app::world::World;
use rf_engine::rng::JavaRandom;
use rf_engine::{Game, PlayerId};
use rf_net::ClientEvent;
use serde_json::{Value, json};
use support::watchdog::Watchdog;
use support::*;

// ---- what there is -----------------------------------------------------------------------------------------------

struct Base {
    world: Arc<World>,
    /// The host's, with its own cubes.
    limited: Arc<Limited>,
    /// A guest's: it has none of the host's cubes.
    guest: Arc<Limited>,
    cube: String,
}

fn base() -> Option<&'static Base> {
    static B: OnceLock<Option<Base>> = OnceLock::new();
    B.get_or_init(|| {
        let world = world()?;
        let res = res()?;
        let limited = Arc::new(Limited::load(Arc::clone(&world), &res));
        let dir = std::env::temp_dir().join(format!("rustyforge-event-tests-{}", std::process::id()));
        limited.set_cubes_dir(dir.join("cubes"));
        let guest = Arc::new(Limited::load(Arc::clone(&world), &res));
        guest.set_cubes_dir(dir.join("none"));
        // a cube of the host's own
        let mut cube = limited.cube_draft(None, false).expect("a new cube");
        cube.name = "Friends' cube".into();
        let copy = limited.cube_draft(Some("cube:Cube Tutor 360 Pauper"), true).expect("a copy");
        cube.main = copy.main.into_iter().take(200).collect();
        let cube = limited.save_cube(&cube).expect("saved");
        Some(Base { world, limited, guest, cube })
    })
    .as_ref()
}

fn hub_of(limited: &Arc<Limited>) -> Arc<Hub> {
    Hub::new(Arc::clone(limited), PathBuf::new(), Box::new(|| {}))
}

// ---- what may be known -------------------------------------------------------------------------------------------

const BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

/// Every card that a message names or shows which the person may not know of.
fn told_too_much(limited: &Limited, people: &[String], truth: &Truth, message: &Value) -> Vec<String> {
    let printing = |c: &Card| (c.name.clone(), c.set.clone(), c.number.clone());
    let mut mine: Vec<Card> = truth.pack.clone();
    mine.extend(truth.pool.iter().cloned());
    mine.extend(truth.public.iter().cloned());
    mine.extend(limited.free_commander_cards(&truth.pool, false));
    let printings: HashSet<_> = mine.iter().map(printing).collect();
    let mut names: HashSet<&str> = mine.iter().map(|c| c.name.as_str()).collect();
    // a deck goes by the short name of its commander, which may be another card's whole name: "Lyna, Veil of Vengeance"
    names.extend(mine.iter().filter_map(|c| c.name.split_once(',')).map(|(short, _)| short));
    let world = &base().unwrap().world;
    static CARDS: OnceLock<HashSet<String>> = OnceLock::new();
    let cards = CARDS.get_or_init(|| world.cards.all.iter().map(|c| c.name.clone()).collect());
    let mut bad = Vec::new();
    let mut walk = vec![message];
    while let Some(v) = walk.pop() {
        match v {
            Value::Object(m) => {
                if let (Some(Value::String(name)), Some(Value::String(set)), Some(Value::String(number))) =
                    (m.get("name"), m.get("set"), m.get("number"))
                    && !BASICS.contains(&name.as_str())
                    && !printings.contains(&(name.clone(), set.clone(), number.clone()))
                {
                    bad.push(format!("a printing of another: {name} {set} {number}"));
                }
                walk.extend(m.values());
            }
            Value::Array(a) => walk.extend(a),
            Value::String(s)
                if cards.contains(s)
                    && !names.contains(s.as_str())
                    && !BASICS.contains(&s.as_str())
                    && !people.contains(s) =>
            {
                bad.push(format!("a card's name: {s}"));
            }
            _ => {}
        }
    }
    bad
}

const PEOPLE: [&str; 8] = ["Ann", "Bo", "Cy", "Di", "Ed", "Flo", "Gus", "Hal"];

fn names_said() -> Vec<String> {
    PEOPLE.iter().chain(rf_app::limited::hub::NAMES.iter()).map(|s| (*s).to_owned()).collect()
}

/// Reads what the event tells each person, as it is made.
struct Reader {
    limited: Arc<Limited>,
    bad: Mutex<Vec<String>>,
    /// Every message that was read: one that a person gets and that is not here went round the reading.
    read: Mutex<HashSet<String>>,
    /// A message and what was true, kept to see that the reading finds what is put into it.
    kept: Mutex<Option<(Truth, State)>>,
}

impl Spy for Reader {
    fn sent(&self, _: usize, _: &Game, _: &Value, _: &str) {}

    fn event(&self, seat: usize, truth: &Truth, state: &State) {
        let message = serde_json::to_value(state).unwrap();
        for b in told_too_much(&self.limited, &names_said(), truth, &message) {
            self.bad.lock().unwrap().push(format!("seat {seat}, {:?}: {b}", state.stage));
        }
        self.read.lock().unwrap().insert(message.to_string());
        let mut kept = self.kept.lock().unwrap();
        if kept.is_none() && !state.pool.is_empty() && state.drafting.is_some() {
            let copy = Truth { pack: truth.pack.clone(), pool: truth.pool.clone(), public: truth.public.clone() };
            *kept = Some((copy, state.clone()));
        }
    }
}

// ---- a person ----------------------------------------------------------------------------------------------------

/// A way to the host that keeps every message that came.
struct Tap {
    inner: Arc<dyn Link>,
    raw: Arc<Mutex<Vec<String>>>,
}

impl Link for Tap {
    fn send(&self, bytes: &[u8]) -> bool {
        self.inner.send(bytes)
    }

    fn events(&self) -> Option<Receiver<ClientEvent>> {
        let from = self.inner.events()?;
        let (tx, rx) = mpsc::channel();
        let raw = Arc::clone(&self.raw);
        std::thread::spawn(move || {
            for ev in from {
                if let ClientEvent::Message(bytes) = &ev {
                    raw.lock().unwrap().push(String::from_utf8_lossy(bytes).into_owned());
                }
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
        Some(rx)
    }

    fn leave(&self) {
        self.inner.leave();
    }

    fn cut(&self) {
        self.inner.cut();
    }
}

#[derive(Default)]
struct Got {
    token: String,
    spectated: Vec<Value>,
    spectating: Vec<(u32, bool)>,
    gone: Option<String>,
    overs: usize,
    /// Questions and boards of games.
    shown: usize,
    checked: Vec<Checked>,
}

struct Robot {
    client: Arc<Client>,
    /// Only for a person in memory.
    memory: Option<Arc<MemLink>>,
    inbox: Arc<Inbox>,
    got: Arc<Mutex<Got>>,
    raw: Arc<Mutex<Vec<String>>>,
    hub: Arc<Hub>,
    /// Picks nothing, builds nothing and answers nothing while set.
    hold: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    rng: JavaRandom,
}

impl Drop for Robot {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Robot {
    fn over(link: Arc<dyn Link>, memory: Option<Arc<MemLink>>, seed: u64, token: Option<String>, host: bool) -> Self {
        let base = base().unwrap();
        let raw = Arc::new(Mutex::new(Vec::new()));
        let tap = Arc::new(Tap { inner: link, raw: Arc::clone(&raw) });
        let (tx, events) = mpsc::channel();
        let client =
            Client::start_checking(tap as Arc<dyn Link>, token, Some(Arc::clone(&base.world)), move |ev, _| {
                let _ = tx.send(ev);
            });
        let client = Arc::new(client.expect("a client"));
        let inbox = Arc::new(Inbox::default());
        let got = shared(Got::default());
        let (hold, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (c, i, g, h, s) =
            (Arc::clone(&client), Arc::clone(&inbox), Arc::clone(&got), Arc::clone(&hold), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut brain = rf_app::online::robot::Brain::new(seed);
            let mut pending: Option<Value> = None;
            let (mut room, mut said) = (None::<rf_app::online::proto::RoomView>, 0);
            while !s.load(Ordering::SeqCst) {
                match events.recv_timeout(Duration::from_millis(30)).ok() {
                    Some(Event::Welcome { token, .. }) => g.lock().unwrap().token = token,
                    Some(Event::Limited(state)) => {
                        i.receive(*state);
                    }
                    Some(Event::Ask(ask)) => {
                        g.lock().unwrap().shown += 1;
                        pending = Some(ask);
                    }
                    Some(Event::Watch(_)) => g.lock().unwrap().shown += 1,
                    Some(Event::Room(r)) => room = Some(r),
                    Some(Event::Over(_)) => {
                        pending = None;
                        g.lock().unwrap().overs += 1;
                    }
                    Some(Event::Spectating { id, on, .. }) => g.lock().unwrap().spectating.push((id, on)),
                    Some(Event::Checked(c)) => g.lock().unwrap().checked.push(c),
                    Some(Event::Spectated(v)) => g.lock().unwrap().spectated.push(v),
                    Some(Event::Gone(why) | Event::Closed(why)) => g.lock().unwrap().gone = Some(why),
                    _ => {}
                }
                if !h.load(Ordering::SeqCst)
                    && let Some(ask) = pending.take()
                {
                    c.answer(ask["q"].as_u64().unwrap_or(0), brain.answer(&ask));
                }
                // ready for the next game of a match, once for each game that was played
                let between = room.as_ref().is_some_and(|r| {
                    r.phase == "between" && r.you.and_then(|x| r.seats.get(x)).is_some_and(|s| !s.ready && s.deck_ok)
                });
                let overs = g.lock().unwrap().overs;
                if between && overs > said && !h.load(Ordering::SeqCst) {
                    said = overs;
                    c.ready(true);
                }
            }
        });
        let hub = hub_of(if host { &base.limited } else { &base.guest });
        Self { client, memory, inbox, got, raw, hub, hold, stop, rng: JavaRandom::new(seed as i64) }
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

    fn now(&self) -> State {
        self.state().expect("an event")
    }

    fn id(&self) -> String {
        event_client::id_of(&self.now())
    }

    fn me(&self) -> usize {
        self.now().you as usize
    }

    fn pick(&mut self) -> bool {
        let Some(s) = self.state().filter(|s| s.stage == Stage::Draft) else { return false };
        let n = s.drafting.as_ref().map_or(0, |d| d.pack.len());
        if n == 0 {
            return false;
        }
        let at = self.rng.below(n);
        let id = event_client::id_of(&s);
        self.screens(|x| x.pick(&id, at, s.pool.len())).expect("a pick");
        true
    }

    /// A deck of the pool that may be played.
    fn deck(&self) -> rf_app::builder::Draft {
        let id = self.id();
        let mut deck = self.screens(|x| x.suggest(&id)).expect("a deck");
        let cards: usize = deck.main.iter().chain(&deck.commander).map(|l| l.count).sum();
        if cards < 40 {
            deck.main.push(Line::new(40 - cards, "Forest"));
        }
        deck
    }

    fn ready(&self) -> Result<Value, String> {
        let s = self.now();
        let id = self.id();
        if s.deck.is_empty() {
            let deck = self.deck();
            self.screens(|x| x.ready(&id, &deck))
        } else {
            self.screens(|x| x.next(&id))
        }
    }

    fn is_ready(&self) -> bool {
        self.now().people[self.me()].ready
    }

    /// Does what there is to do.
    fn act(&mut self) {
        if self.hold.load(Ordering::SeqCst) {
            return;
        }
        let Some(s) = self.state() else { return };
        match s.stage {
            Stage::Draft => {
                self.pick();
            }
            Stage::Build | Stage::Rounds if !event_client::playing(&s) && !self.is_ready() => {
                // the round may begin while it is said
                let _ = self.ready();
            }
            _ => {}
        }
    }

    /// Leaves the room: nothing more comes.
    fn quit(&self) {
        self.holds(true);
        self.got.lock().unwrap().gone = Some("left".into());
        self.client.leave();
    }

    fn holds(&self, on: bool) {
        self.hold.store(on, Ordering::SeqCst);
    }

    fn token(&self) -> String {
        self.got.lock().unwrap().token.clone()
    }
}

// ---- an event ----------------------------------------------------------------------------------------------------

struct Setup<'a> {
    product: &'a str,
    draft: bool,
    people: usize,
    computers: usize,
    /// How many of the product's packs, to keep it short; all if 0.
    packs: usize,
    seconds: u64,
    seed: u64,
}

impl Default for Setup<'_> {
    fn default() -> Self {
        Setup { product: "set:KHM", draft: true, people: 2, computers: 0, packs: 1, seconds: 0, seed: 1 }
    }
}

struct Party {
    server: Server,
    robots: Vec<Robot>,
    reader: Arc<Reader>,
}

impl Party {
    /// The room, with everybody in it, not started. The first person is the host's own.
    fn gather(setup: &Setup) -> Self {
        let base = base().unwrap();
        let reader = Arc::new(Reader {
            limited: Arc::clone(&base.limited),
            bad: Mutex::default(),
            read: Mutex::default(),
            kept: Mutex::default(),
        });
        let spy: Arc<dyn Spy> = reader.clone();
        let server = Server::start(Arc::clone(&base.world), None, config(Kind::Duel, 2, &[], 3, Some(spy)), None)
            .expect("a room");
        server.lock().auto_next = true;
        let product = base.limited.product(if setup.product == "own" { &base.cube } else { setup.product });
        let product = product.expect("a product");
        let mut plan = product.plans(setup.draft).remove(0);
        if setup.packs > 0 {
            plan.truncate(setup.packs);
        }
        let spec = Spec { draft: setup.draft, product, plan, pick_seconds: setup.seconds };
        let seats = setup.people + setup.computers;
        server.lock().host_event(Arc::clone(&base.limited), spec, seats).expect("an event");
        let mut robots = vec![Robot::over(server.join_host(PEOPLE[0]), None, setup.seed, None, true)];
        assert!(wait_for(10, || server.lock().people() == 1));
        for (i, name) in PEOPLE.iter().enumerate().take(setup.people).skip(1) {
            let link = Arc::new(server.gateway.memory.join(name));
            robots.push(Robot::over(link.clone(), Some(link), setup.seed * 10 + i as u64, None, false));
            assert!(wait_for(10, || server.lock().people() == i + 1));
        }
        for seat in setup.people..seats {
            server.lock().seat_computer(seat, "Default", None).expect("a computer");
        }
        Self { server, robots, reader }
    }

    fn start(setup: &Setup) -> Self {
        let party = Self::gather(setup);
        assert!(party.server.lock().start().is_err() || setup.people == 1, "not before the others are ready");
        for r in &party.robots[1..] {
            r.client.ready(true);
        }
        assert!(wait_for(10, || party.server.lock().start().is_ok()), "started");
        assert!(party.wait(20, |p| p.robots.iter().all(|r| r.state().is_some())));
        party
    }

    fn wait(&self, secs: u64, ok: impl Fn(&Party) -> bool) -> bool {
        wait_for(secs, || ok(self))
    }

    /// Everybody does what there is to do until `done`.
    fn go(&mut self, secs: u64, what: &str, done: impl Fn(&Party) -> bool) {
        let end = Instant::now() + Duration::from_secs(secs);
        while !done(self) {
            assert!(Instant::now() < end, "never: {what}; {:#?}", self.summary());
            for r in &mut self.robots {
                r.act();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Everybody who does not hold picks until the draft is over; nobody says anything about a deck.
    fn draft_out(&mut self, secs: u64) {
        let end = Instant::now() + Duration::from_secs(secs);
        while self.stage() == Stage::Draft {
            assert!(Instant::now() < end, "the draft did not end: {:#?}", self.summary());
            for r in &mut self.robots {
                if !r.hold.load(Ordering::SeqCst) {
                    r.pick();
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // and everybody has heard of it
        let heard = |r: &Robot| r.got.lock().unwrap().gone.is_some() || r.hold.load(Ordering::SeqCst);
        assert!(
            self.wait(20, |p| p.robots.iter().all(|r| heard(r) || r.state().is_some_and(|s| s.stage != Stage::Draft)))
        );
    }

    fn summary(&self) -> Vec<String> {
        let line = |r: &Robot| {
            r.state().map_or_else(String::new, |s| {
                let ready: Vec<bool> = s.people.iter().map(|p| p.ready).collect();
                let pack = s.drafting.as_ref().map_or(0, |d| d.pack.len());
                format!("{:?} you {} pool {} pack {pack} ready {ready:?} {:?}", s.stage, s.you, s.pool.len(), s.table)
            })
        };
        self.robots.iter().map(line).collect()
    }

    fn stage(&self) -> Stage {
        self.server.lock().event_stage().expect("begun")
    }

    fn everybody_sees(&self, stage: Stage) -> bool {
        self.robots.iter().all(|r| r.got.lock().unwrap().gone.is_some() || r.state().is_some_and(|s| s.stage == stage))
    }

    fn played(&self) -> usize {
        let (rounds, pods) = self.server.lock().event_rounds();
        rounds.len().max(pods.len())
    }

    /// Plays to the end.
    fn finish(&mut self) {
        self.go(900, "the end", |p| p.everybody_sees(Stage::Over));
    }

    /// Nobody was told anything that is not theirs, and everything that came was read.
    fn sound(&self) {
        assert_eq!(*self.reader.bad.lock().unwrap(), Vec::<String>::new());
        let base = base().unwrap();
        let read = self.reader.read.lock().unwrap();
        for r in &self.robots {
            let mut over = false;
            for text in r.raw.lock().unwrap().iter() {
                let message: ToClient = serde_json::from_str(text).expect("a message");
                let mut v: Value = serde_json::from_str(text).unwrap();
                match message {
                    ToClient::Event { event } => {
                        let said = serde_json::to_value(&*event).unwrap().to_string();
                        assert!(read.contains(&said), "a message about the event that was not read");
                        over |= event.stage == Stage::Over;
                    }
                    // the records of the games have everybody's deck
                    ToClient::Proof { .. } => assert!(over, "a record before the event was over"),
                    // what is sent in a game is read by `leaks.rs`, which plays the same matches
                    _ => {
                        let t = v["t"].as_str().unwrap_or_default().to_owned();
                        if ["ask", "watch", "over", "log", "spectated", "absent", "undo"].contains(&t.as_str()) {
                            continue;
                        }
                        // a computer's avatar is a card's art, which everybody sees
                        for seat in v.pointer_mut("/seats").and_then(Value::as_array_mut).into_iter().flatten() {
                            seat["avatar"] = Value::Null;
                        }
                        // the picture on the pack that is opened may be a card's
                        if let Some(l) = v.pointer_mut("/limited") {
                            l["pack"] = Value::Null;
                        }
                        let nothing = Truth { pack: Vec::new(), pool: Vec::new(), public: Vec::new() };
                        let bad = told_too_much(&base.limited, &names_said(), &nothing, &v);
                        assert_eq!(bad, Vec::<String>::new(), "{t}: {text}");
                    }
                }
            }
        }
    }

    /// Everybody's program has played all of its games again, and found them as they were shown.
    fn fair(&self) {
        for r in &self.robots {
            let got = |r: &Robot| r.got.lock().unwrap().gone.is_some() || !r.got.lock().unwrap().checked.is_empty();
            assert!(wait_for(120, || got(r)), "no check for {}", r.me());
            let got = r.got.lock().unwrap();
            if got.gone.is_none() {
                assert_eq!(got.checked, [Checked { fine: got.overs as u32, ..Checked::default() }], "{}", r.me());
            }
        }
    }

    /// The results are what the standings say, for every person.
    fn results_fit(&self) {
        let (rounds, pods) = self.server.lock().event_rounds();
        for r in &self.robots {
            if r.got.lock().unwrap().gone.is_some() {
                continue;
            }
            let id = r.id();
            let view = r.screens(|x| x.rounds(&id)).expect("the rounds");
            let n = r.now().people.len();
            let standing = view["standings"].as_array().unwrap();
            if pods.is_empty() {
                assert!(rounds.iter().all(Round::all_done));
                for (s, v) in rounds::standings(n, &rounds).iter().zip(standing) {
                    assert_eq!((v["seat"].as_u64(), v["won"].as_u64()), (Some(s.seat as u64), Some(u64::from(s.won))));
                }
            } else {
                assert!(pods.iter().all(PodRound::all_done));
                for (s, v) in pods::standings(n, &pods).iter().zip(standing) {
                    assert_eq!(
                        (v["seat"].as_u64(), v["points"].as_u64()),
                        (Some(s.seat as u64), Some(u64::from(s.points)))
                    );
                }
            }
        }
    }
}

/// Every match that was played was won by two games, or forfeited to the one who stayed.
fn whole_matches(rounds: &[Round]) {
    for m in rounds.iter().flat_map(|r| &r.matches) {
        assert!(m.done, "{m:?}");
        assert!(m.wins[0].max(m.wins[1]) <= 2 && m.wins[0] + m.wins[1] <= 3, "{m:?}");
    }
}

// ---- whole events ------------------------------------------------------------------------------------------------

#[test]
fn two_friends_draft_build_and_play_three_rounds() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { packs: 0, ..Setup::default() });
    party.finish();
    let (rounds, _) = party.server.lock().event_rounds();
    assert_eq!(rounds.len(), 3);
    whole_matches(&rounds);
    // three packs, all of each
    let pool = party.robots[0].now().pool.len();
    assert!(pool >= 36 && party.robots[1].now().pool.len() == pool, "{pool}");
    party.results_fit();
    party.fair();
    party.sound();
    // the reading finds what is put into a message on purpose: a card of another's, a name of one in a text
    let (truth, state) = party.reader.kept.lock().unwrap().take().expect("a message of the draft");
    let limited = &base().unwrap().limited;
    let clean = serde_json::to_value(&state).unwrap();
    assert!(told_too_much(limited, &names_said(), &truth, &clean).is_empty());
    let others: Vec<Card> = party.robots.iter().flat_map(|r| r.now().pool).collect();
    let known: HashSet<&str> = truth.pool.iter().chain(&truth.pack).map(|c| c.name.as_str()).collect();
    let secret = others.iter().find(|c| !known.contains(c.name.as_str()) && !BASICS.contains(&c.name.as_str()));
    let secret = secret.expect("a card that they do not know of");
    let mut leaked = state.clone();
    leaked.pool.push(secret.clone());
    assert!(!told_too_much(limited, &names_said(), &truth, &serde_json::to_value(&leaked).unwrap()).is_empty());
    let mut said = state.clone();
    said.refused = Some(secret.name.clone());
    assert!(!told_too_much(limited, &names_said(), &truth, &serde_json::to_value(&said).unwrap()).is_empty());
}

#[test]
fn five_friends_and_three_computers_draft() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { people: 5, computers: 3, seed: 2, ..Setup::default() });
    party.go(300, "the first round", |p| p.played() == 1);
    // two of the matches are of people against people, and no computer plays one while a person can
    let (rounds, _) = party.server.lock().event_rounds();
    let computer: Vec<bool> = party.robots[0].now().people.iter().map(|p| p.computer).collect();
    let both = rounds[0].matches.iter().filter(|m| !computer[m.a] && m.b.is_some_and(|b| !computer[b])).count();
    assert_eq!(both, 2);
    party.finish();
    let (rounds, _) = party.server.lock().event_rounds();
    assert_eq!(rounds.len(), 3);
    whole_matches(&rounds);
    party.results_fit();
    party.fair();
    party.sound();
}

#[test]
fn eight_friends_draft() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { people: 8, seed: 3, ..Setup::default() });
    party.finish();
    let (rounds, _) = party.server.lock().event_rounds();
    assert_eq!(rounds.len(), 3);
    assert!(rounds.iter().all(|r| r.matches.len() == 4));
    whole_matches(&rounds);
    party.results_fit();
    party.fair();
    party.sound();
}

#[test]
fn sealed_skips_the_draft() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party =
        Party::start(&Setup { draft: false, people: 3, computers: 1, packs: 0, seed: 4, ..Setup::default() });
    assert_eq!(party.stage(), Stage::Build);
    assert!(party.robots.iter().all(|r| r.now().pool.len() > 60));
    party.finish();
    party.results_fit();
    party.fair();
    party.sound();
}

#[test]
fn a_commander_draft_of_six_plays_at_tables() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let Some(product) = base.limited.products().iter().find(|p| p.commander && p.draft_packs > 0).map(|p| p.id.clone())
    else {
        panic!("no commander product")
    };
    let setup = Setup { product: &product, people: 5, computers: 1, packs: 0, seed: 5, ..Setup::default() };
    let mut party = Party::start(&setup);
    // Once their match has begun nothing is said about a deck for the first one, whose answers in the game go on: so
    // they are never ready for the second round before the test says it, and it cannot begin while their deck is changed.
    // Their match is over when they have heard of it: the server has it before they do, and somebody who has not heard
    // looks done with a match that is still to come.
    // They are the first who plays and has drafted another commander: what is in the packs is chance, and a pool can
    // have a single one.
    let named = |cards: &[Card]| cards.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    let others = |s: &State| {
        let old = named(&s.deck_commanders);
        base.limited.commander_choices(&s.pool).leaders.iter().any(|l| !old.contains(&l.card.name))
    };
    let who = std::cell::Cell::new(None);
    party.go(600, "the match of somebody with another commander", |p| {
        let theirs = |r: &Robot| r.state().is_some_and(|s| event_client::playing(&s) && others(&s));
        who.set(p.robots.iter().position(theirs));
        who.get().is_some()
    });
    let who = who.get().expect("somebody");
    let done = |p: &Party| {
        let s = p.robots[who].now();
        !s.table.pods.is_empty() && !event_client::playing(&s)
    };
    let end = Instant::now() + Duration::from_secs(600);
    while !done(&party) {
        assert!(Instant::now() < end, "never: their own game; {:#?}", party.summary());
        for (_, r) in party.robots.iter_mut().enumerate().filter(|(i, _)| *i != who) {
            r.act();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    party.robots[who].holds(true);
    party.go(600, "the first round", |p| p.played() == 1);
    // people sit together as far as the tables allow
    let (_, pods) = party.server.lock().event_rounds();
    let computer: Vec<bool> = party.robots[who].now().people.iter().map(|p| p.computer).collect();
    let sizes: Vec<usize> = pods[0].tables.iter().map(|t| t.seats.iter().filter(|s| !computer[**s]).count()).collect();
    assert_eq!(sizes, [3, 2]);
    // a commander that is changed for the next round is nobody else's to know before it begins
    let you = party.robots[who].me();
    let old = named(&party.robots[who].now().deck_commanders);
    let pool = party.robots[who].now().pool;
    let r = &party.robots[who];
    let id = r.id();
    let mut tried = Vec::new();
    let changed = base.limited.commander_choices(&pool).leaders.iter().any(|other| {
        if old.contains(&other.card.name) {
            return false;
        }
        let deck = r.screens(|x| x.suggest(&id)).expect("a deck");
        let led = r.screens(|x| x.lead(&id, &other.card.name, Some(&deck))).expect("another leads");
        let led: rf_app::builder::Draft = serde_json::from_value(led).expect("a deck");
        r.screens(|x| x.save_deck(&id, &led)).expect("saved");
        r.screens(|x| x.build(&id)).expect("the deck");
        let s = r.now();
        let got = named(&s.deck_commanders);
        tried.push(format!(
            "{}: asked {:?}, got {got:?}, refused {:?}, playing {}",
            other.card.name,
            led.commander,
            s.refused,
            event_client::playing(&s)
        ));
        got != old
    });
    assert!(changed, "a pool of three packs has another commander beside {old:?}: {tried:#?}");
    let new = named(&party.robots[who].now().deck_commanders);
    std::thread::sleep(Duration::from_millis(600));
    for r in &party.robots {
        assert_eq!(named(&r.now().table.commanders[you]), old, "{}", r.me());
    }
    let deck = party.robots[who].screens(|x| x.suggest(&id)).expect("a deck round the new one");
    party.robots[who].screens(|x| x.ready(&id, &deck)).expect("ready with it");
    party.robots[who].holds(false);
    party.go(900, "the second round", |p| p.played() == 2);
    assert!(party.wait(10, |p| p.robots.iter().all(|r| named(&r.now().table.commanders[you]) == new)), "{new:?}");
    party.go(1500, "the end", |p| p.everybody_sees(Stage::Over));
    party.results_fit();
    party.fair();
    party.sound();
}

#[test]
fn friends_draft_the_hosts_own_cube() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { product: "own", packs: 1, seed: 6, ..Setup::default() });
    party.finish();
    party.results_fit();
    party.fair();
    party.sound();
}

// ---- leaving, being away, coming back ----------------------------------------------------------------------------

#[test]
fn who_leaves_is_skipped_and_forfeits_and_no_computer_takes_the_seat() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { people: 6, seed: 7, ..Setup::default() });
    let seat = |p: &Party, r: usize| p.robots[r].me();
    // in the draft, building, in a match, and between two rounds
    let drafting = seat(&party, 5);
    party.robots[5].holds(true);
    party.go(60, "picks", |p| !p.robots[0].now().pool.is_empty());
    party.robots[5].quit();
    party.draft_out(120);
    let s = party.robots[0].now();
    assert!(s.people[drafting].left && !s.people[drafting].computer);
    let building = seat(&party, 4);
    party.robots[4].holds(true);
    for r in &party.robots[..4] {
        r.ready().expect("ready");
    }
    assert_eq!(party.stage(), Stage::Build, "waits for the one who builds");
    party.robots[4].quit();
    assert!(party.wait(30, |p| p.played() == 1));
    let (rounds, _) = party.server.lock().event_rounds();
    assert!(rounds[0].matches.iter().all(|m| m.a != drafting && m.b != Some(drafting)));
    assert!(rounds[0].matches.iter().all(|m| m.a != building && m.b != Some(building)));
    // in a match: the one across has it
    let playing = seat(&party, 3);
    party.robots[3].holds(true);
    let across = rounds[0].matches.iter().find_map(|m| m.against(playing)).flatten().expect("a foe");
    party.robots[3].quit();
    party.go(300, "the first round over", |p| p.server.lock().event_rounds().0[0].all_done());
    let m = party.server.lock().event_rounds().0[0].matches.iter().find(|m| m.against(across).is_some()).cloned();
    let m = m.unwrap();
    let wins = if m.a == across { m.wins } else { [m.wins[1], m.wins[0]] };
    assert!(wins[0] == 2 && wins[1] < 2, "{m:?}");
    // between two rounds
    let between = seat(&party, 2);
    party.robots[2].quit();
    party.go(300, "the second round", |p| p.played() >= 2);
    let (rounds, _) = party.server.lock().event_rounds();
    assert!(rounds[1].matches.iter().all(|m| m.a != between && m.b != Some(between) && m.against(playing).is_none()));
    party.finish();
    let s = party.robots[0].now();
    for gone in [drafting, building, playing, between] {
        assert!(s.people[gone].left && !s.people[gone].computer);
    }
    party.results_fit();
    party.fair();
    party.sound();
}

#[test]
fn the_event_ends_when_one_is_left() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let party = Party::start(&Setup { seed: 8, ..Setup::default() });
    party.robots[1].quit();
    assert!(party.wait(20, |p| p.robots[0].now().stage == Stage::Over));
    assert!(party.robots[0].now().people[1].left);
    party.sound();
}

#[test]
fn somebody_away_is_waited_for_and_comes_back_in_every_part() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { people: 3, seed: 9, ..Setup::default() });
    // cut off in the draft, without a limit: their pick is waited for
    let away = party.robots[2].me();
    party.robots[2].holds(true);
    party.robots[2].memory.as_ref().unwrap().cut_now();
    for _ in 0..6 {
        party.robots[0].pick();
        party.robots[1].pick();
    }
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(party.stage(), Stage::Draft);
    assert!(party.robots[0].now().people[away].away);
    party.robots[2].memory.as_ref().unwrap().restore();
    party.robots[2].holds(false);
    party.draft_out(120);
    // the app is closed and opened again while building: the pool is there
    assert!(party.wait(10, |p| p.robots[2].now().stage == Stage::Build));
    let pool = party.robots[2].now().pool.len();
    let back = |party: &mut Party, at: usize| {
        let token = party.robots[at].token();
        let old = party.robots[at].memory.clone().expect("in memory");
        old.cut_now();
        let link = Arc::new(party.server.gateway.memory.join(PEOPLE[at]));
        let new = Robot::over(link.clone(), Some(link), 100 + at as u64, Some(token), false);
        party.robots[at] = new;
        assert!(party.wait(20, |p| p.robots[at].state().is_some()), "came back");
    };
    back(&mut party, 2);
    assert_eq!(party.robots[2].now().pool.len(), pool);
    party.robots[2].ready().expect("acts after coming back");
    // ready said by the others, the third's deck opened again: waits
    party.robots[0].ready().expect("ready");
    party.robots[1].ready().expect("ready");
    assert!(party.wait(20, |p| p.played() == 1));
    // in a match
    party.go(120, "a game", |p| p.robots.iter().any(|r| event_client::playing(&r.now())));
    let who = (1..3).find(|i| event_client::playing(&party.robots[*i].now())).expect("a friend who plays");
    back(&mut party, who);
    let now = party.robots[who].now();
    assert!(event_client::playing(&now));
    // the first word of the event: the match was on, and what it asks may be there already
    let inbox = Inbox::default();
    let first = inbox.receive(now.clone());
    assert!(first["begins"] == true && first["back"] == true);
    assert!(inbox.receive(now)["begins"] == false);
    party.finish();
    back(&mut party, 1);
    assert_eq!(party.robots[1].now().stage, Stage::Over);
    party.results_fit();
    // the first was there all the time; a program that was opened again in between has not seen all of it
    assert!(party.wait(120, |p| !p.robots[0].got.lock().unwrap().checked.is_empty()));
    for r in &party.robots {
        assert!(r.got.lock().unwrap().checked.iter().all(|c| c.wrong.is_empty()), "{}", r.me());
    }
}

#[test]
fn with_a_time_limit_the_game_picks_for_who_does_not() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { people: 3, seconds: 2, seed: 10, ..Setup::default() });
    party.robots[2].holds(true);
    party.robots[1].holds(true);
    party.robots[1].memory.as_ref().unwrap().cut_now();
    assert!(party.wait(10, |p| p.robots[2].now().drafting.is_some_and(|d| !d.pack.is_empty())));
    let before = party.robots[2].now().pool.len();
    // another's picks do not give more time
    let at = Instant::now();
    party.robots[0].pick();
    assert!(party.wait(20, |p| p.robots[2].now().pool.len() > before), "the game picked");
    assert!(at.elapsed() < Duration::from_secs(6), "{:?}", at.elapsed());
    // a pick of the pack that is gone takes nothing from the next one, and is no offence
    let got = party.robots[2].now().pool.len();
    let r = &party.robots[2];
    let seq = r.inbox.next_seq();
    r.client.send(&ToHost::Event { seq, act: Act::Pick { pick: before as u32, index: 0 } });
    let after = r.inbox.answered(seq).expect("an answer");
    assert_eq!(after.pool.len(), got);
    // the same from a window that still shows the old pack
    let id = r.id();
    r.screens(|x| x.pick(&id, 0, before)).expect("no error");
    assert_eq!(r.now().pool.len(), got);
    assert!(party.server.lock().people() == 3);
    // and the draft ends without the two
    party.draft_out(120);
    assert!(party.wait(10, |p| p.robots[2].now().stage == Stage::Build), "{:?}", party.summary());
    let pool = party.robots[2].now().pool.len();
    assert_eq!(pool, party.robots[0].now().pool.len());
    party.sound();
}

// ---- readiness, and what is not allowed --------------------------------------------------------------------------

#[test]
fn a_round_starts_only_when_everybody_is_ready() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { draft: false, people: 3, packs: 0, seed: 11, ..Setup::default() });
    let [a, b, c] = [0, 1, 2].map(|i| party.robots[i].me());
    let still = |p: &Party| {
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(p.stage(), Stage::Build);
    };
    party.robots[0].ready().expect("ready");
    party.robots[1].ready().expect("ready");
    still(&party);
    // the deck opened again takes it back
    let id = party.robots[1].id();
    party.robots[1].screens(|x| x.build(&id)).expect("the deck");
    assert!(party.wait(10, |p| !p.robots[0].now().people[b].ready));
    party.robots[2].ready().expect("ready");
    still(&party);
    // saving the deck as it is takes nothing back
    let deck = party.robots[0].deck();
    let id0 = party.robots[0].id();
    party.robots[0].screens(|x| x.save_deck(&id0, &deck)).expect("saved");
    std::thread::sleep(Duration::from_millis(300));
    assert!(party.robots[0].now().people[a].ready);
    // away holds the round up, ready or not
    party.robots[2].memory.as_ref().unwrap().cut_now();
    party.robots[1].ready().expect("ready");
    still(&party);
    assert!(party.wait(10, |p| p.robots[0].now().people[c].away));
    // until the host takes them out
    party.server.lock().remove_event_person(c).expect("removed");
    assert!(party.wait(20, |p| p.stage() == Stage::Rounds));
    let (rounds, _) = party.server.lock().event_rounds();
    assert!(rounds[0].matches.iter().all(|m| m.a != c && m.b != Some(c)));
    // and the same between two rounds
    party.go(300, "the first round over", |p| {
        p.robots[..2].iter().all(|r| !event_client::playing(&r.now())) && p.played() == 1 || p.played() > 1
    });
    party.finish();
    party.sound();
}

/// The main deck of this name in the record of each game that `robot` was sent, in the order of the deals.
fn decks_played(robot: &Robot, name: &str) -> Vec<Vec<String>> {
    let mut all: Vec<(u32, Vec<String>)> = Vec::new();
    for text in robot.raw.lock().unwrap().iter() {
        let Ok(ToClient::Proof { proof, .. }) = serde_json::from_str(text) else { continue };
        let terms: rf_app::online::deal::Terms = serde_json::from_str(&proof.terms).expect("terms");
        let deck = terms.seats.into_iter().find(|s| s.name == name).expect("a seat").deck;
        all.push((proof.deal, names_of(deck.main.iter().map(|l| (l.name.as_str(), l.count)))));
    }
    all.sort();
    all.into_iter().map(|(_, d)| d).collect()
}

fn names_of<'a>(cards: impl Iterator<Item = (&'a str, usize)>) -> Vec<String> {
    let mut all: Vec<String> = cards.flat_map(|(name, n)| std::iter::repeat_n(name.to_owned(), n)).collect();
    all.sort();
    all
}

#[test]
fn a_deck_is_sideboarded_between_the_games_of_an_events_match() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { draft: false, packs: 0, seed: 14, ..Setup::default() });
    for r in &party.robots {
        r.holds(true);
    }
    for r in &party.robots {
        r.ready().expect("a deck");
    }
    let game = |party: &Party, games: usize| {
        assert!(party.wait(60, |p| p.robots.iter().all(|r| r.got.lock().unwrap().shown > 0)), "a game");
        for r in &party.robots {
            r.got.lock().unwrap().shown = 0;
        }
        // the first person gives up, and the other has won it
        party.robots[0].client.concede();
        assert!(party.wait(60, |p| p.robots.iter().all(|r| r.got.lock().unwrap().overs == games)), "over");
    };
    game(&party, 1);
    let r = &party.robots[1];
    let id = r.id();
    let view = r.screens(|x| x.sideboard(&id)).expect("the deck");
    let event_deck = r.now().deck.clone();
    let mut draft: rf_app::builder::Draft = serde_json::from_value(view["draft"].clone()).expect("a deck");
    // a card that is not of the pool
    let mut foreign = draft.clone();
    foreign.main.push(Line::new(1, "Black Lotus"));
    assert!(r.screens(|x| x.sideboard_go(&id, &foreign)).is_err());
    assert!(r.now().swapped.is_empty());
    // one card of the rest for one of the deck
    let out = draft.main.iter_mut().find(|l| !BASICS.contains(&l.name.as_str())).expect("a card");
    out.count -= 1;
    let at = draft.side.iter().position(|l| l.name != out.name).expect("a card left");
    draft.main.push(Line { count: 1, ..draft.side[at].clone() });
    let swapped = names_of(draft.main.iter().map(|l| (l.name.as_str(), l.count)));
    r.screens(|x| x.sideboard_go(&id, &draft)).expect("taken");
    let now = r.now();
    assert_eq!(names_of(now.swapped.iter().map(|c| (c.name.as_str(), 1))), swapped);
    assert_eq!(now.deck, event_deck, "the event keeps its own deck");
    assert!(party.robots[0].now().swapped.is_empty(), "nobody else hears of it");
    // the other says they are ready, and the second game is the last of the match
    party.robots[0].client.ready(true);
    game(&party, 2);
    assert!(party.wait(20, |p| p.robots[1].now().swapped.is_empty()), "for that match only");
    for r in &party.robots {
        r.holds(false);
    }
    party.finish();
    party.fair();
    let played = decks_played(&party.robots[1], PEOPLE[1]);
    let own = names_of(event_deck.iter().map(|c| (c.name.as_str(), 1)));
    assert_eq!(played[..3], [own.clone(), swapped, own]);
    party.sound();
}

#[test]
fn what_is_not_allowed_is_refused() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { seed: 12, ..Setup::default() });
    // a pick that is no card of the pack counts against them, and does nothing
    let r = &party.robots[1];
    let seq = r.inbox.next_seq();
    let pick = r.now().pool.len() as u32;
    r.client.send(&ToHost::Event { seq, act: Act::Pick { pick, index: 999 } });
    assert_eq!(r.inbox.answered(seq).expect("an answer").pool.len(), pick as usize);
    party.draft_out(120);
    assert!(party.wait(10, |p| p.robots[1].now().stage == Stage::Build));
    let r = &party.robots[1];
    let id = r.id();
    let good = r.deck();
    // too few cards
    let mut short = good.clone();
    short.main.clear();
    short.main.push(Line::new(39, "Forest"));
    assert!(r.screens(|x| x.ready(&id, &short)).is_err());
    assert!(!r.is_ready());
    // a card that is not theirs, however it is named
    let foreign = DeckSent {
        name: "x".into(),
        main: vec![
            Stack { n: 39, name: "Forest".into(), set: None, number: None },
            Stack { n: 1, name: "Black Lotus".into(), set: None, number: None },
        ],
        commanders: Vec::new(),
    };
    // and more of one than they have
    let mine = r.now().pool[0].clone();
    let twice = DeckSent {
        name: "x".into(),
        main: vec![
            Stack { n: 30, name: "Forest".into(), set: None, number: None },
            Stack { n: 20, name: mine.name.clone(), set: None, number: None },
        ],
        commanders: Vec::new(),
    };
    for deck in [foreign, twice] {
        let seq = r.inbox.next_seq();
        r.client.send(&ToHost::Event { seq, act: Act::Deck { deck, ready: true } });
        let s = r.inbox.answered(seq).expect("an answer");
        assert!(s.refused.is_some() && !s.people[r.me()].ready, "{:?}", s.refused);
    }
    r.screens(|x| x.ready(&id, &good)).expect("a deck that is theirs");
    // somebody who goes on with nonsense is put out, and has left
    for _ in 0..200 {
        let seq = r.inbox.next_seq();
        r.client.send(&ToHost::Event {
            seq,
            act: Act::Deck {
                deck: DeckSent {
                    name: String::new(),
                    main: vec![Stack { n: 1, name: "Black Lotus".into(), set: None, number: None }],
                    commanders: Vec::new(),
                },
                ready: false,
            },
        });
    }
    assert!(party.wait(20, |p| p.server.lock().people() == 1), "put out");
    assert!(party.wait(20, |p| p.robots[0].now().stage == Stage::Over));
    // nobody new comes in once the packs are open
    let late = Arc::new(party.server.gateway.memory.join("Zed"));
    let late = Robot::over(late.clone(), Some(late), 1, None, false);
    assert!(wait_for(20, || late.got.lock().unwrap().gone.is_some()));
}

#[test]
fn a_commander_decks_commander_is_checked() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let product = base.limited.products().iter().find(|p| p.commander && p.draft_packs > 0).map(|p| p.id.clone());
    let product = product.expect("a commander product");
    let mut party = Party::start(&Setup { product: &product, packs: 0, seed: 13, ..Setup::default() });
    party.draft_out(300);
    assert!(party.wait(10, |p| p.robots[1].now().stage == Stage::Build));
    let r = &party.robots[1];
    let id = r.id();
    let good = r.deck();
    let mut none = good.clone();
    none.main.append(&mut none.commander);
    assert!(r.screens(|x| x.ready(&id, &none)).is_err(), "no commander");
    let mut foreign = good.clone();
    foreign.commander = vec![Line::new(1, "Atraxa, Praetors' Voice")];
    assert!(r.screens(|x| x.ready(&id, &foreign)).is_err(), "not theirs");
    r.screens(|x| x.ready(&id, &good)).expect("a deck that is theirs");
    party.sound();
}

// ---- watching ----------------------------------------------------------------------------------------------------

#[test]
fn who_is_done_watches_another_match_and_sees_no_hand() {
    if base().is_none() {
        return eprintln!("no cards here");
    }
    let mut party = Party::start(&Setup { draft: false, people: 4, packs: 0, seed: 14, ..Setup::default() });
    for r in &party.robots {
        r.ready().expect("ready");
    }
    assert!(party.wait(20, |p| p.played() == 1));
    assert!(party.wait(20, |p| p.robots.iter().all(|r| r.now().table.live.len() == 2)));
    // the first match is left to play, the other waits
    let (rounds, _) = party.server.lock().event_rounds();
    let held = rounds[0].matches[1].clone();
    let holders: Vec<usize> = (0..4).filter(|i| held.against(party.robots[*i].me()).is_some()).collect();
    for i in &holders {
        party.robots[*i].holds(true);
    }
    party.go(300, "one match over", |p| p.server.lock().event_rounds().0[0].matches[0].done);
    let watcher = (0..4).find(|i| !holders.contains(i)).unwrap();
    let r = &party.robots[watcher];
    assert!(party.wait(10, |p| !event_client::playing(&p.robots[watcher].now())));
    let id = r.id();
    let view = r.screens(|x| x.rounds(&id)).expect("the rounds");
    assert_eq!(view["rounds"][0]["matches"][1]["watch"], json!(true), "{view}");
    r.screens(|x| x.watch(&id, held.a)).expect("watching");
    assert!(wait_for(30, || !r.got.lock().unwrap().spectated.is_empty()));
    let board = r.got.lock().unwrap().spectated[0].clone();
    outsiders_board(&board);
    let shown = event_client::watched_board(&r.now(), held.a, &board);
    let me = shown["me"].as_u64().expect("a side at the bottom") as usize;
    assert_eq!(shown["players"][me]["name"], json!(r.now().people[held.a].name));
    r.screens(|x| {
        x.unwatch();
    });
    for i in &holders {
        party.robots[*i].holds(false);
    }
    party.finish();
    for r in &party.robots {
        r.got.lock().unwrap().spectated.iter().for_each(outsiders_board);
    }
    party.sound();
}

/// A watcher's board with a card of a hand put into it, as a leak would do.
struct Leak {
    dog: Watchdog,
    put: AtomicBool,
}

impl Spy for Leak {
    fn sent(&self, seat: usize, game: &Game, message: &Value, kind: &str) {
        self.dog.sent(seat, game, message, kind);
    }

    fn look(&self, game: &Game) {
        self.dog.look(game);
    }

    fn outsider(&self, game: &Game, message: &Value) {
        let mut message = message.clone();
        let hand = game.player(PlayerId(0)).hand.first().map(|id| game.card(*id).whole.name.clone());
        if let Some(name) = hand {
            message["board"]["players"][0]["hand_cards"] = json!([{ "id": 1, "name": name }]);
            self.put.store(true, Ordering::SeqCst);
        }
        self.dog.outsider(game, &message);
    }
}

#[test]
fn the_watchers_checks_catch_a_leak() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let world = &base.world;
    let leak = Arc::new(Leak { dog: Watchdog::watched(world, vec![true; 2]), put: AtomicBool::new(false) });
    let server = Server::start(Arc::clone(world), None, config(Kind::Duel, 2, &[], 1, Some(leak.clone())), None)
        .expect("a room");
    server.lock().gather(3).expect("seats");
    let friends: Vec<Friend> =
        PEOPLE.iter().take(3).enumerate().map(|(i, n)| Friend::join(&server, n, i as u64 + 3)).collect();
    assert!(wait_for(10, || server.lock().people() == 3));
    let deck = |i: i64| Some(rf_app::decks::Deck::parse(&deck_text(world, Kind::Duel, 40 + i), "Deck"));
    let plan = rf_app::online::room::MatchPlan { seats: vec![(0, deck(0)), (1, deck(1))], kind: Kind::Duel, games: 1 };
    let ids = server.lock().start_matches(vec![plan]).expect("a match");
    friends[2].client.spectate(ids[0]);
    assert!(wait_for(60, || leak.put.load(Ordering::SeqCst)), "a board was watched");
    assert!(wait_for(10, || leak.dog.bad().iter().any(|b| b.contains("an outsider got hand_cards"))));
}

// ---- over a real connection --------------------------------------------------------------------------------------

#[test]
fn a_small_event_over_the_network_on_this_machine() {
    let Some(base) = base() else { return eprintln!("no cards here") };
    let opts = rf_net::Options {
        version: "t".into(),
        name: "Host".into(),
        players: 6,
        relay: rf_net::RelayMode::Off,
        lookup: false,
        ..rf_net::Options::default()
    };
    let host = rf_net::Host::open(opts).expect("a host");
    let (code, direct) = (host.code().clone(), host.local_addrs().to_vec());
    let server =
        Server::start(Arc::clone(&base.world), Some(host), config(Kind::Duel, 2, &[], 3, None), None).expect("a room");
    server.lock().auto_next = true;
    let product = base.limited.product("set:KHM").expect("a product");
    let mut plan = product.plans(true).remove(0);
    plan.truncate(1);
    let spec = Spec { draft: true, product, plan, pick_seconds: 0 };
    server.lock().host_event(Arc::clone(&base.limited), spec, 4).expect("an event");
    let robots = vec![Robot::over(server.join_host(PEOPLE[0]), None, 50, None, true)];
    let mut party = Party {
        server,
        robots,
        reader: Arc::new(Reader {
            limited: Arc::clone(&base.limited),
            bad: Mutex::default(),
            read: Mutex::default(),
            kept: Mutex::default(),
        }),
    };
    for (i, name) in PEOPLE.iter().enumerate().take(4).skip(1) {
        let opts = rf_net::Options {
            version: "t".into(),
            name: (*name).to_owned(),
            relay: rf_net::RelayMode::Off,
            lookup: false,
            direct: direct.clone(),
            ..rf_net::Options::default()
        };
        let client = rf_net::Client::join(&code, opts).expect("joined");
        let link: Arc<dyn Link> = Arc::new(Mutex::new(Some(client)));
        party.robots.push(Robot::over(link, None, 50 + i as u64, None, false));
        assert!(party.wait(20, |p| p.server.lock().people() == i + 1));
    }
    for r in &party.robots[1..] {
        r.client.ready(true);
    }
    assert!(wait_for(20, || party.server.lock().start().is_ok()));
    assert!(party.wait(20, |p| p.robots.iter().all(|r| r.state().is_some())));
    // two matches at once; who is done watches the other if it is still on
    let mut watched = HashMap::new();
    let end = Instant::now() + Duration::from_secs(600);
    while !party.everybody_sees(Stage::Over) {
        assert!(Instant::now() < end, "{:#?}", party.summary());
        for r in &mut party.robots {
            r.act();
        }
        for (i, r) in party.robots.iter().enumerate() {
            let s = r.now();
            if !event_client::playing(&s)
                && !watched.contains_key(&i)
                && let Some(live) = s.table.live.first()
            {
                let id = r.id();
                if r.screens(|x| x.watch(&id, live.seats[0] as usize)).is_ok() {
                    watched.insert(i, live.id);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for r in &party.robots {
        r.got.lock().unwrap().spectated.iter().for_each(outsiders_board);
    }
    eprintln!("watched over the network: {}", watched.len());
    party.results_fit();
}

// ---- pairing -----------------------------------------------------------------------------------------------------

/// Every way to pair these.
fn matchings(left: &[usize]) -> Vec<Vec<(usize, usize)>> {
    let Some((&x, rest)) = left.split_first() else { return vec![Vec::new()] };
    let mut out = Vec::new();
    for (i, &y) in rest.iter().enumerate() {
        let mut others = rest.to_vec();
        others.remove(i);
        for mut m in matchings(&others) {
            m.push((x, y));
            out.push(m);
        }
    }
    out
}

#[test]
fn people_are_paired_with_people_whenever_that_can_be() {
    let met = |rounds: &[Round], x: usize, y: usize| {
        rounds.iter().flat_map(|r| &r.matches).filter(|m| m.against(x) == Some(Some(y))).count()
    };
    let mut firsts = HashSet::new();
    for seed in 0..600_i64 {
        let rng = JavaRandom::new(seed);
        let n = 2 + rng.below(7);
        let computer: Vec<bool> = (0..n).map(|i| i > 0 && rng.below(2) == 0).collect();
        let mut playing: Vec<usize> = (0..n).collect();
        let mut done: Vec<Round> = Vec::new();
        for r in 0..3 {
            // now and then somebody leaves between two rounds
            if r > 0 && playing.len() > 2 && rng.below(5) == 0 {
                playing.remove(rng.below(playing.len()));
            }
            let mut round = rounds::pair_people(&playing, &computer, &done, &rng);
            let mut seated: Vec<usize> =
                round.matches.iter().flat_map(|m| [Some(m.a), m.b].into_iter().flatten()).collect();
            seated.sort_unstable();
            assert_eq!(seated, playing, "everybody who plays, once");
            let byes: Vec<usize> = round.matches.iter().filter(|m| m.b.is_none()).map(|m| m.a).collect();
            assert_eq!(byes.len(), playing.len() % 2);
            if let Some(&bye) = byes.first() {
                let had = |s: usize| done.iter().flat_map(|r| &r.matches).any(|m| m.a == s && m.b.is_none());
                if playing.iter().any(|s| computer[*s] && !had(*s)) {
                    assert!(computer[bye] && !had(bye), "seed {seed}: the bye goes to a computer");
                }
            }
            // no other pairing of those who sit meets fewer again, or as few with more people together
            let sitting: Vec<usize> = playing.iter().copied().filter(|s| !byes.contains(s)).collect();
            let worth = |pairs: &[(usize, usize)]| {
                let again: usize = pairs.iter().map(|&(x, y)| met(&done, x, y)).sum();
                let people = pairs.iter().filter(|&&(x, y)| !computer[x] && !computer[y]).count();
                (again, usize::MAX - people)
            };
            let got: Vec<(usize, usize)> = round.matches.iter().filter_map(|m| m.b.map(|b| (m.a, b))).collect();
            let best = matchings(&sitting).iter().map(|m| worth(m)).min().unwrap();
            assert_eq!(worth(&got), best, "seed {seed} round {r}: {got:?}");
            if r == 0 && n == 6 {
                firsts.insert(got);
            }
            for m in &mut round.matches {
                if m.b.is_some() {
                    m.wins = if rng.below(2) == 0 { [2, rng.below(2) as u8] } else { [rng.below(2) as u8, 2] };
                    m.done = true;
                }
            }
            done.push(round);
        }
    }
    assert!(firsts.len() > 10, "the first round is by chance");
}

#[test]
fn people_sit_at_the_same_table_of_a_commander_draft() {
    let computer = [false, true, false, true, false, true, false, true];
    let playing: Vec<usize> = (0..8).collect();
    let first = pods::people_first(&playing, &computer, &[]);
    let people = |t: &pods::Table| t.seats.iter().filter(|s| !computer[**s]).count();
    assert_eq!(first.tables.iter().map(people).collect::<Vec<_>>(), [4, 0]);
    // who left does not sit
    let next = pods::people_first(&[0, 1, 2, 3, 5], &computer, std::slice::from_ref(&first));
    assert_eq!(next.tables.iter().map(|t| t.seats.len()).collect::<Vec<_>>(), [3, 2]);
    assert_eq!(people(&next.tables[0]), 2);
    // nobody sits alone among computers, however many people and seats there are
    for seats in 2..=8 {
        for n in 2..=seats {
            let computer: Vec<bool> = (0..seats).map(|i| i >= n).collect();
            let round = pods::people_first(&(0..seats).collect::<Vec<_>>(), &computer, &[]);
            let at: Vec<usize> =
                round.tables.iter().map(|t| t.seats.iter().filter(|s| !computer[**s]).count()).collect();
            assert!(at.iter().sum::<usize>() == n && !at.contains(&1), "{n} of {seats}: {at:?}");
            assert_eq!(round.tables.iter().map(|t| t.seats.len()).collect::<Vec<_>>(), pods::split(seats));
        }
    }
}
