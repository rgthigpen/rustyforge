//! The host's side of a room: who sits where, which decks are fine, who is ready, and the match with its games.
//!
//! The room is a state machine. Everything that happens to it comes as a `NetEvent` (a person joined, sent something,
//! went away, came back, left) or a call of the host (start, next game, rematch). It sends each person only what they
//! may know: the room's state (names, who is ready, whether a deck is fine, never a deck's name or contents) and what
//! the game gives their seat. Nothing a client sends is trusted: every message is read, checked and bounded.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::net::{Gateway, Key, Net, NetEvent, Remote};
use super::proto::{self, MOST_BAD, MOST_CARDS, MOST_DECK, MOST_NAME, Prefs, RoomView, SeatView, ToClient, ToHost};
use super::runner::{self, Entry, Finished, Person as Seated, Plan, Who};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::seat::{Answer, Ctl, Over, Reply};
use crate::setup::{self, Settings};
use crate::stops::GameStops;
use crate::view::Book;
use crate::world::World;

/// What a game's thread leaves when it is over: the game, nothing if it was stopped, or what went wrong.
type Done = Result<Option<Finished>, String>;

/// How a room is set up.
#[derive(Clone)]
pub struct Config {
    pub kind: Kind,
    /// `Any` or one of Forge's formats.
    pub format: String,
    /// One, three or five games.
    pub games: u32,
    /// Seats of people, and the computers that fill the other seats, by AI name.
    pub people: usize,
    pub computers: Vec<String>,
    /// The host's own settings: the pace of the computers.
    pub settings: Settings,
    /// Looks at every message to a person (tests).
    pub spy: Option<Arc<dyn super::table::Spy>>,
    /// Plays every game from this key (tests).
    pub key: Option<[u8; 32]>,
}

/// What a seat holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Open,
    Computer { ai: String, name: String },
    Person(Key),
}

/// What the room tells whoever runs it, to be shown (the host without a window prints it).
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Joined(String),
    Away(String),
    Back(String),
    Left(String),
    Ready(String),
    Started(u32),
    /// A game is over: what it says, and the score by seat name.
    Game(String),
    /// The match is over, and who won it, if anybody.
    Match(Option<String>),
    /// Something that was refused or went wrong.
    Trouble(String),
}

/// Where the match is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Lobby,
    Playing,
    /// A game is over, and the next one waits.
    Between,
    /// The match is over.
    Over,
}

impl Phase {
    fn word(self) -> &'static str {
        match self {
            Phase::Lobby => "lobby",
            Phase::Playing => "playing",
            Phase::Between => "between",
            Phase::Over => "over",
        }
    }
}

/// A person in the room.
struct Person {
    name: String,
    seat: Option<usize>,
    ready: bool,
    deck: Option<Deck>,
    away: bool,
    /// Messages that were not understood or not allowed.
    bad: u32,
    settings: Arc<Mutex<Settings>>,
    stops: Arc<Mutex<GameStops>>,
    ctl: Arc<Ctl>,
    line: Arc<Remote>,
    /// Where answers go while a game is played.
    answers: Option<SyncSender<Answer>>,
    /// What they are told of the log of the game that is played, or of the last one.
    book: Arc<Book>,
    last_log: Option<Instant>,
    /// How often they asked for it too soon, less the times they did not: a few are a slow connection.
    log_rush: u32,
    last_deck: Option<Instant>,
    /// Said goodbye, or was dropped: gone when the game is over.
    leaving: bool,
}

/// The most answers that wait for the game to take them, per person.
const MOST_WAITING: usize = 64;
/// The shortest time between two decks from one person.
const DECK_EVERY: Duration = Duration::from_millis(250);
/// The shortest time between two asks for the log from one person.
const LOG_EVERY: Duration = Duration::from_millis(40);

pub struct Room {
    world: Arc<World>,
    net: Arc<dyn Net>,
    wake: Sender<NetEvent>,
    cfg: Config,
    seats: Vec<Slot>,
    people: HashMap<Key, Person>,
    phase: Phase,
    played: u32,
    wins: Vec<u32>,
    computer_decks: Vec<Option<Deck>>,
    live: Arc<Mutex<Settings>>,
    stop: Arc<AtomicBool>,
    /// What the game thread leaves when it is done.
    done: Arc<Mutex<Option<Done>>>,
    notes: Option<Sender<Note>>,
    /// Starts the games by itself when everybody is ready.
    pub auto: bool,
}

/// A name that is fit for the table: no control characters, one space between words, at most `MOST_NAME` characters,
/// never empty, and never "You", which the game's log makes special.
pub fn clean_name(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let joined: String = words.join(" ").chars().filter(|c| !c.is_control()).take(MOST_NAME).collect();
    let name = joined.trim().to_owned();
    if name.is_empty() || name.eq_ignore_ascii_case("you") { "Player".to_owned() } else { name }
}

/// `name`, or `name 2`, `name 3`... if it is taken.
pub fn unique(name: &str, taken: &[String]) -> String {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    if !taken.iter().any(|t| same(t, name)) {
        return name.to_owned();
    }
    (2..)
        .map(|n| {
            // the number must fit in the longest name
            let tail = format!(" {n}");
            let head: String = name.chars().take(MOST_NAME.saturating_sub(tail.chars().count())).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|c| !taken.iter().any(|t| same(t, c)))
        .unwrap_or_else(|| name.to_owned())
}

impl Room {
    pub fn new(
        world: Arc<World>,
        net: Arc<dyn Net>,
        wake: Sender<NetEvent>,
        cfg: Config,
        notes: Option<Sender<Note>>,
    ) -> Result<Self, String> {
        let (low, high) = cfg.kind.opponents();
        let seats = cfg.people + cfg.computers.len();
        if cfg.people == 0 || seats < low + 1 || seats > high + 1 {
            return Err(format!("{} wants {} to {} players.", cfg.kind.name(), low + 1, high + 1));
        }
        let mut names: Vec<String> = Vec::new();
        let mut slots: Vec<Slot> = (0..cfg.people).map(|_| Slot::Open).collect();
        for (i, ai) in cfg.computers.iter().enumerate() {
            let name = unique(setup::NAMES[i % setup::NAMES.len()], &names);
            names.push(name.clone());
            slots.push(Slot::Computer { ai: ai.clone(), name });
        }
        let n = slots.len();
        Ok(Self {
            world,
            net,
            wake,
            seats: slots,
            people: HashMap::new(),
            phase: Phase::Lobby,
            played: 0,
            wins: vec![0; n],
            computer_decks: vec![None; n],
            live: Arc::new(Mutex::new(cfg.settings.clone())),
            stop: Arc::new(AtomicBool::new(false)),
            done: Arc::default(),
            notes,
            auto: false,
            cfg,
        })
    }

    fn note(&self, n: Note) {
        if let Some(tx) = &self.notes {
            let _ = tx.send(n);
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn names(&self) -> Vec<String> {
        self.seats.iter().map(|s| self.name_of(s)).collect()
    }

    fn name_of(&self, s: &Slot) -> String {
        match s {
            Slot::Open => String::new(),
            Slot::Computer { name, .. } => name.clone(),
            Slot::Person(k) => self.people.get(k).map(|p| p.name.clone()).unwrap_or_default(),
        }
    }

    fn taken_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self.people.values().map(|p| p.name.clone()).collect();
        out.extend(self.seats.iter().filter_map(|s| match s {
            Slot::Computer { name, .. } => Some(name.clone()),
            _ => None,
        }));
        out
    }

    /// The state of the room, as one of its people may see it.
    fn view(&self, you: Option<usize>) -> RoomView {
        let seats = self
            .seats
            .iter()
            .map(|s| match s {
                Slot::Open => SeatView {
                    name: String::new(),
                    who: "open".into(),
                    ready: false,
                    deck_ok: false,
                    away: false,
                    ai: None,
                },
                Slot::Computer { ai, name } => SeatView {
                    name: name.clone(),
                    who: "computer".into(),
                    ready: true,
                    deck_ok: true,
                    away: false,
                    ai: Some(ai.clone()),
                },
                Slot::Person(k) => {
                    let p = self.people.get(k);
                    SeatView {
                        name: p.map(|p| p.name.clone()).unwrap_or_default(),
                        who: "person".into(),
                        ready: p.is_some_and(|p| p.ready),
                        deck_ok: p.is_some_and(|p| p.deck.is_some()),
                        away: p.is_some_and(|p| p.away),
                        ai: None,
                    }
                }
            })
            .collect();
        RoomView {
            kind: self.cfg.kind.key().to_owned(),
            format: self.cfg.format.clone(),
            games: self.cfg.games,
            played: self.played,
            wins: self.wins.clone(),
            phase: self.phase.word().to_owned(),
            seats,
            you,
        }
    }

    /// Everybody gets the state of the room.
    fn broadcast(&self) {
        for p in self.people.values() {
            p.line.tell(&ToClient::Room(self.view(p.seat)));
        }
    }

    // ---- what comes in --------------------------------------------------------------------------------------------

    pub fn event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Joined(key, name) => self.joined(key, &name),
            NetEvent::Message(key, bytes) => self.message(key, &bytes),
            NetEvent::Away(key) => self.away(key, true),
            NetEvent::Back(key) => self.away(key, false),
            NetEvent::Left(key) => self.left(key),
            // the game thread is done, or the host wants the room to look again
            NetEvent::Wake => {}
            NetEvent::Close => return self.close(),
        }
        self.advance();
    }

    fn joined(&mut self, key: Key, raw: &str) {
        let seat = (self.phase == Phase::Lobby || self.phase == Phase::Between || self.phase == Phase::Over)
            .then(|| self.seats.iter().position(|s| *s == Slot::Open))
            .flatten();
        let Some(seat) = seat else {
            let line = Remote::new(key, Arc::clone(&self.net), Arc::default());
            line.tell(&ToClient::Gone { why: "The room is full.".into() });
            self.net.drop_player(key, "The room is full.");
            return;
        };
        let name = unique(&clean_name(raw), &self.taken_names());
        let ctl = Arc::new(Ctl::default());
        let line = Arc::new(Remote::new(key, Arc::clone(&self.net), Arc::clone(&ctl)));
        let mut settings = Settings::default();
        Prefs::default().apply(&mut settings);
        let person = Person {
            name: name.clone(),
            seat: Some(seat),
            ready: false,
            deck: None,
            away: false,
            bad: 0,
            settings: Arc::new(Mutex::new(settings)),
            stops: Arc::default(),
            ctl,
            line: Arc::clone(&line),
            answers: None,
            book: Arc::default(),
            last_log: None,
            log_rush: 0,
            last_deck: None,
            leaving: false,
        };
        self.seats[seat] = Slot::Person(key);
        self.people.insert(key, person);
        line.tell(&ToClient::Welcome { name: name.clone(), protocol: proto::PROTOCOL });
        self.note(Note::Joined(name));
        self.broadcast();
    }

    fn strike(&mut self, key: Key) {
        let Some(p) = self.people.get_mut(&key) else { return };
        p.bad += 1;
        if p.bad > MOST_BAD {
            self.drop_person(key, "Too many messages that the host could not use.");
        }
    }

    fn message(&mut self, key: Key, bytes: &[u8]) {
        if !self.people.contains_key(&key) {
            return;
        }
        let Some(m) = proto::read(bytes) else { return self.strike(key) };
        match m {
            ToHost::Deck { text } => self.deck(key, &text),
            ToHost::Ready { ready } => {
                let Some(p) = self.people.get_mut(&key) else { return };
                if ready && p.deck.is_none() {
                    return self.strike(key);
                }
                if matches!(self.phase, Phase::Playing) {
                    return;
                }
                p.ready = ready;
                let name = p.name.clone();
                if ready {
                    self.note(Note::Ready(name));
                }
                self.broadcast();
            }
            ToHost::Sit { seat } => {
                if self.phase == Phase::Playing || self.seats.get(seat) != Some(&Slot::Open) {
                    return self.strike(key);
                }
                let Some(old) = self.people.get(&key).and_then(|p| p.seat) else { return };
                self.seats[old] = Slot::Open;
                self.seats[seat] = Slot::Person(key);
                if let Some(p) = self.people.get_mut(&key) {
                    p.seat = Some(seat);
                }
                self.broadcast();
            }
            ToHost::Answer { q, reply } => {
                let sane = match &reply {
                    Reply::Pick(v) => v.len() <= 1024,
                    Reply::Blocks(v) => v.len() <= 1024,
                    _ => true,
                };
                let Some(p) = self.people.get(&key) else { return };
                if !sane {
                    return self.strike(key);
                }
                let Some(tx) = &p.answers else { return };
                // an answer that the game does not take at once is no use: too many, and they are refused
                if tx.try_send(Answer { q, reply }).is_err() {
                    self.strike(key);
                }
            }
            ToHost::Prefs(prefs) => {
                if let Some(p) = self.people.get(&key)
                    && let Ok(mut s) = p.settings.lock()
                {
                    prefs.apply(&mut s);
                }
            }
            ToHost::Stop { whose, step, on } => {
                let ok =
                    self.people.get(&key).is_some_and(|p| p.stops.lock().is_ok_and(|mut s| s.set(whose, step, on)));
                if !ok {
                    self.strike(key);
                }
            }
            ToHost::Log { from } => {
                let Some(p) = self.people.get_mut(&key) else { return };
                // nobody needs the log more often than that, though a slow connection may bring two at once
                if p.last_log.is_some_and(|t| t.elapsed() < LOG_EVERY) {
                    p.log_rush += 1;
                    if p.log_rush > 20 {
                        self.strike(key);
                    }
                    return;
                }
                p.log_rush = p.log_rush.saturating_sub(1);
                p.last_log = Some(Instant::now());
                let log = p.book.chunk(from as usize);
                p.line.tell(&ToClient::Log { log });
            }
            ToHost::Concede => {
                if let Some(p) = self.people.get(&key)
                    && self.phase == Phase::Playing
                {
                    p.ctl.conceded.store(true, Ordering::SeqCst);
                }
            }
            ToHost::Leave => self.drop_person(key, "You left."),
        }
    }

    /// Reads, checks and keeps a person's deck, and tells them what it found.
    fn deck(&mut self, key: Key, text: &str) {
        if self.phase == Phase::Playing {
            return;
        }
        let too_soon = self.people.get(&key).is_some_and(|p| p.last_deck.is_some_and(|t| t.elapsed() < DECK_EVERY));
        if let Some(p) = self.people.get_mut(&key) {
            p.last_deck = Some(Instant::now());
        }
        if too_soon {
            return self.strike(key);
        }
        let checked = self.check_deck(text);
        let Some(p) = self.people.get_mut(&key) else { return };
        p.ready = false;
        match checked {
            Ok(deck) => {
                p.deck = Some(deck);
                p.line.tell(&ToClient::Verdict { ok: true, short: None, long: None });
            }
            Err((short, long)) => {
                p.deck = None;
                p.line.tell(&ToClient::Verdict { ok: false, short: Some(short), long: Some(long) });
            }
        }
        self.broadcast();
    }

    /// A deck as a person sent it: read, and refused in the same words as `World::problem` if it is not fit.
    fn check_deck(&self, text: &str) -> Result<Deck, (String, String)> {
        if text.len() > MOST_DECK {
            return Err(("Too big".into(), "That is too much text for a deck.".into()));
        }
        let deck = Deck::parse(text, "Deck");
        let lines = deck.main.len() + deck.sideboard.len() + deck.commander.len() + deck.extra.len();
        let cards: usize =
            deck.all().chain(&deck.extra).map(|l| l.count).fold(0usize, |a, c| a.saturating_add(c.min(1 << 20)));
        if lines == 0 || cards == 0 {
            return Err(("No cards".into(), "There are no cards in that deck.".into()));
        }
        if cards > MOST_CARDS {
            return Err(("Too many cards".into(), format!("A deck has at most {MOST_CARDS} cards here.")));
        }
        let format = self.world.format(&self.cfg.format);
        match self.world.problem(self.cfg.kind, format, &deck) {
            Some(problem) => Err(problem),
            None => Ok(deck),
        }
    }

    fn away(&mut self, key: Key, away: bool) {
        let Some(p) = self.people.get_mut(&key) else { return };
        p.away = away;
        p.ctl.away.store(away, Ordering::SeqCst);
        p.ctl.news.store(true, Ordering::SeqCst);
        let name = p.name.clone();
        if away {
            self.note(Note::Away(name));
        } else {
            // the computer that played for them stops: they play on from the next question
            p.ctl.auto.store(false, Ordering::SeqCst);
            self.note(Note::Back(name));
        }
        // the others hear of it at once
        for o in self.people.values() {
            o.ctl.news.store(true, Ordering::SeqCst);
        }
        self.broadcast();
        if !away && let Some(p) = self.people.get(&key) {
            p.line.again();
        }
    }

    fn left(&mut self, key: Key) {
        self.remove(key, false);
    }

    /// Says why and removes them.
    fn drop_person(&mut self, key: Key, why: &str) {
        if let Some(p) = self.people.get(&key) {
            p.line.tell(&ToClient::Gone { why: why.to_owned() });
        }
        self.net.drop_player(key, why);
        self.remove(key, true);
    }

    /// A person goes. During a game their seat is given up first, and they go when it is over.
    fn remove(&mut self, key: Key, _dropped: bool) {
        let playing = self.phase == Phase::Playing;
        let Some(p) = self.people.get_mut(&key) else { return };
        if playing && p.seat.is_some() {
            p.leaving = true;
            p.ctl.conceded.store(true, Ordering::SeqCst);
            // nobody is left to answer them
            p.ctl.away.store(false, Ordering::SeqCst);
            let nobody = !self.people.values().any(|o| !o.leaving);
            if nobody {
                self.stop.store(true, Ordering::SeqCst);
            }
            return;
        }
        let name = p.name.clone();
        if let Some(seat) = p.seat {
            self.seats[seat] = Slot::Open;
        }
        self.people.remove(&key);
        self.note(Note::Left(name));
        if self.phase == Phase::Between || self.phase == Phase::Over {
            self.phase = if self.phase == Phase::Over { Phase::Over } else { Phase::Between };
        }
        self.broadcast();
    }

    // ---- what the host does ---------------------------------------------------------------------------------------

    /// The computer plays for a person who is away (or stops doing so, though they are back as soon as the
    /// connection is).
    pub fn computer_plays_for(&mut self, name: &str, on: bool) -> bool {
        match self.people.values().find(|p| p.name == name) {
            Some(p) => {
                p.ctl.auto.store(on, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// Who is away, by name.
    pub fn away_names(&self) -> Vec<String> {
        self.people.values().filter(|p| p.away).map(|p| p.name.clone()).collect()
    }

    fn all_ready(&self) -> bool {
        !self.seats.contains(&Slot::Open) && self.people.values().all(|p| p.ready && p.deck.is_some() && !p.leaving)
    }

    /// Begins the match: the computers get their decks, and the first game is played.
    pub fn start(&mut self) -> Result<(), String> {
        if self.phase != Phase::Lobby {
            return Err("The match has begun.".into());
        }
        if !self.all_ready() {
            return Err("Not everybody is ready.".into());
        }
        self.begin()
    }

    fn begin(&mut self) -> Result<(), String> {
        let rng = super::chance::rng();
        let world = Arc::clone(&self.world);
        let setup = setup::Setup {
            kind: self.cfg.kind.key().into(),
            format: self.cfg.format.clone(),
            ..setup::Setup::default()
        };
        for (i, slot) in self.seats.clone().iter().enumerate() {
            if let Slot::Computer { .. } = slot {
                let seat = setup::Seat { deck: "random:colors".into(), ..setup::Seat::default() };
                let seat = if self.cfg.kind.commander() {
                    setup::Seat { deck: "random:commander".into(), ..seat }
                } else {
                    seat
                };
                self.computer_decks[i] = Some(world.deck(&setup, &seat, true, &rng)?);
            }
        }
        self.played = 0;
        self.wins = vec![0; self.seats.len()];
        self.note(Note::Started(self.cfg.games));
        self.play_next()
    }

    /// The next game of the match.
    pub fn next_game(&mut self) -> Result<(), String> {
        if self.phase != Phase::Between {
            return Err("There is no next game.".into());
        }
        if !self.all_ready() {
            return Err("Not everybody is ready.".into());
        }
        self.play_next()
    }

    /// After a match: the same people and decks, from the start. They are ready again by saying so.
    pub fn rematch(&mut self) -> Result<(), String> {
        if !matches!(self.phase, Phase::Over | Phase::Between) {
            return Err("The match is not over.".into());
        }
        self.phase = Phase::Lobby;
        self.played = 0;
        self.wins = vec![0; self.seats.len()];
        for p in self.people.values_mut() {
            p.ready = false;
        }
        self.broadcast();
        Ok(())
    }

    fn play_next(&mut self) -> Result<(), String> {
        let n = self.seats.len();
        let names = self.names();
        let mut entries = Vec::new();
        for (i, slot) in self.seats.iter().enumerate() {
            let entry = match slot {
                Slot::Open => return Err("A seat is open.".into()),
                Slot::Computer { ai, .. } => Entry {
                    name: names[i].clone(),
                    deck: self.computer_decks[i].clone().ok_or("The computer has no deck.")?,
                    who: Who::Computer(ai.clone()),
                },
                Slot::Person(k) => {
                    let p = self.people.get_mut(k).ok_or("A person is missing.")?;
                    let (tx, rx) = mpsc::sync_channel(MOST_WAITING);
                    p.answers = Some(tx);
                    p.book = Arc::default();
                    p.ctl.conceded.store(false, Ordering::SeqCst);
                    p.ctl.auto.store(false, Ordering::SeqCst);
                    p.line.forget();
                    if let Ok(settings) = p.settings.lock()
                        && let Ok(mut stops) = p.stops.lock()
                    {
                        *stops = GameStops::start_as(n, i, &settings);
                    }
                    Entry {
                        name: names[i].clone(),
                        deck: p.deck.clone().ok_or("A person has no deck.")?,
                        who: Who::Person(Seated {
                            line: Arc::clone(&p.line) as Arc<dyn crate::seat::Line>,
                            answers: rx,
                            stops: Arc::clone(&p.stops),
                            settings: Arc::clone(&p.settings),
                            ctl: Arc::clone(&p.ctl),
                            book: Arc::clone(&p.book),
                        }),
                    }
                }
            };
            entries.push(entry);
        }
        for p in self.people.values_mut() {
            p.ready = false;
        }
        self.stop = Arc::new(AtomicBool::new(false));
        let plan = Plan {
            kind: self.cfg.kind,
            entries,
            seed: 0,
            online: true,
            planning: self.cfg.settings.planning,
            live: Arc::clone(&self.live),
            stop: Arc::clone(&self.stop),
            spy: self.cfg.spy.clone(),
            key: self.cfg.key,
        };
        let (world, done, wake) = (Arc::clone(&self.world), Arc::clone(&self.done), self.wake.clone());
        self.phase = Phase::Playing;
        let spawned = std::thread::Builder::new().name("game".into()).stack_size(64 << 20).spawn(move || {
            // a game that panics (a bug) ends that game, not the host
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runner::play(&world, plan)))
                .unwrap_or_else(|_| Err("The game stopped: something went wrong inside it.".to_owned()));
            if let Ok(mut d) = done.lock() {
                *d = Some(result);
            }
            let _ = wake.send(NetEvent::Wake);
        });
        if let Err(e) = spawned {
            self.phase = Phase::Between;
            return Err(e.to_string());
        }
        self.broadcast();
        Ok(())
    }

    /// The game thread is done: count the game, tell everybody, and go on.
    fn finish(&mut self) {
        let Some(result) = self.done.lock().ok().and_then(|mut d| d.take()) else { return };
        self.phase = Phase::Between;
        match result {
            Ok(Some(f)) => {
                self.played += 1;
                if let Some(w) = f.winner.and_then(|i| self.wins.get_mut(i)) {
                    *w += 1;
                }
                let over = self.over();
                if over {
                    self.phase = Phase::Over;
                }
                let score = self.score();
                for (seat, slot) in self.seats.iter().enumerate() {
                    if let Slot::Person(k) = slot
                        && let Some(p) = self.people.get(k)
                    {
                        let o: Over = f.over(seat, score.clone());
                        crate::seat::Line::over(&*p.line, o);
                    }
                }
                self.note(Note::Game(f.text.clone()));
                if over {
                    let best = self.wins.iter().enumerate().max_by_key(|(_, w)| **w).map(|(i, _)| i);
                    let winner = best.filter(|i| self.wins[*i] * 2 > self.cfg.games).map(|i| self.names()[i].clone());
                    self.note(Note::Match(winner));
                }
            }
            Ok(None) => {
                self.phase = Phase::Lobby;
            }
            Err(e) => {
                self.note(Note::Trouble(e));
                self.phase = Phase::Over;
            }
        }
        // those who gave up the seat for good go now
        let gone: Vec<Key> = self.people.iter().filter(|(_, p)| p.leaving).map(|(k, _)| *k).collect();
        for k in gone {
            if let Some(p) = self.people.get(&k) {
                p.line.tell(&ToClient::Gone { why: "You left.".into() });
            }
            self.remove(k, false);
        }
        for p in self.people.values_mut() {
            p.answers = None;
            p.ctl.conceded.store(false, Ordering::SeqCst);
        }
        self.broadcast();
    }

    /// Over once somebody has won more than half of the games, or all were played.
    fn over(&self) -> bool {
        self.wins.iter().any(|w| *w * 2 > self.cfg.games) || self.played >= self.cfg.games
    }

    fn score(&self) -> Value {
        json!({
            "games": self.cfg.games, "played": self.played, "wins": self.wins, "names": self.names(),
            "over": self.over(), "limited": Value::Null,
        })
    }

    /// Does what the room does by itself: finishes a game that is done, and with `auto` starts the next.
    pub fn advance(&mut self) {
        self.finish();
        if self.auto {
            match self.phase {
                Phase::Lobby if self.all_ready() => {
                    if let Err(e) = self.start() {
                        self.note(Note::Trouble(e));
                    }
                }
                Phase::Between if self.all_ready() => {
                    if let Err(e) = self.next_game() {
                        self.note(Note::Trouble(e));
                    }
                }
                _ => {}
            }
        }
    }

    /// Ends the game and sends everybody away.
    fn close(&mut self) {
        self.stop();
        for (key, p) in self.people.drain() {
            p.line.tell(&ToClient::Gone { why: "The host closed the room.".into() });
            self.net.drop_player(key, "The host closed the room.");
        }
    }

    /// Ends the game that is played, if any.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// For tests: how many people are in the room.
    pub fn people(&self) -> usize {
        self.people.len()
    }

    pub fn score_now(&self) -> Value {
        self.score()
    }
}

/// A room with its thread: events go in, and the room does what they say.
pub struct Server {
    pub room: Arc<Mutex<Room>>,
    pub gateway: Arc<Gateway>,
    tx: Sender<NetEvent>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    /// Starts a room. `host` is the internet side (none for tests and for a room only in memory).
    pub fn start(
        world: Arc<World>,
        host: Option<forge_net::Host>,
        cfg: Config,
        notes: Option<Sender<Note>>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let gateway = Gateway::new(host, tx.clone());
        let room =
            Arc::new(Mutex::new(Room::new(world, Arc::clone(&gateway) as Arc<dyn Net>, tx.clone(), cfg, notes)?));
        let pumped = Arc::clone(&room);
        let thread = std::thread::Builder::new()
            .name("room".into())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    let closed = ev == NetEvent::Close;
                    if let Ok(mut room) = pumped.lock() {
                        room.event(ev);
                    }
                    if closed {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { room, gateway, tx, thread: Some(thread) })
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The code to give to the others, if the room is on the internet.
    pub fn code(&self) -> Option<String> {
        self.gateway.code()
    }
}

impl Drop for Server {
    /// Closes the room. Its thread goes, and with it the last hold on the connection, which ends the code.
    fn drop(&mut self) {
        self.lock().stop();
        let _ = self.tx.send(NetEvent::Close);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
