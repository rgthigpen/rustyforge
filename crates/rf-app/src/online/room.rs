//! The host's side of a room: who sits where, which decks are fine, who is ready, and the matches with their games.
//!
//! A room plays one match on all its seats, or (`start_matches`) a set of matches at once, each on some of the seats
//! and each on its own thread. Somebody who is not in a running match of a set can watch one (`gallery`).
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

use serde_json::Value;

use super::deal::{Place, Proof, Terms, commit, hex, unhex};
use super::event::OnlineEvent;
use super::gallery::Gallery;
use super::matches::{Dealing, Done, Match};
pub use super::matches::{MatchPlan, MatchResult};
use super::net::{Gateway, Key, Net, NetEvent, Remote};
use super::proto::{
    self, MOST_BAD, MOST_CARDS, MOST_DECK, MOST_NAME, MatchView, Prefs, RoomView, SeatView, ToClient, ToHost, why,
};
use super::runner::{self, Entry, Person as Seated, Plan, Who};
use super::save::Store;
use super::tour::Tour;
use super::tour_msg::{MOST_PLAYERS, TourStage};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::seat::{Answer, Ctl, Over, Reply};
use crate::setup::{self, Settings};
use crate::sideboard;
use crate::stops::GameStops;
use crate::undo::Undo;
use crate::view::Book;
use crate::world::World;

mod keeping;
mod owning;
mod touring;
pub use owning::TableState;

/// How a room is set up.
#[derive(Clone)]
pub struct Config {
    pub kind: Kind,
    /// `Any` or one of Forge's formats.
    pub format: String,
    /// One, three or five games.
    pub games: u32,
    /// A game of Planechase: everybody has a planar deck, or the table has one.
    pub planechase: crate::setup::Planechase,
    /// Seats of people, and the computers that fill the other seats, by AI name.
    pub people: usize,
    pub computers: Vec<String>,
    /// The host's own settings: the pace of the computers.
    pub settings: Settings,
    /// Looks at every message to a person (tests).
    pub spy: Option<Arc<dyn super::table::Spy>>,
    /// Plays every game from this key (tests).
    pub key: Option<[u8; 32]>,
    /// The way to Claude, if it may be seated here: only at a table that its key's owner hosts from the app.
    pub claude: Option<Arc<crate::claude::Access>>,
    /// Everybody at the table may look up every deck of the match. Said in the [`RoomView`] before anyone is ready.
    pub open_lists: bool,
}

/// What a seat holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Slot {
    /// Waits for somebody to come.
    Open,
    /// Stays empty: the game is played by those who are there.
    Nobody,
    Computer {
        ai: String,
        name: String,
        /// The card whose art is its picture, drawn when it sat down.
        avatar: String,
    },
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
    /// A match of a set is over (also kept for `Room::take_results`).
    Result(MatchResult),
    /// Something that was refused or went wrong.
    Trouble(String),
}

/// Where the match is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    Lobby,
    Playing,
    /// A game is over, and the next one waits.
    Between,
    /// The match is over.
    Over,
}

impl Phase {
    pub(super) fn word(self) -> &'static str {
        match self {
            Phase::Lobby => "lobby",
            Phase::Playing => "playing",
            Phase::Between => "between",
            Phase::Over => "over",
        }
    }
}

/// A person in the room.
pub(super) struct Person {
    name: String,
    /// The card whose art is their picture, as they said (`Prefs`).
    avatar: String,
    /// Secret between the host and this person: it brings them back to their seat. Never sent to anybody else, never
    /// shown or logged.
    token: [u8; 16],
    pub(super) seat: Option<usize>,
    pub(super) ready: bool,
    deck: Option<Deck>,
    /// The last deck that they chose was refused (`SeatView::deck_bad`).
    deck_bad: bool,
    /// The deck that they brought to the match of an ordinary room, which it may sideboard away from; theirs again when
    /// the match is over.
    brought: Option<Deck>,
    pub(super) away: bool,
    /// Since when, while they are.
    away_since: Option<Instant>,
    /// The order in which people sat down.
    arrived: u32,
    /// Messages that were not understood or not allowed.
    bad: u32,
    settings: Arc<Mutex<Settings>>,
    stops: Arc<Mutex<GameStops>>,
    ctl: Arc<Ctl>,
    pub(super) line: Arc<Remote>,
    /// Where answers go while a game is played.
    answers: Option<SyncSender<Answer>>,
    /// What they are told of the log of the game that is played, or of the last one.
    book: Arc<Book>,
    last_log: Option<Instant>,
    last_list: Option<Instant>,
    /// How often they asked for it too soon, less the times they did not: a few are a slow connection.
    log_rush: u32,
    /// The same for decklists.
    list_rush: u32,
    last_deck: Option<Instant>,
    /// Said goodbye, or was dropped: gone when the game is over.
    pub(super) leaving: bool,
    /// The number of the match that they watch, and of the last one they did, whose log they may still read.
    watching: Option<u32>,
    watched: Option<u32>,
    last_spectate: Option<Instant>,
    spectate_rush: u32,
    /// How often and when they last said something about a draft or sealed event.
    pub(super) last_act: Option<Instant>,
    pub(super) act_rush: u32,
    /// The records of games that were last given to them.
    given: Vec<Proof>,
    /// Their room was brought back and they were not here since: what was on its way to them may be lost.
    restored: bool,
}

/// The most seats of a room that plays a set of matches.
pub const MOST_SEATS: usize = 8;
/// The longest record of a game that is sent: a message has 4 MiB at the most (`rf_net`).
const MOST_RECORD: usize = 3 << 20;
/// The shortest time between two asks to watch or to stop, save a few.
const SPECTATE_EVERY: Duration = Duration::from_millis(100);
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
    pub(super) cfg: Config,
    pub(super) seats: Vec<Slot>,
    pub(super) people: HashMap<Key, Person>,
    computer_decks: Vec<Option<Deck>>,
    /// The one match of the room, on all of its seats, or those of a set.
    matches: Vec<Match>,
    /// A set of matches is on, or was played and not yet cleared.
    set: bool,
    next_id: u32,
    results: Vec<MatchResult>,
    /// The room has seats for more than one match, and only sets are played.
    gathering: bool,
    /// Seats that somebody left during the match: they are empty until it is over, and open after it.
    vacated: Vec<usize>,
    /// The host's own player: the only one that the host's window speaks for.
    pub(super) host: Option<Key>,
    /// A room that drafts or plays sealed (`event.rs`), and how many the room has had.
    pub(super) event: Option<Box<OnlineEvent>>,
    pub(super) event_serial: u32,
    /// A server's table that is a tournament (`touring.rs`).
    pub(super) tour: Option<Box<Tour>>,
    /// Connections that have not said who they are yet, and since when.
    pending: HashMap<Key, (String, Instant)>,
    live: Arc<Mutex<Settings>>,
    notes: Option<Sender<Note>>,
    /// Starts the games by itself when everybody is ready.
    pub auto: bool,
    /// For a room with a window: the first game waits for the host, the next ones of a match start when everybody said
    /// they are ready, and after a match the room is as before it.
    pub auto_next: bool,
    /// A table of a server (`room/owning.rs`); none in a room of an app.
    table: Option<owning::Table>,
    /// How many people ever sat down.
    arrivals: u32,
    /// How many games were dealt.
    deals: u32,
    /// The records of the matches of an event, until it is over: by the room's seat of the person they are for.
    held: Vec<(usize, Proof)>,
    /// Where the room is kept, if it is (`Server::keep_in`), and whether there is something new to write there.
    store: Option<Store>,
    dirty: AtomicBool,
    /// A round of the event is being begun, and nothing is written down until it has.
    pub(in crate::online) starting_round: bool,
    /// Given up (`Server::suspend`): nothing more happens.
    over: bool,
}

/// Somebody who does not say who they are within this time is dropped.
const GREET_WITHIN: Duration = Duration::from_secs(10);
/// Most connections that wait to say who they are.
const MOST_PENDING: usize = 8;

/// The two tokens are the same, whatever the time says about where they differ.
pub fn same_token(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(1));
    }
    diff == 0
}

/// A name that is fit for the table: no control characters, one space between words, at most `MOST_NAME` characters,
/// never empty, and never "You", which the game's log makes special.
pub fn clean_name(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let joined: String = words.join(" ").chars().filter(|c| !c.is_control()).take(MOST_NAME).collect();
    let name = joined.trim().to_owned();
    if name.is_empty() || name.eq_ignore_ascii_case("you") { "Player".to_owned() } else { name }
}

/// The name of a card for a picture: no control characters, at most 80 characters.
fn clean_avatar(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().to_owned()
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
            let avatar = world.random_card();
            slots.push(Slot::Computer { ai: ai.clone(), name, avatar });
        }
        let n = slots.len();
        Ok(Self {
            world,
            net,
            wake,
            seats: slots,
            people: HashMap::new(),
            computer_decks: vec![None; n],
            matches: vec![Match::new((0..n).collect(), cfg.kind, cfg.games, cfg.planechase)],
            set: false,
            next_id: 1,
            results: Vec::new(),
            gathering: false,
            vacated: Vec::new(),
            host: None,
            event: None,
            event_serial: 0,
            tour: None,
            pending: HashMap::new(),
            live: Arc::new(Mutex::new(cfg.settings.clone())),
            notes,
            auto: false,
            auto_next: false,
            table: None,
            arrivals: 0,
            deals: 0,
            held: Vec::new(),
            store: None,
            dirty: AtomicBool::new(false),
            starting_round: false,
            over: false,
            cfg,
        })
    }

    pub(super) fn note(&self, n: Note) {
        if let Some(tx) = &self.notes {
            let _ = tx.send(n);
        }
    }

    /// Where the room is. With a set of matches: playing while any game is, then between while any match waits for its
    /// next one, then over.
    pub fn phase(&self) -> Phase {
        if !self.set {
            return self.main().phase;
        }
        let any = |p: Phase| self.matches.iter().any(|m| m.phase == p);
        if any(Phase::Playing) {
            Phase::Playing
        } else if any(Phase::Between) {
            Phase::Between
        } else {
            Phase::Over
        }
    }

    /// The first match: an ordinary room's only one.
    fn main(&self) -> &Match {
        &self.matches[0]
    }

    /// The match that this seat of the room is in.
    fn of(&self, seat: usize) -> Option<usize> {
        self.matches.iter().position(|m| m.has(seat))
    }

    /// The match that this person is in.
    fn match_of(&self, key: Key) -> Option<usize> {
        self.people.get(&key).and_then(|p| p.seat).and_then(|s| self.of(s))
    }

    pub fn names(&self) -> Vec<String> {
        self.seats.iter().map(|s| self.name_of(s)).collect()
    }

    fn name_of(&self, s: &Slot) -> String {
        match s {
            Slot::Open | Slot::Nobody => String::new(),
            Slot::Computer { name, .. } => name.clone(),
            Slot::Person(k) => self.people.get(k).map(|p| p.name.clone()).unwrap_or_default(),
        }
    }

    fn person_names(&self) -> Vec<String> {
        self.people.values().map(|p| p.name.clone()).collect()
    }

    fn computer_names(&self) -> Vec<String> {
        self.seats
            .iter()
            .filter_map(|s| match s {
                Slot::Computer { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    /// A name for a computer that nobody at the table has.
    fn fresh_name(&self, avoid: &str) -> String {
        let mut taken = self.person_names();
        taken.extend(self.computer_names());
        taken.push(avoid.to_owned());
        let free = setup::NAMES.iter().find(|n| !taken.iter().any(|t| t.eq_ignore_ascii_case(n)));
        free.map_or_else(|| unique(setup::NAMES[0], &taken), |n| (*n).to_owned())
    }

    /// The seats that a game is played on: those with a person or a computer.
    fn sitting(&self) -> Vec<usize> {
        (0..self.seats.len()).filter(|i| matches!(self.seats[*i], Slot::Person(_) | Slot::Computer { .. })).collect()
    }

    /// The state of the room, as one of its people may see it.
    fn view(&self, you: Option<usize>) -> RoomView {
        let blank = |who: &str| SeatView {
            name: String::new(),
            who: who.into(),
            ready: false,
            deck_ok: false,
            deck_bad: false,
            away: false,
            ai: None,
            avatar: String::new(),
            away_for: None,
            removable: false,
        };
        // somebody in a match is told of that match; an ordinary room has one, on all of its seats
        let mine = you.and_then(|s| self.of(s)).map(|i| &self.matches[i]);
        let order: Vec<usize> = match mine {
            Some(m) => m.seats.clone(),
            None => (0..self.seats.len()).collect(),
        };
        let seats = order
            .iter()
            .map(|i| match &self.seats[*i] {
                Slot::Open => blank("open"),
                Slot::Nobody => blank("nobody"),
                Slot::Computer { ai, name, avatar } => SeatView {
                    name: name.clone(),
                    who: "computer".into(),
                    ready: true,
                    deck_ok: true,
                    deck_bad: false,
                    away: false,
                    ai: Some(ai.clone()),
                    avatar: avatar.clone(),
                    away_for: None,
                    removable: false,
                },
                Slot::Person(k) => {
                    let p = self.people.get(k);
                    let deck_ok = p.is_some_and(|p| p.deck.is_some());
                    // an event's decks are made from its packs
                    let deck_ok = deck_ok || self.event.is_some();
                    // the host does not say "ready": starting is it
                    let ready = if self.host == Some(*k) && self.phase() == Phase::Lobby {
                        deck_ok
                    } else {
                        p.is_some_and(|p| p.ready)
                    };
                    SeatView {
                        name: p.map(|p| p.name.clone()).unwrap_or_default(),
                        who: "person".into(),
                        ready,
                        deck_ok,
                        deck_bad: p.is_some_and(|p| p.deck_bad),
                        away: p.is_some_and(|p| p.away),
                        ai: None,
                        avatar: p.map(|p| p.avatar.clone()).unwrap_or_default(),
                        away_for: self.away_for(*k),
                        removable: you.is_some_and(|you| self.may_remove_away(you, *i)),
                    }
                }
            })
            .collect();
        let own = mine.filter(|_| self.set);
        let planechase = own.map_or(self.cfg.planechase, |m| m.planechase);
        RoomView {
            kind: own.map_or(self.cfg.kind, |m| m.kind).key().to_owned(),
            format: self.cfg.format.clone(),
            planechase: planechase.on(),
            communal: planechase == crate::setup::Planechase::Communal,
            open_lists: self.lists_open(),
            games: own.map_or(self.cfg.games, |m| m.games),
            played: mine.map_or(0, |m| m.played),
            wins: mine.map_or_else(|| vec![0; order.len()], |m| m.wins.clone()),
            phase: mine.map_or_else(|| self.phase(), |m| m.phase).word().to_owned(),
            seats,
            you: you.and_then(|s| order.iter().position(|o| *o == s)),
            sideboard: you.is_some_and(|s| {
                matches!(&self.seats[s], Slot::Person(k) if self.people.get(k).is_some_and(|p| self.may_sideboard(p)))
            }),
            limited: self.event_view(),
            tour: self.tour_view(),
            server: self.table.is_some(),
            yours: self.owns(you),
        }
    }

    /// Whether this person may sideboard now: between two games of their own match. In a draft or sealed event the rest
    /// of the pool is the sideboard, so there is always something to do, but in a Commander draft.
    pub(super) fn may_sideboard(&self, p: &Person) -> bool {
        let Some(m) = p.seat.and_then(|s| self.of(s)).map(|i| &self.matches[i]) else { return false };
        if m.phase != Phase::Between || p.leaving {
            return false;
        }
        if self.event.is_some() {
            self.set && !m.kind.commander() && m.games > 1
        } else {
            (!self.set || self.tour.is_some()) && p.brought.as_ref().is_some_and(|d| sideboard::may(m.kind, m.games, d))
        }
    }

    /// Their own two decks, to who may sideboard in an ordinary room.
    fn tell_yours(&self, p: &Person) {
        if self.may_sideboard(p)
            && let (Some(brought), Some(now)) = (&p.brought, &p.deck)
        {
            p.line.tell(&ToClient::Yours { brought: brought.text(), now: now.text() });
        }
    }

    /// The matches of a set, as everybody may know them.
    pub fn matches(&self) -> Vec<MatchView> {
        if self.set { self.matches.iter().map(Match::view).collect() } else { Vec::new() }
    }

    /// One person is told how the room is.
    fn tell_room(&self, p: &Person) {
        let mut view = self.view(p.seat);
        // who only organises has no seat to tell it by
        view.yours |= self.table.is_some()
            && self.host.and_then(|k| self.people.get(&k)).is_some_and(|host| std::ptr::eq(host, p));
        p.line.tell(&ToClient::Room(view));
        if self.set {
            p.line.tell(&ToClient::Matches { matches: self.matches() });
        }
    }

    /// Everybody gets the state of the room.
    pub(super) fn broadcast(&self) {
        self.touch();
        for p in self.people.values() {
            self.tell_room(p);
        }
    }

    // ---- what comes in --------------------------------------------------------------------------------------------

    pub fn event(&mut self, ev: NetEvent) {
        if self.over {
            return;
        }
        self.expire();
        match ev {
            NetEvent::Joined(key, name) => self.arrived(key, name),
            NetEvent::Message(key, bytes) => self.message(key, &bytes),
            NetEvent::Away(key) => self.away(key, true),
            NetEvent::Back(key) => self.away(key, false),
            NetEvent::Left(key) => self.left(key),
            // the game thread is done, or the host wants the room to look again
            NetEvent::Wake => {}
            NetEvent::Close => return self.close(),
        }
        if self.over {
            return;
        }
        self.advance();
        self.keep(false);
    }

    /// Connections that did not say who they are in time are dropped.
    fn expire(&mut self) {
        let late: Vec<Key> =
            self.pending.iter().filter(|(_, (_, at))| at.elapsed() > GREET_WITHIN).map(|(k, _)| *k).collect();
        for k in late {
            self.pending.remove(&k);
            self.net.drop_player(k, "Too slow.");
        }
    }

    /// Sends a refusal to a connection that has no seat, and drops it.
    fn turn_away(&self, key: Key, word: &str) {
        let line = Remote::new(key, Arc::clone(&self.net), Arc::default());
        line.tell(&ToClient::Gone { why: word.to_owned() });
        self.net.drop_player(key, word);
    }

    /// A connection came in. Nobody is seated before they say who they are (`Hello`).
    fn arrived(&mut self, key: Key, name: String) {
        // all of a tournament may come at the same moment
        let most = if self.tour.is_some() { MOST_PLAYERS + MOST_PENDING } else { MOST_PENDING };
        if self.people.contains_key(&key) || self.pending.len() >= most {
            return self.turn_away(key, why::FULL);
        }
        self.pending.insert(key, (name, Instant::now()));
    }

    fn hello(&mut self, key: Key, token: Option<String>, owner: Option<String>, again: bool) {
        let Some((raw, _)) = self.pending.remove(&key) else { return };
        let back = token.and_then(|t| {
            let t = t.as_bytes();
            // look at everybody, so that the time says nothing about who matched
            let mut found = None;
            for (k, p) in &self.people {
                if same_token(hex(&p.token).as_bytes(), t) && !p.leaving {
                    found = Some(*k);
                }
            }
            found
        });
        match back {
            Some(old) => self.take_over(old, key),
            None if again => return self.turn_away(key, "Your seat at this table is gone."),
            None if owner.as_deref().is_some_and(|t| self.organises() && self.is_owner(t)) => {
                self.joined(key, &raw, false);
            }
            None => self.joined(key, &raw, true),
        }
        if let Some(owner) = owner {
            self.claim(key, &owner);
        }
    }

    /// The person with the connection `old` comes back on `new`: they keep their seat, and the old connection ends.
    fn take_over(&mut self, old: Key, new: Key) {
        // what they are to hear of a tournament goes before anything of a game reaches them
        let tour = self.tour_state(old);
        self.tour_again(old);
        let Some(mut p) = self.people.remove(&old) else { return };
        // the old connection hears why, though it may only look alive
        Remote::new(old, Arc::clone(&self.net), Arc::default()).tell(&ToClient::Gone { why: why::ELSEWHERE.into() });
        self.net.drop_player(old, why::ELSEWHERE);
        p.line.rebind(new);
        p.away = false;
        p.away_since = None;
        if let Some(tour) = tour {
            p.line.tell(&ToClient::Tour { tour: Box::new(tour) });
        }
        p.ctl.away.store(false, Ordering::SeqCst);
        for o in self.people.values() {
            o.ctl.news.store(true, Ordering::SeqCst);
        }
        p.ctl.news.store(true, Ordering::SeqCst);
        for s in &mut self.seats {
            if *s == Slot::Person(old) {
                *s = Slot::Person(new);
            }
        }
        if self.host == Some(old) {
            self.host = Some(new);
        }
        let (name, line, book) = (p.name.clone(), Arc::clone(&p.line), Arc::clone(&p.book));
        let token = hex(&p.token);
        // what was last given to them may not have reached them before the room was given up
        let lost = if std::mem::take(&mut p.restored) { p.given.clone() } else { Vec::new() };
        self.people.insert(new, p);
        line.tell(&ToClient::Welcome {
            name: name.clone(),
            protocol: proto::PROTOCOL,
            token,
            table: self.table_name(),
        });
        if let Some(p) = self.people.get(&new) {
            self.tell_yours(p);
            self.tell_room(p);
        }
        self.deal_again(new);
        // the last question, and how long the log is: the window reads what it lacks
        line.again();
        line.tell(&ToClient::Log { log: book.chunk(usize::MAX) });
        let records = lost.len();
        for (i, proof) in lost.into_iter().enumerate() {
            line.tell(&ToClient::Proof { proof: Box::new(proof), last: i + 1 == records });
        }
        self.show_again(new);
        self.event_again(new);
        self.note(Note::Back(name));
        self.broadcast();
        self.event_tell();
    }

    /// Somebody who is back is shown what they watch, or told how many watch their match.
    fn show_again(&self, key: Key) {
        let Some(p) = self.people.get(&key) else { return };
        if let Some(g) = p.watching.and_then(|id| self.gallery(id)) {
            g.again(&p.line);
        }
        if let Some(m) = self.match_of(key).map(|i| &self.matches[i])
            && let Some(g) = m.gallery.as_ref().filter(|_| m.running())
        {
            p.line.tell(&ToClient::Audience { n: u32::try_from(g.count()).unwrap_or(u32::MAX) });
        }
    }

    /// The name of the table: the host's own player's.
    fn table_name(&self) -> String {
        self.host.and_then(|k| self.people.get(&k)).map(|p| p.name.clone()).unwrap_or_default()
    }

    /// Seats a new person, but who only organises a tournament (`sits` false).
    fn joined(&mut self, key: Key, raw: &str, sits: bool) {
        let mut seat = None;
        if sits {
            if let Some(word) = self.closed_to_new() {
                return self.turn_away(key, word);
            }
            seat = (self.phase() == Phase::Lobby).then(|| self.seats.iter().position(|s| *s == Slot::Open)).flatten();
            if seat.is_none() {
                let word = if self.phase() == Phase::Lobby { why::FULL } else { why::BEGUN };
                return self.turn_away(key, word);
            }
        }
        let name = unique(&clean_name(raw), &self.person_names());
        // a computer with the name of somebody who arrives gets another
        for i in 0..self.seats.len() {
            let same = matches!(&self.seats[i], Slot::Computer { name: n, .. } if n.eq_ignore_ascii_case(&name));
            if same {
                let fresh = self.fresh_name(&name);
                if let Slot::Computer { name: n, .. } = &mut self.seats[i] {
                    *n = fresh;
                }
            }
        }
        let ctl = Arc::new(Ctl::default());
        let line = Arc::new(Remote::new(key, Arc::clone(&self.net), Arc::clone(&ctl)));
        let mut settings = Settings::default();
        Prefs::default().apply(&mut settings);
        let mut token = [0u8; 16];
        super::chance::fill(&mut token);
        self.arrivals += 1;
        let person = Person {
            name: name.clone(),
            avatar: String::new(),
            token,
            seat,
            ready: false,
            deck: None,
            deck_bad: false,
            brought: None,
            away: false,
            away_since: None,
            arrived: self.arrivals,
            bad: 0,
            settings: Arc::new(Mutex::new(settings)),
            stops: Arc::default(),
            ctl,
            line: Arc::clone(&line),
            answers: None,
            book: Arc::default(),
            last_log: None,
            last_list: None,
            log_rush: 0,
            list_rush: 0,
            last_deck: None,
            leaving: false,
            watching: None,
            watched: None,
            last_spectate: None,
            spectate_rush: 0,
            last_act: None,
            act_rush: 0,
            given: Vec::new(),
            restored: false,
        };
        if let Some(seat) = seat {
            self.seats[seat] = Slot::Person(key);
        }
        self.people.insert(key, person);
        let table = self.table_name();
        line.tell(&ToClient::Welcome {
            name: name.clone(),
            protocol: proto::PROTOCOL,
            token: hex(&token),
            table: if table.is_empty() { name.clone() } else { table },
        });
        self.note(Note::Joined(name));
        self.broadcast();
        self.tour_again(key);
    }

    pub(super) fn strike(&mut self, key: Key) {
        let Some(p) = self.people.get_mut(&key) else { return };
        p.bad += 1;
        if p.bad > MOST_BAD {
            self.drop_person(key, "Too many messages that the host could not use.");
        }
    }

    fn message(&mut self, key: Key, bytes: &[u8]) {
        if self.pending.contains_key(&key) {
            // the first thing that is said is who they are; anything else and they are not wanted
            match proto::read(bytes) {
                Some(ToHost::Hello { token, owner, again }) => self.hello(key, token, owner, again),
                _ => {
                    self.pending.remove(&key);
                    self.net.drop_player(key, "Say who you are first.");
                }
            }
            return;
        }
        if !self.people.contains_key(&key) {
            return;
        }
        let Some(m) = proto::read(bytes) else { return self.strike(key) };
        // the game's journal has the answers; the rest of what is said may change the room
        if !matches!(
            m,
            ToHost::Answer { .. }
                | ToHost::Log { .. }
                | ToHost::List { .. }
                | ToHost::Seal { .. }
                | ToHost::Share { .. }
        ) {
            self.touch();
        }
        match m {
            // already seated: a second hello is a way to try tokens
            ToHost::Hello { .. } => self.strike(key),
            ToHost::Manage { seq, what } => self.manage(key, seq, what),
            ToHost::RemoveAway { seat } => self.remove_away(key, seat),
            ToHost::Deck { text } => self.deck(key, &text),
            ToHost::Sideboard { text } => self.sideboard(key, &text),
            ToHost::Ready { ready } => {
                let mut phase = self.match_of(key).map(|i| self.matches[i].phase);
                // before the packs of an event are opened, there is no deck to have
                let drafting = self.event.is_some() && !self.event_begun();
                if drafting {
                    phase = Some(Phase::Lobby);
                }
                let Some(p) = self.people.get_mut(&key) else { return };
                if ready && p.deck.is_none() && !drafting {
                    return self.strike(key);
                }
                if matches!(phase, None | Some(Phase::Playing | Phase::Over)) {
                    return;
                }
                p.ready = ready;
                let name = p.name.clone();
                if ready {
                    self.note(Note::Ready(name));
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
                if !sane || p.watching.is_some() {
                    return self.strike(key);
                }
                let Some(tx) = &p.answers else { return };
                // an answer that the game does not take at once is no use: too many, and they are refused
                if tx.try_send(Answer { q, reply }).is_err() {
                    self.strike(key);
                } else {
                    p.ctl.answered.store(q, Ordering::SeqCst);
                }
            }
            ToHost::Prefs(prefs) => {
                let avatar = clean_avatar(&prefs.avatar);
                if let Some(p) = self.people.get_mut(&key) {
                    if let Ok(mut s) = p.settings.lock() {
                        prefs.apply(&mut s);
                    }
                    if p.avatar != avatar {
                        p.avatar = avatar;
                        self.broadcast();
                    }
                }
            }
            ToHost::Stop { whose, step, on } => {
                let ok = self
                    .people
                    .get(&key)
                    .is_some_and(|p| p.watching.is_none() && p.stops.lock().is_ok_and(|mut s| s.set(whose, step, on)));
                if !ok {
                    self.strike(key);
                }
            }
            ToHost::Log { from, of } => {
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
                // a watched game's log only for who watches or watched it
                let watched = of.filter(|id| p.watching == Some(*id) || p.watched == Some(*id));
                if of.is_some() && watched.is_none() {
                    return self.strike(key);
                }
                let Some(p) = self.people.get(&key) else { return };
                let log = match watched {
                    Some(id) => {
                        let Some(g) = self.gallery(id) else { return };
                        let mut log = g.book().chunk(from as usize);
                        log["of"] = id.into();
                        log
                    }
                    None => p.book.chunk(from as usize),
                };
                p.line.tell(&ToClient::Log { log });
            }
            ToHost::List { seat } => self.send_list(key, seat),
            ToHost::Seal { deal, seal } => self.seal(key, deal, &seal),
            ToHost::Share { deal, share } => self.share(key, deal, &share),
            ToHost::Concede => {
                let playing = self.match_of(key).is_some_and(|i| self.matches[i].phase == Phase::Playing);
                let Some(p) = self.people.get(&key) else { return };
                if p.watching.is_some() {
                    return self.strike(key);
                }
                if playing {
                    p.ctl.conceded.store(true, Ordering::SeqCst);
                }
            }
            ToHost::Vote { allow } => {
                let Some(p) = self.people.get(&key) else { return };
                if p.watching.is_some() {
                    return self.strike(key);
                }
                p.ctl.vote.store(if allow { 1 } else { 2 }, Ordering::SeqCst);
            }
            ToHost::Leave => self.drop_person(key, why::LEFT),
            ToHost::Event { seq, act } => self.event_act(key, seq, act),
            ToHost::Spectate { id } => {
                if self.may_switch(key) {
                    self.spectate(key, id);
                }
            }
            ToHost::StopSpectating => {
                if self.may_switch(key) {
                    self.unwatch(key, Some("stopped"));
                }
            }
        }
    }

    /// A deck of the game that the person plays in, if the decklists are public.
    fn send_list(&mut self, key: Key, seat: usize) {
        let Some(p) = self.people.get_mut(&key) else { return };
        if p.last_list.is_some_and(|t| t.elapsed() < LOG_EVERY) {
            p.list_rush += 1;
            if p.list_rush > 20 {
                self.strike(key);
            }
            return;
        }
        p.list_rush = p.list_rush.saturating_sub(1);
        p.last_list = Some(Instant::now());
        let Some(m) = self.match_of(key).map(|i| &self.matches[i]) else { return };
        if m.phase != Phase::Playing || !self.lists_open() {
            return;
        }
        let (Some(deck), Some(p)) = (m.lists.get(seat), self.people.get(&key)) else { return };
        let list = crate::builder::list(&self.world, deck);
        p.line.tell(&ToClient::List { seat, list });
    }

    /// The seats that Claude has.
    fn claude_seats(&self) -> usize {
        self.seats.iter().filter(|s| matches!(s, Slot::Computer { ai, .. } if ai == crate::claude::NAME)).count()
    }

    /// Whether everybody may look up every deck: the host said so, and Claude sits at the table. Not in the matches of
    /// a draft, a sealed event or a tournament.
    fn lists_open(&self) -> bool {
        let ordinary = !self.set && self.event.is_none() && self.tour.is_none();
        ordinary && self.cfg.open_lists && self.cfg.claude.is_some() && self.claude_seats() > 0
    }

    /// Something changed that people were told before they said they were ready: nobody is ready any more.
    fn nobody_ready(&mut self) {
        for p in self.people.values_mut() {
            p.ready = false;
        }
    }

    /// Makes the decklists public or private. Only a table that may seat Claude has the choice.
    pub fn set_open_lists(&mut self, open: bool) -> Result<(), String> {
        self.in_lobby()?;
        if self.cfg.claude.is_none() {
            return Err("Not at this table.".into());
        }
        if self.cfg.open_lists != open {
            self.cfg.open_lists = open;
            if self.claude_seats() > 0 {
                self.nobody_ready();
            }
            self.broadcast();
        }
        Ok(())
    }

    /// The person plays the next game with the deck that `deck` makes of the name of theirs, and is ready for it.
    pub(super) fn ready_with(&mut self, key: Key, deck: impl FnOnce(&str) -> Deck) {
        let Some(p) = self.people.get_mut(&key) else { return };
        let name = p.deck.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        p.deck = Some(deck(&name));
        p.ready = true;
        let name = p.name.clone();
        self.note(Note::Ready(name));
        self.broadcast();
    }

    /// Reads, checks and keeps a person's deck, and tells them what it found.
    fn deck(&mut self, key: Key, text: &str) {
        // a set is played with the decks that the host's code gave. Once a match is on, the deck stays: a window that is
        // reloaded sends it again, which is no fault
        if self.set || self.event.is_some() || self.tour_begun() || self.main().phase != Phase::Lobby {
            return;
        }
        if self.deck_too_soon(key) {
            return self.strike(key);
        }
        let checked = self.check_deck(text);
        let Some(p) = self.people.get_mut(&key) else { return };
        p.ready = false;
        match checked {
            Ok(deck) => {
                (p.deck, p.deck_bad) = (Some(deck), false);
                p.line.tell(&ToClient::Verdict { ok: true, short: None, long: None });
            }
            Err((short, long)) => {
                (p.deck, p.deck_bad) = (None, true);
                p.line.tell(&ToClient::Verdict { ok: false, short: Some(short), long: Some(long) });
            }
        }
        self.broadcast();
    }

    /// Whether this person sent their last deck only just now; the time is kept either way.
    fn deck_too_soon(&mut self, key: Key) -> bool {
        let Some(p) = self.people.get_mut(&key) else { return false };
        let too_soon = p.last_deck.is_some_and(|t| t.elapsed() < DECK_EVERY);
        p.last_deck = Some(Instant::now());
        too_soon
    }

    /// Takes a person's deck for the next game of the match, if it is the cards that they brought and is legal.
    fn sideboard(&mut self, key: Key, text: &str) {
        // an event has its own way (`Act::Sideboard`)
        if (self.set && self.tour.is_none()) || self.event.is_some() {
            return;
        }
        if self.deck_too_soon(key) {
            return self.strike(key);
        }
        let Some(p) = self.people.get(&key) else { return };
        let brought = p.brought.as_ref().filter(|_| self.may_sideboard(p));
        let checked = match brought {
            None => Err(("Not now".into(), "You can't change your deck now.".into())),
            Some(brought) => self.check_sideboard(text, brought),
        };
        let between = self.match_of(key).is_some_and(|i| self.matches[i].phase == Phase::Between);
        let Some(p) = self.people.get_mut(&key) else { return };
        match checked {
            Ok(deck) => {
                p.deck = Some(deck);
                p.ready = true;
                let name = p.name.clone();
                self.note(Note::Ready(name));
                if let Some(p) = self.people.get(&key) {
                    self.tell_yours(p);
                }
            }
            Err((short, long)) => {
                p.ready &= !between;
                p.line.tell(&ToClient::Verdict { ok: false, short: Some(short), long: Some(long) });
            }
        }
        self.broadcast();
    }

    /// The deck that was brought, with the main deck and sideboard that were sent.
    fn check_sideboard(&self, text: &str, brought: &Deck) -> Result<Deck, (String, String)> {
        let sent = self.check_deck(text)?;
        if !sideboard::same_cards(brought, &sent) {
            return Err(("Other cards".into(), "Those are not the cards of your deck.".into()));
        }
        let deck = Deck { main: sent.main, sideboard: sent.sideboard, ..brought.clone() };
        self.judge(&deck).map(|()| deck)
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
        self.judge(&deck).map(|()| deck)
    }

    /// What the room's kind and format say about a deck.
    fn judge(&self, deck: &Deck) -> Result<(), (String, String)> {
        // a planar deck that a person brings must be one that CR 901.3 allows, if everybody has one of their own
        if self.cfg.planechase == crate::setup::Planechase::Own && !deck.planes.is_empty() {
            let names: Vec<String> = deck.planes.iter().map(|l| l.name.clone()).collect();
            if let Err(e) =
                rf_engine::planechase::check_planar_deck(&self.world.library, &names, self.cfg.people, false)
            {
                return Err((e.clone(), format!("Planar deck: {e}")));
            }
        }
        let format = self.world.format(&self.cfg.format);
        match self.world.problem(self.cfg.kind, format, deck) {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
    }

    fn away(&mut self, key: Key, away: bool) {
        let Some(p) = self.people.get_mut(&key) else {
            // a connection that has not said who it is has nothing to lose
            return;
        };
        if p.leaving {
            return;
        }
        p.away = away;
        p.away_since = away.then(|| p.away_since.unwrap_or_else(Instant::now));
        p.ctl.away.store(away, Ordering::SeqCst);
        p.ctl.news.store(true, Ordering::SeqCst);
        let name = p.name.clone();
        self.note(if away { Note::Away(name) } else { Note::Back(name) });
        // the others hear of it at once
        for o in self.people.values() {
            o.ctl.news.store(true, Ordering::SeqCst);
        }
        self.broadcast();
        if !away && let Some(p) = self.people.get(&key) {
            self.tell_yours(p);
            p.line.again();
            self.show_again(key);
            self.event_again(key);
        }
    }

    // ---- watching ---------------------------------------------------------------------------------------------------

    fn gallery(&self, id: u32) -> Option<&Arc<Gallery>> {
        self.matches.iter().find(|m| m.id == id).and_then(|m| m.gallery.as_ref())
    }

    /// Whether this person may ask to watch or to stop again already: whoever does nothing but that is dropped.
    fn may_switch(&mut self, key: Key) -> bool {
        let Some(p) = self.people.get_mut(&key) else { return false };
        if p.last_spectate.is_some_and(|t| t.elapsed() < SPECTATE_EVERY) {
            p.spectate_rush += 1;
        } else {
            p.spectate_rush = p.spectate_rush.saturating_sub(1);
        }
        p.last_spectate = Some(Instant::now());
        if p.spectate_rush > 8 {
            self.strike(key);
            return false;
        }
        true
    }

    fn spectate(&mut self, key: Key, id: u32) {
        let playing = self.match_of(key).is_some_and(|i| self.matches[i].running());
        let found = self.matches.iter().position(|m| m.id == id && m.running() && m.gallery.is_some());
        let Some(p) = self.people.get(&key) else { return };
        if p.leaving {
            return;
        }
        let refusal = if playing {
            Some("playing")
        } else if found.is_none() {
            Some("over")
        } else {
            None
        };
        if let Some(why) = refusal {
            p.line.tell(&ToClient::Spectating { id, on: false, why: Some(why.to_owned()) });
            return;
        }
        self.unwatch(key, None);
        let (Some(i), Some(p)) = (found, self.people.get_mut(&key)) else { return };
        (p.watching, p.watched) = (Some(id), Some(id));
        self.dirty.store(true, Ordering::Relaxed);
        if let Some(g) = &self.matches[i].gallery {
            g.join(Arc::clone(&p.line));
        }
        self.audience(i);
    }

    /// This person no longer watches, and is told why if there is a reason to say.
    fn unwatch(&mut self, key: Key, why: Option<&str>) {
        let Some(p) = self.people.get_mut(&key) else { return };
        let Some(id) = p.watching.take() else { return };
        self.dirty.store(true, Ordering::Relaxed);
        let Some(i) = self.matches.iter().position(|m| m.id == id) else { return };
        if let Some(g) = &self.matches[i].gallery {
            g.leave(&p.line, why);
        }
        self.audience(i);
    }

    /// The players of a match hear how many watch it, and nothing more.
    fn audience(&self, i: usize) {
        let m = &self.matches[i];
        let Some(g) = &m.gallery else { return };
        let n = u32::try_from(g.count()).unwrap_or(u32::MAX);
        for p in self.people.values() {
            if !p.leaving && p.seat.is_some_and(|s| m.has(s)) {
                p.line.tell(&ToClient::Audience { n });
            }
        }
    }

    /// A match of a set is over: its watchers are told, and its result is reported.
    fn conclude(&mut self, i: usize, error: Option<String>) {
        if !self.set {
            return;
        }
        self.close_gallery(i);
        let result = self.matches[i].result(error);
        self.results.push(result.clone());
        self.note(Note::Result(result));
    }

    /// The watchers of a match that is at its end are told so.
    fn close_gallery(&mut self, i: usize) {
        let m = &self.matches[i];
        let Some(g) = &m.gallery else { return };
        g.close("over");
        for p in self.people.values_mut() {
            if p.watching == Some(m.id) {
                p.watching = None;
            }
        }
    }

    /// The results of the matches of sets that ended since this was last asked.
    pub fn take_results(&mut self) -> Vec<MatchResult> {
        std::mem::take(&mut self.results)
    }

    fn left(&mut self, key: Key) {
        if self.pending.remove(&key).is_some() {
            return;
        }
        self.remove(key);
    }

    /// Says why and removes them.
    fn drop_person(&mut self, key: Key, word: &str) {
        if let Some(p) = self.people.get(&key) {
            p.line.tell(&ToClient::Gone { why: word.to_owned() });
        }
        self.net.drop_player(key, word);
        self.remove(key);
    }

    /// A person goes. During a game of theirs their seat is given up first (they lose), and the seat is cleared when it
    /// is over.
    fn remove(&mut self, key: Key) {
        self.unwatch(key, None);
        if let Some(seat) = self.people.get(&key).and_then(|p| p.seat) {
            self.event_gone(seat);
            self.tour_gone(seat);
        }
        let mine = self.match_of(key);
        let playing = mine.is_some_and(|i| self.matches[i].phase == Phase::Playing);
        let Some(p) = self.people.get_mut(&key) else { return };
        if playing && p.seat.is_some() {
            p.leaving = true;
            p.ctl.conceded.store(true, Ordering::SeqCst);
            // nobody is left to answer them
            p.ctl.away.store(false, Ordering::SeqCst);
            p.ctl.news.store(true, Ordering::SeqCst);
            let nobody = !self.people.values().any(|o| !o.leaving);
            if nobody {
                self.stop();
            }
            for o in self.people.values() {
                o.ctl.news.store(true, Ordering::SeqCst);
            }
            self.broadcast();
            return;
        }
        let name = p.name.clone();
        if let Some(seat) = p.seat {
            self.vacate(seat);
        }
        if self.host == Some(key) {
            self.host = None;
        }
        self.people.remove(&key);
        self.note(Note::Left(name));
        if let Some(i) = mine
            && self.survivors(i)
        {
            self.conclude(i, None);
        }
        self.broadcast();
    }

    /// Between games, a match with fewer than two left is over: the one who stayed has won it. Whether it ended so.
    fn survivors(&mut self, i: usize) -> bool {
        let m = &mut self.matches[i];
        if m.phase != Phase::Between {
            return false;
        }
        let alive: Vec<usize> = m.playing.iter().copied().filter(|s| self.seats[*s] != Slot::Nobody).collect();
        if alive.len() >= 2 {
            return false;
        }
        if let [s] = alive[..] {
            let need = m.games / 2 + 1;
            if let Some(w) = m.wins_mut(s) {
                *w = (*w).max(need);
            }
        }
        m.phase = Phase::Over;
        true
    }

    // ---- what the host's window does ------------------------------------------------------------------------------
    // These are called by the app that opened the room, never from a message of a person: nothing a client sends can
    // reach them. Each checks again what it is asked.

    /// The host's own player is this one: the room does not wait for it to say it is ready, and it names the table.
    pub fn set_host(&mut self, key: Key) {
        self.host = Some(key);
        self.touch();
    }

    pub(super) fn in_lobby(&self) -> Result<(), String> {
        let begun = self.event_begun() || self.tour_begun();
        if self.phase() == Phase::Lobby && !begun { Ok(()) } else { Err("The game has begun.".into()) }
    }

    fn persons(&self) -> usize {
        self.seats.iter().filter(|s| matches!(s, Slot::Person(_))).count()
    }

    /// Everybody is told that their deck was judged again, and nobody is ready any more.
    fn judged_again(&mut self) {
        let keys: Vec<Key> = self.people.keys().copied().collect();
        for k in keys {
            let verdict = self.people.get(&k).and_then(|p| p.deck.as_ref().map(|d| self.judge(d)));
            let Some(p) = self.people.get_mut(&k) else { continue };
            p.ready = false;
            match verdict {
                Some(Ok(())) => p.line.tell(&ToClient::Verdict { ok: true, short: None, long: None }),
                Some(Err((short, long))) => {
                    (p.deck, p.deck_bad) = (None, true);
                    p.line.tell(&ToClient::Verdict { ok: false, short: Some(short), long: Some(long) });
                }
                None => {}
            }
        }
        for i in 0..self.computer_decks.len() {
            if self.computer_decks[i].as_ref().is_some_and(|d| self.judge(d).is_err()) {
                self.computer_decks[i] = None;
            }
        }
        self.broadcast();
    }

    /// Chooses the kind of game. A kind with fewer seats than there are people cannot be chosen.
    pub fn set_kind(&mut self, kind: Kind) -> Result<(), String> {
        self.in_lobby()?;
        if self.event.is_some() {
            return Err("This is a draft.".into());
        }
        // a room that gathers people for sets keeps its seats
        if self.gathering {
            self.cfg.kind = kind;
            self.judged_again();
            return Ok(());
        }
        let (_, high) = kind.opponents();
        let seats = high + 1;
        if self.persons() > seats {
            return Err(format!("{} has room for {seats}.", kind.name()));
        }
        // people who sit beyond the new end move to seats that nobody holds
        let mut now: Vec<Slot> = self.seats.clone();
        let mut moved: Vec<(usize, Slot)> = Vec::new();
        while now.len() > seats {
            let last = now.len() - 1;
            let gone = now.pop().unwrap_or(Slot::Open);
            if matches!(gone, Slot::Person(_)) {
                moved.push((last, gone));
            }
        }
        for (_, slot) in moved {
            let free = now.iter().position(|s| matches!(s, Slot::Open | Slot::Nobody | Slot::Computer { .. }));
            let free = free.ok_or("No seat for everybody.")?;
            now[free] = slot;
        }
        while now.len() < seats {
            now.push(Slot::Open);
        }
        // the people's own places in the table, as they will be told
        for (i, s) in now.iter().enumerate() {
            if let Slot::Person(k) = s
                && let Some(p) = self.people.get_mut(k)
            {
                p.seat = Some(i);
            }
        }
        // computers that moved keep their decks with them
        let mut decks: Vec<Option<Deck>> = vec![None; seats];
        for (i, s) in self.seats.iter().enumerate() {
            if let Slot::Computer { name, .. } = s
                && let Some(j) = now.iter().position(|n| matches!(n, Slot::Computer { name: m, .. } if m == name))
            {
                decks[j] = self.computer_decks.get(i).cloned().flatten();
            }
        }
        self.seats = now;
        self.computer_decks = decks;
        self.matches = vec![Match::new((0..seats).collect(), kind, self.cfg.games, self.cfg.planechase)];
        self.cfg.kind = kind;
        self.judged_again();
        Ok(())
    }

    /// Chooses the format: `Any` or one of Forge's.
    pub fn set_format(&mut self, format: &str) -> Result<(), String> {
        self.in_lobby()?;
        if format != "Any" && self.world.format(format).is_none() {
            return Err("No such format.".into());
        }
        if self.cfg.format != format {
            self.cfg.format = format.to_owned();
            self.judged_again();
        }
        Ok(())
    }

    /// Whether the game is one of Planechase.
    pub fn set_planechase(&mut self, on: bool) -> Result<(), String> {
        self.in_lobby()?;
        let communal = self.cfg.planechase == crate::setup::Planechase::Communal;
        self.cfg.planechase = crate::setup::Planechase::new(on, communal);
        self.judged_again();
        self.broadcast();
        Ok(())
    }

    /// Whether the table plays with one planar deck (CR 901.15), when it plays Planechase.
    pub fn set_communal(&mut self, communal: bool) -> Result<(), String> {
        self.in_lobby()?;
        let on = self.cfg.planechase.on();
        self.cfg.planechase = crate::setup::Planechase::new(on, communal);
        self.judged_again();
        self.broadcast();
        Ok(())
    }

    /// One, three or five games.
    pub fn set_games(&mut self, games: u32) -> Result<(), String> {
        self.in_lobby()?;
        if !matches!(games, 1 | 3 | 5) {
            return Err("A match is one, three or five games.".into());
        }
        self.cfg.games = games;
        self.broadcast();
        Ok(())
    }

    fn seat_free(&self, seat: usize) -> Result<(), String> {
        self.in_lobby()?;
        match self.seats.get(seat) {
            None => Err("No such seat.".into()),
            Some(Slot::Person(_)) => Err("Somebody sits there.".into()),
            Some(_) => Ok(()),
        }
    }

    /// The seat waits for somebody to come.
    pub fn open_seat(&mut self, seat: usize) -> Result<(), String> {
        self.seat_free(seat)?;
        let claude = self.claude_seats();
        self.seats[seat] = Slot::Open;
        self.computer_decks[seat] = None;
        if claude != self.claude_seats() {
            self.nobody_ready();
        }
        self.broadcast();
        Ok(())
    }

    /// The seat stays empty.
    pub fn seat_nobody(&mut self, seat: usize) -> Result<(), String> {
        self.seat_free(seat)?;
        let claude = self.claude_seats();
        self.seats[seat] = Slot::Nobody;
        self.computer_decks[seat] = None;
        if claude != self.claude_seats() {
            self.nobody_ready();
        }
        self.broadcast();
        Ok(())
    }

    /// A computer sits in the seat, with this AI and this deck (the text of a `.dck` file) or one made when the game
    /// begins.
    pub fn seat_computer(&mut self, seat: usize, ai: &str, deck: Option<&str>) -> Result<(), String> {
        self.seat_free(seat)?;
        // Claude sits only where the table has the way to it
        if ai == crate::claude::NAME && self.cfg.claude.is_none() {
            return Err("No such computer player.".into());
        }
        let deck = match deck {
            Some(text) => Some(self.check_deck(text).map_err(|(short, long)| format!("{short}: {long}"))?),
            None => None,
        };
        let name = match &self.seats[seat] {
            Slot::Computer { name, .. } => name.clone(),
            _ => self.fresh_name(""),
        };
        let avatar = match &self.seats[seat] {
            Slot::Computer { avatar, .. } => avatar.clone(),
            _ => self.world.random_card(),
        };
        let claude = self.claude_seats();
        self.seats[seat] = Slot::Computer { ai: ai.to_owned(), name, avatar };
        self.computer_decks[seat] = deck;
        if claude != self.claude_seats() {
            self.nobody_ready();
        }
        self.broadcast();
        Ok(())
    }

    /// Takes a person out of the game, in the lobby or during a match. During a game they lose it and the others go on.
    pub fn remove_person(&mut self, seat: usize) -> Result<(), String> {
        let Some(Slot::Person(k)) = self.seats.get(seat).cloned() else { return Err("Nobody sits there.".into()) };
        if self.host == Some(k) {
            return Err("That is you.".into());
        }
        self.drop_person(k, why::REMOVED);
        self.advance();
        Ok(())
    }

    /// The room's seat of the player who has this number in the game that is played.
    pub fn playing_seat(&self, game_seat: usize) -> Option<usize> {
        self.main().playing.get(game_seat).copied()
    }

    /// Who is away, by name.
    pub fn away_names(&self) -> Vec<String> {
        self.people.values().filter(|p| p.away).map(|p| p.name.clone()).collect()
    }

    /// The seats of this match that a game is played on.
    fn sitting_in(&self, i: usize) -> Vec<usize> {
        let sitting = self.sitting();
        self.matches[i].seats.iter().copied().filter(|s| sitting.contains(s)).collect()
    }

    /// Everybody in this match is ready for its next game.
    fn all_ready(&self, i: usize) -> bool {
        let m = &self.matches[i];
        let host_waits = self.phase() == Phase::Lobby;
        self.sitting_in(i).len() >= 2
            && (self.set || !self.seats.contains(&Slot::Open))
            && self
                .people
                .iter()
                .filter(|(_, p)| p.seat.is_some_and(|s| m.has(s)))
                .all(|(k, p)| !p.leaving && p.deck.is_some() && (p.ready || (host_waits && self.host == Some(*k))))
    }

    fn ordinary(&self) -> Result<(), String> {
        if self.set { Err("A set of matches is on.".into()) } else { Ok(()) }
    }

    /// Begins the match: the computers get their decks, and the first game is played.
    pub fn start(&mut self) -> Result<(), String> {
        if self.event.is_some() {
            return self.event_start();
        }
        if self.tour.is_some() {
            return self.tour_start();
        }
        self.ordinary()?;
        if self.gathering {
            return Err("This room plays sets of matches.".into());
        }
        if self.main().phase != Phase::Lobby {
            return Err("The match has begun.".into());
        }
        if self.seats.contains(&Slot::Open) {
            return Err("A seat is open.".into());
        }
        if self.sitting().len() < 2 {
            return Err("Two have to play.".into());
        }
        if !self.all_ready(0) {
            return Err("Not everybody is ready.".into());
        }
        self.begin()
    }

    /// A deck made for a computer that was given none.
    fn computer_deck(&self, kind: Kind, rng: &rf_engine::rng::JavaRandom) -> Result<Deck, String> {
        let setup =
            setup::Setup { kind: kind.key().into(), format: self.cfg.format.clone(), ..setup::Setup::default() };
        let deck = if kind.commander() { "random:commander" } else { "random:colors" };
        let seat = setup::Seat { deck: deck.into(), ..setup::Seat::default() };
        self.world.deck(&setup, &seat, true, rng)
    }

    fn begin(&mut self) -> Result<(), String> {
        let rng = super::chance::rng();
        for i in 0..self.seats.len() {
            if matches!(self.seats[i], Slot::Computer { .. }) && self.computer_decks[i].is_none() {
                self.computer_decks[i] = Some(self.computer_deck(self.cfg.kind, &rng)?);
            }
        }
        let cfg = (self.cfg.kind, self.cfg.games, self.cfg.planechase);
        let main = &mut self.matches[0];
        (main.kind, main.games, main.planechase) = cfg;
        main.reset();
        for p in self.people.values_mut() {
            p.brought.clone_from(&p.deck);
            p.given.clear();
        }
        self.note(Note::Started(self.cfg.games));
        self.play_next(0)
    }

    /// The next game of the match.
    pub fn next_game(&mut self) -> Result<(), String> {
        self.ordinary()?;
        if self.main().phase != Phase::Between {
            return Err("There is no next game.".into());
        }
        if !self.all_ready(0) {
            return Err("Not everybody is ready.".into());
        }
        self.play_next(0)
    }

    /// After a match: the same people and decks, from the start. They are ready again by saying so.
    pub fn rematch(&mut self) -> Result<(), String> {
        self.ordinary()?;
        if !matches!(self.main().phase, Phase::Over | Phase::Between) {
            return Err("The match is not over.".into());
        }
        self.prove(0);
        self.matches[0].phase = Phase::Lobby;
        self.matches[0].reset();
        for p in self.people.values_mut() {
            p.ready = false;
        }
        self.as_brought();
        self.reopen();
        self.broadcast();
        Ok(())
    }

    /// The match is over: everybody's deck is the one that they brought again.
    fn as_brought(&mut self) {
        for p in self.people.values_mut() {
            if let Some(deck) = p.brought.take() {
                p.deck = Some(deck);
            }
        }
    }

    /// The seats that somebody left during a match are open again.
    fn reopen(&mut self) {
        for i in std::mem::take(&mut self.vacated) {
            if self.seats.get(i) == Some(&Slot::Nobody) {
                self.seats[i] = Slot::Open;
            }
        }
    }

    // ---- sets of matches --------------------------------------------------------------------------------------------

    /// Makes room for this many people and computers, more than one match holds: they join, and `start_matches` seats
    /// them in matches. Only in the lobby. The connection to the internet must have been opened for as many.
    pub fn gather(&mut self, seats: usize) -> Result<(), String> {
        self.in_lobby()?;
        if self.set || seats < self.seats.len() || seats > MOST_SEATS {
            return Err(format!("A room has from {} to {MOST_SEATS} seats here.", self.seats.len()));
        }
        self.seats.resize(seats, Slot::Open);
        self.computer_decks.resize(seats, None);
        self.gathering = true;
        self.matches = vec![Match::new((0..seats).collect(), self.cfg.kind, self.cfg.games, self.cfg.planechase)];
        self.broadcast();
        Ok(())
    }

    /// Starts these matches at once, and says their numbers, in the same order. The room is in the lobby, or every match
    /// of the set before is over. A seat of the room is in one match at most; who is in none sits out.
    pub fn start_matches(&mut self, plans: Vec<MatchPlan>) -> Result<Vec<u32>, String> {
        if if self.set { self.matches.iter().any(Match::running) } else { self.phase() != Phase::Lobby } {
            return Err("A match is being played.".into());
        }
        if plans.is_empty() {
            return Err("No matches.".into());
        }
        let mut taken = vec![false; self.seats.len()];
        for plan in &plans {
            let (low, high) = plan.kind.opponents();
            if plan.seats.len() < low + 1 || plan.seats.len() > high + 1 {
                return Err(format!("{} wants {} to {} players.", plan.kind.name(), low + 1, high + 1));
            }
            if !matches!(plan.games, 1 | 3 | 5) {
                return Err("A match is one, three or five games.".into());
            }
            for (seat, deck) in &plan.seats {
                if taken.get(*seat) != Some(&false) {
                    return Err("A seat is in one match only.".into());
                }
                taken[*seat] = true;
                match &self.seats[*seat] {
                    Slot::Computer { .. } => {}
                    Slot::Person(k) if self.people.get(k).is_some_and(|p| !p.leaving) && deck.is_some() => {}
                    Slot::Person(_) => return Err("A person has no deck.".into()),
                    _ => return Err("Nobody sits in that seat.".into()),
                }
            }
        }
        // the decks first: nothing is changed if one cannot be made
        let rng = super::chance::rng();
        let mut decks: Vec<Option<Deck>> = vec![None; self.seats.len()];
        for plan in &plans {
            for (seat, deck) in &plan.seats {
                decks[*seat] = match deck {
                    None => Some(self.computer_deck(plan.kind, &rng)?),
                    given => given.clone(),
                };
            }
        }
        let names = self.names();
        let mut matches = Vec::new();
        let mut ids = Vec::new();
        for plan in &plans {
            let seats: Vec<usize> = plan.seats.iter().map(|(s, _)| *s).collect();
            let mut m = Match::new(seats, plan.kind, plan.games, setup::Planechase::Off);
            m.id = self.next_id;
            self.next_id += 1;
            m.labels = m.seats.iter().map(|s| names[*s].clone()).collect();
            m.gallery = Some(Arc::new(Gallery::new(m.id)));
            ids.push(m.id);
            matches.push(m);
        }
        for p in self.people.values_mut() {
            p.ready = false;
            (p.watching, p.watched) = (None, None);
            // in a tournament the deck is theirs also while they have no match, and each match begins as it was brought
            let own = self.tour.as_ref().zip(p.seat);
            let own = own.and_then(|(t, s)| t.players.iter().find(|x| x.seat == s)).map(|x| x.deck.clone());
            p.deck = p.seat.and_then(|s| decks[s].clone()).or(own);
            p.brought = self.tour.as_ref().and_then(|_| p.deck.clone());
            p.given.clear();
        }
        self.computer_decks = decks;
        self.matches = matches;
        self.set = true;
        for i in 0..self.matches.len() {
            self.note(Note::Started(self.matches[i].games));
            self.play_or_end(i);
        }
        self.broadcast();
        Ok(ids)
    }

    /// The next game of a match of a set; one that cannot be played ends the match.
    fn play_or_end(&mut self, i: usize) {
        if let Err(e) = self.play_next(i) {
            self.note(Note::Trouble(e.clone()));
            self.matches[i].phase = Phase::Over;
            self.conclude(i, Some(e));
        }
    }

    /// Puts the set of matches away: the room is in its lobby again, with its people and no decks.
    pub fn end_matches(&mut self) -> Result<(), String> {
        if !self.set || self.matches.iter().any(Match::running) {
            return Err("There is no set of matches that is over.".into());
        }
        self.set = false;
        let n = self.seats.len();
        self.matches = vec![Match::new((0..n).collect(), self.cfg.kind, self.cfg.games, self.cfg.planechase)];
        self.computer_decks = vec![None; n];
        self.reopen();
        for p in self.people.values_mut() {
            (p.ready, p.deck, p.watching, p.watched) = (false, None, None, None);
        }
        self.broadcast();
        Ok(())
    }

    fn play_next(&mut self, i: usize) -> Result<(), String> {
        self.touch();
        let order = self.sitting_in(i);
        let n = order.len();
        let names = self.names();
        let mut entries = Vec::new();
        for (game_seat, &seat) in order.iter().enumerate() {
            let entry = match &self.seats[seat] {
                Slot::Computer { ai, .. } => Entry {
                    name: names[seat].clone(),
                    deck: self.computer_decks[seat].clone().ok_or("The computer has no deck.")?,
                    who: Who::Computer(ai.clone()),
                },
                Slot::Person(k) => {
                    let k = *k;
                    let deck = self.people.get(&k).ok_or("A person is missing.")?.deck.clone();
                    let deck = deck.ok_or("A person has no deck.")?;
                    let seated = self.seat_person(k, n, game_seat).ok_or("A person is missing.")?;
                    Entry { name: names[seat].clone(), deck, who: Who::Person(seated) }
                }
                _ => return Err("A seat is open.".into()),
            };
            entries.push(entry);
        }
        let lists = if self.lists_open() { entries.iter().map(|e| e.deck.clone()).collect() } else { Vec::new() };
        let planechase = self.matches[i].planechase;
        if planechase.on() {
            let decks: Vec<(String, Deck)> = entries.iter().map(|e| (e.name.clone(), e.deck.clone())).collect();
            crate::setup::check_planes(&self.world.library, &decks, planechase)?;
        }
        let m = &mut self.matches[i];
        m.names = order.iter().map(|s| names[*s].clone()).collect();
        m.playing = order;
        m.lists = lists;
        m.stop = Arc::new(AtomicBool::new(false));
        for p in self.people.values_mut() {
            if p.seat.is_some_and(|s| m.has(s)) {
                p.ready = false;
            }
        }
        let mulligan = runner::rule_of(&self.live);
        let seats = entries.iter().map(|e| Place {
            name: e.name.clone(),
            person: matches!(e.who, Who::Person(_)),
            deck: e.deck.clone(),
        });
        let terms = Terms::new(m.kind, planechase, mulligan, seats.collect()).text();
        let plan = Plan {
            kind: m.kind,
            entries,
            seed: 0,
            online: true,
            planning: self.cfg.settings.planning,
            planechase,
            live: Arc::clone(&self.live),
            stop: Arc::clone(&m.stop),
            spy: self.cfg.spy.clone(),
            key: None,
            mulligan: Some(mulligan),
            puzzle: None,
            claude: self.cfg.claude.clone(),
            open_lists: self.cfg.open_lists,
        };
        self.deals += 1;
        let secret = super::chance::key();
        let none = vec![None; plan.entries.len()];
        let dealing =
            Dealing { deal: self.deals, secret, terms, seals: none.clone(), sealed: false, shares: none, plan };
        m.dealing = Some(Box::new(dealing));
        m.phase = Phase::Playing;
        self.tell_deal(i, None);
        // for a set, whoever calls says it to everybody, once for all
        if !self.set {
            self.broadcast();
        }
        Ok(())
    }

    /// The person's end of a new game of `n`, in which they are player `game_seat`: a way for their answers, a log
    /// and their stops.
    fn seat_person(&mut self, key: Key, n: usize, game_seat: usize) -> Option<Seated> {
        let p = self.people.get_mut(&key)?;
        let (tx, rx) = mpsc::sync_channel(MOST_WAITING);
        p.answers = Some(tx);
        p.book = Arc::default();
        p.ctl.conceded.store(false, Ordering::SeqCst);
        p.ctl.answered.store(0, Ordering::SeqCst);
        p.line.forget();
        if let Ok(settings) = p.settings.lock()
            && let Ok(mut stops) = p.stops.lock()
        {
            *stops = GameStops::start_as(n, game_seat, &settings);
        }
        Some(Seated {
            line: Arc::clone(&p.line) as Arc<dyn crate::seat::Line>,
            answers: rx,
            stops: Arc::clone(&p.stops),
            settings: Arc::clone(&p.settings),
            ctl: Arc::clone(&p.ctl),
            book: Arc::clone(&p.book),
        })
    }

    // ---- the shuffle and the record (`deal.rs`) ---------------------------------------------------------------------

    /// Somebody's program is new here: if a game is being dealt, it has to know of it.
    fn deal_again(&mut self, key: Key) {
        let seat = self.people.get(&key).and_then(|p| p.seat);
        let Some(i) = self.match_of(key) else { return };
        let m = &self.matches[i];
        let Some(at) = m.playing.iter().position(|o| Some(*o) == seat) else { return };
        let Some(d) = &m.dealing else { return };
        if d.seals[at].is_none() {
            self.tell_deal(i, Some(key));
        } else if d.shares[at].is_none() {
            // the number went with the program that had it
            self.deal_anew(i);
        }
    }

    /// Tells everybody at the table, or only this person, of the deal.
    fn tell_deal(&self, i: usize, only: Option<Key>) {
        let m = &self.matches[i];
        let Some(d) = &m.dealing else { return };
        let message = ToClient::Deal { deal: d.deal, commit: hex(&commit(&d.secret, &d.terms)) };
        self.tell_table(i, only, &message);
    }

    fn tell_table(&self, i: usize, only: Option<Key>, message: &ToClient) {
        for seat in &self.matches[i].playing {
            if let Slot::Person(k) = self.seats[*seat]
                && only.is_none_or(|o| o == k)
                && let Some(p) = self.people.get(&k)
            {
                p.line.tell(message);
            }
        }
    }

    /// The same game is dealt again, with another secret and other numbers.
    fn deal_anew(&mut self, i: usize) {
        let Some(d) = &mut self.matches[i].dealing else { return };
        self.deals += 1;
        let n = d.shares.len();
        (d.deal, d.secret, d.sealed) = (self.deals, super::chance::key(), false);
        (d.seals, d.shares) = (vec![None; n], vec![None; n]);
        self.tell_deal(i, None);
    }

    /// The deal of that number that is going on at this person's table, and their seat in the game.
    fn dealing_of(&mut self, key: Key, deal: u32) -> Option<(&mut Dealing, usize)> {
        let seat = self.people.get(&key).and_then(|p| p.seat);
        let i = self.match_of(key)?;
        let m = &mut self.matches[i];
        let at = m.playing.iter().position(|o| Some(*o) == seat)?;
        Some((m.dealing.as_deref_mut().filter(|d| d.deal == deal)?, at))
    }

    /// The hash of a person's number. Only the first one counts.
    fn seal(&mut self, key: Key, deal: u32, seal: &str) {
        let Some(seal) = unhex(seal) else { return self.strike(key) };
        // (one for a deal that is over is of no use, and no fault)
        if let Some((d, at)) = self.dealing_of(key, deal)
            && !d.sealed
        {
            d.seals[at].get_or_insert(seal);
        }
    }

    /// A person's number, which has to be the one that they said the hash of.
    fn share(&mut self, key: Key, deal: u32, share: &str) {
        let Some(share) = unhex(share) else { return self.strike(key) };
        let Some((d, at)) = self.dealing_of(key, deal) else { return };
        if d.sealed && d.seals[at] == Some(super::deal::seal(&share)) {
            d.shares[at] = Some(share);
        } else {
            self.strike(key);
        }
    }

    /// Whether a person sits here who is not about to leave for good.
    fn present(&self, seat: usize) -> bool {
        matches!(&self.seats[seat], Slot::Person(k) if self.people.get(k).is_some_and(|p| !p.leaving))
    }

    /// Goes on with the deals: everybody gets the hashes when all are there, and the game begins when all numbers are.
    fn deal_step(&mut self) {
        for i in 0..self.matches.len() {
            let m = &self.matches[i];
            let Some(d) = &m.dealing else { continue };
            let stopped = m.stop.load(Ordering::SeqCst);
            // who left has no part in it
            let here = |at: usize| self.present(m.playing[at]);
            let seats = 0..m.playing.len();
            if !stopped && !d.sealed {
                if seats.clone().any(|at| here(at) && d.seals[at].is_none()) {
                    continue;
                }
                let seals: Vec<_> = seats.clone().map(|at| d.seals[at].filter(|_| here(at))).collect();
                let deal = d.deal;
                let told = seals.iter().map(|s| s.as_ref().map(|s| hex(s))).collect();
                if let Some(d) = &mut self.matches[i].dealing {
                    (d.seals, d.sealed) = (seals, true);
                }
                self.tell_table(i, None, &ToClient::Seals { deal, seals: told });
            }
            if !stopped {
                let m = &self.matches[i];
                let Some(d) = &m.dealing else { continue };
                let open = |at: usize| d.seals[at].is_some() && d.shares[at].is_none();
                // somebody left when the others' hashes were known, and their number is not
                let left = seats.clone().any(|at| open(at) && !self.present(m.playing[at]));
                let waits = seats.clone().any(open);
                if left {
                    self.deal_anew(i);
                }
                if waits {
                    continue;
                }
            }
            let m = &mut self.matches[i];
            let Some(d) = m.dealing.take() else { continue };
            if stopped {
                if let Ok(mut done) = m.done.lock() {
                    *done = Some(Ok(None));
                }
                continue;
            }
            let Dealing { deal, secret, terms, shares, mut plan, .. } = *d;
            plan.key = Some(self.cfg.key.unwrap_or_else(|| super::deal::key(&secret, &terms, &shares)));
            m.dealt = Some(Proof {
                deal,
                secret: hex(&secret),
                shares: shares.iter().map(|s| s.as_ref().map(|s| hex(s))).collect(),
                terms,
                ..Proof::default()
            });
            m.doubtful = false;
            let undo = self.journal_of(i, &plan);
            self.spawn_game(i, plan, undo);
        }
    }

    /// The thread of the game of match `i`, with its journal.
    fn spawn_game(&mut self, i: usize, plan: Plan, undo: Arc<Undo>) {
        // a game that is brought back after the round's time was over
        if self.tour_time_over() {
            undo.time_over();
        }
        self.matches[i].undo = Some(Arc::clone(&undo));
        let m = &self.matches[i];
        let (world, done, wake) = (Arc::clone(&self.world), Arc::clone(&m.done), self.wake.clone());
        let gallery = m.gallery.clone();
        let spawned = std::thread::Builder::new().name("game".into()).stack_size(64 << 20).spawn(move || {
            // a game that panics (a bug) ends that game, not the host
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runner::play_recorded(&world, plan, gallery, undo)
            }))
            .unwrap_or_else(|_| Err("The game stopped: something went wrong inside it.".to_owned()));
            if let Ok(mut d) = done.lock() {
                *d = Some(result);
            }
            let _ = wake.send(NetEvent::Wake);
        });
        if let Err(e) = spawned
            && let Ok(mut done) = self.matches[i].done.lock()
        {
            *done = Some(Err(e.to_string()));
        }
    }

    /// Keeps the record of the game that was just played, one for each of its people.
    fn record(&mut self, i: usize, tape: Option<&str>) {
        let m = &mut self.matches[i];
        let Some(dealt) = m.dealt.take() else { return };
        // a journal that may lack its end gives no tape to play again
        let tape = tape.filter(|_| !m.doubtful);
        for &seat in &m.playing {
            if let Slot::Person(k) = &self.seats[seat]
                && let Some(p) = self.people.get(k)
            {
                let marks = p.line.marks();
                let marks = if m.doubtful { Vec::new() } else { marks };
                let last_turn = m.undo.as_ref().and_then(|u| u.cut());
                let proof = Proof { tape: tape.map(str::to_owned), marks, last_turn, ..dealt.clone() };
                m.proofs.push((seat, proof));
            }
        }
    }

    /// The records of a match go to its people. In an event they are kept until the event is over: they have everybody's
    /// deck.
    fn prove(&mut self, i: usize) {
        let proofs = std::mem::take(&mut self.matches[i].proofs);
        // (in a tournament as in an event: the records have everybody's deck)
        if self.event.is_some() || self.tour.is_some() {
            self.held.extend(proofs);
        } else {
            self.give(proofs);
        }
    }

    fn give(&mut self, proofs: Vec<(usize, Proof)>) {
        if proofs.is_empty() {
            return;
        }
        self.touch();
        for (seat, _) in &proofs {
            if let Slot::Person(k) = &self.seats[*seat]
                && let Some(p) = self.people.get_mut(k)
            {
                p.given.clear();
            }
        }
        let mut left = vec![0usize; self.seats.len()];
        for (seat, _) in &proofs {
            left[*seat] += 1;
        }
        for (seat, mut proof) in proofs {
            left[seat] -= 1;
            // a game that went on for so long that its record is not sent in one message can't be checked
            if proof.tape.as_ref().is_some_and(|t| t.len() + 8 * proof.marks.len() > MOST_RECORD) {
                (proof.tape, proof.marks) = (None, Vec::new());
            }
            if let Slot::Person(k) = &self.seats[seat]
                && let Some(p) = self.people.get_mut(k)
            {
                p.given.push(proof.clone());
                p.line.tell(&ToClient::Proof { proof: Box::new(proof), last: left[seat] == 0 });
            }
        }
    }

    /// Gives out the records of the matches that are over.
    fn prove_step(&mut self) {
        for i in 0..self.matches.len() {
            if self.matches[i].phase == Phase::Over && !self.matches[i].proofs.is_empty() {
                self.prove(i);
            }
        }
        if !self.held.is_empty()
            && self.event_stage().is_none_or(|s| s == super::event_msg::Stage::Over)
            && (self.tour.is_none() || self.tour_stage() == Some(TourStage::Over))
        {
            let held = std::mem::take(&mut self.held);
            self.give(held);
        }
    }

    /// Game threads that are done: count the games, tell everybody, and go on.
    fn finish(&mut self) {
        for i in 0..self.matches.len() {
            let result = self.matches[i].done.lock().ok().and_then(|mut d| d.take());
            if let Some(result) = result {
                self.finish_game(i, result);
            }
        }
    }

    fn finish_game(&mut self, i: usize, result: Done) {
        // no new game of a match begins once the round's time is over
        let timed = self.tour_time_over();
        self.matches[i].phase = Phase::Between;
        // those who gave up the seat for good go now, and their seats stay empty
        let gone: Vec<Key> = self
            .people
            .iter()
            .filter(|(_, p)| p.leaving && p.seat.is_some_and(|s| self.matches[i].has(s)))
            .map(|(k, _)| *k)
            .collect();
        match result {
            Ok(Some(f)) => {
                let m = &mut self.matches[i];
                m.played += 1;
                if let Some(seat) = f.winner.and_then(|g| m.playing.get(g).copied())
                    && let Some(w) = m.wins_mut(seat)
                {
                    *w += 1;
                }
                if self.set {
                    for (g, points) in crate::limited::pods::points_of(&f.game).into_iter().enumerate() {
                        let place = m.playing.get(g).and_then(|seat| m.seats.iter().position(|s| s == seat));
                        if let Some(total) = place.and_then(|at| m.points.get_mut(at)) {
                            *total += points;
                        }
                    }
                }
                // the seats of those who left are empty now; with fewer than two left the match is over
                for k in &gone {
                    if let Some(p) = self.people.remove(k) {
                        if let Some(seat) = p.seat {
                            self.vacate(seat);
                        }
                        self.note(Note::Left(p.name));
                    }
                }
                self.survivors(i);
                let m = &mut self.matches[i];
                let over = m.decided() || m.phase == Phase::Over || timed;
                if over {
                    m.phase = Phase::Over;
                }
                let score = m.score();
                let winner = m.winner();
                let m = &self.matches[i];
                for (game_seat, &seat) in m.playing.iter().enumerate() {
                    if let Slot::Person(k) = &self.seats[seat]
                        && let Some(p) = self.people.get(k)
                    {
                        let mut score = score.clone();
                        score["sideboard"] = self.may_sideboard(p).into();
                        self.tell_yours(p);
                        let o: Over = f.over(game_seat, score);
                        crate::seat::Line::over(&*p.line, o);
                    }
                }
                self.record(i, Some(&f.tape));
                self.note(Note::Game(f.text.clone()));
                if over {
                    if self.set {
                        self.conclude(i, None);
                    } else {
                        let winner = winner.map(|s| self.names()[s].clone());
                        self.note(Note::Match(winner));
                    }
                }
            }
            Ok(None) => {
                // the game was stopped: an ordinary room goes back to its lobby, a match of a set is at its end
                self.matches[i].phase = if self.set { Phase::Over } else { Phase::Lobby };
                self.as_brought();
                self.clear_gone(&gone);
                self.close_gallery(i);
            }
            Err(e) => {
                self.note(Note::Trouble(e.clone()));
                self.record(i, None);
                self.matches[i].phase = Phase::Over;
                self.clear_gone(&gone);
                self.conclude(i, Some(e));
            }
        }
        let m = &self.matches[i];
        for p in self.people.values_mut() {
            if p.seat.is_some_and(|s| m.has(s)) {
                p.answers = None;
                p.ctl.conceded.store(false, Ordering::SeqCst);
                p.ctl.answered.store(0, Ordering::SeqCst);
            }
        }
        self.broadcast();
    }

    fn clear_gone(&mut self, gone: &[Key]) {
        for k in gone {
            if let Some(p) = self.people.remove(k)
                && let Some(seat) = p.seat
            {
                self.vacate(seat);
            }
        }
    }

    /// Somebody has left this seat. In a match it stays empty: nobody comes in once it has begun.
    fn vacate(&mut self, seat: usize) {
        if self.phase() == Phase::Lobby && !self.event_begun() && !self.tour_begun() {
            self.seats[seat] = Slot::Open;
            return;
        }
        // whoever goes from a match that is not over has forfeited it
        if self.set
            && let Some(m) = self.matches.iter_mut().find(|m| m.has(seat) && m.phase != Phase::Over)
        {
            m.left.push(seat);
        }
        self.seats[seat] = Slot::Nobody;
        // the seats of an event stay empty to its end
        if !self.event_begun() && !self.tour_begun() {
            self.vacated.push(seat);
        }
    }

    /// Does what the room does by itself: finishes the games that are done, starts the next game of a match of a set
    /// when its players are ready, and with `auto` does the same for an ordinary room.
    pub fn advance(&mut self) {
        self.look_after_table();
        self.go_on();
        // a game that began just now may have nobody to wait for
        self.deal_step();
    }

    fn go_on(&mut self) {
        self.deal_step();
        self.finish();
        // before a set of an event is put away, and after its last round is counted
        self.prove_step();
        self.event_step();
        self.tour_step();
        self.prove_step();
        if self.set {
            let mut begun = false;
            for i in 0..self.matches.len() {
                if self.matches[i].phase == Phase::Between && self.all_ready(i) {
                    self.play_or_end(i);
                    begun = true;
                }
            }
            if begun {
                self.broadcast();
                self.event_step();
            }
            return;
        }
        let next = self.auto || self.auto_next;
        match self.main().phase {
            Phase::Lobby if self.auto && !self.gathering && self.all_ready(0) => {
                if let Err(e) = self.start() {
                    self.note(Note::Trouble(e));
                }
            }
            // the friends stay at the table, and may play another match
            Phase::Over if self.auto_next => {
                let _ = self.rematch();
            }
            Phase::Between if next && self.all_ready(0) => {
                if let Err(e) = self.next_game() {
                    self.note(Note::Trouble(e));
                }
            }
            _ => {}
        }
    }

    /// Ends the game and sends everybody away.
    fn close(&mut self) {
        self.stop();
        let mut proofs = std::mem::take(&mut self.held);
        proofs.extend(self.matches.iter_mut().flat_map(|m| std::mem::take(&mut m.proofs)));
        self.give(proofs);
        for (key, p) in self.people.drain() {
            p.line.tell(&ToClient::Gone { why: why::CLOSED.into() });
            self.net.drop_player(key, why::CLOSED);
        }
        for (key, _) in self.pending.drain() {
            self.net.drop_player(key, why::CLOSED);
        }
        // nothing is left of a room that is closed
        self.over = true;
        if let Some(store) = self.store.take() {
            store.delete();
        }
    }

    /// Ends the games that are played, if any.
    pub fn stop(&self) {
        // (a game that is not dealt yet ends when the room looks again)
        for m in &self.matches {
            m.stop.store(true, Ordering::SeqCst);
        }
    }

    /// For tests: how many people are in the room.
    pub fn people(&self) -> usize {
        self.people.len()
    }

    pub fn score_now(&self) -> Value {
        self.main().score()
    }

    /// For tests: the state as the person in this seat is told it.
    pub fn view_of(&self, seat: usize) -> RoomView {
        self.view(Some(seat))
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
        host: Option<rf_net::Host>,
        cfg: Config,
        notes: Option<Sender<Note>>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let gateway = Gateway::new(host, tx.clone());
        let room =
            Arc::new(Mutex::new(Room::new(world, Arc::clone(&gateway) as Arc<dyn Net>, tx.clone(), cfg, notes)?));
        Self::run(room, gateway, tx, rx)
    }

    /// Starts the thread of a room.
    fn run(
        room: Arc<Mutex<Room>>,
        gateway: Arc<Gateway>,
        tx: Sender<NetEvent>,
        rx: mpsc::Receiver<NetEvent>,
    ) -> Result<Self, String> {
        let pumped = Arc::clone(&room);
        let thread = std::thread::Builder::new()
            .name("room".into())
            .spawn(move || {
                loop {
                    // a moment without news: the room looks at connections that said nothing, and at the time of a pick
                    let ev = match rx.recv_timeout(Duration::from_millis(250)) {
                        Ok(ev) => ev,
                        Err(mpsc::RecvTimeoutError::Timeout) => NetEvent::Wake,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let closed = ev == NetEvent::Close;
                    let mut over = false;
                    if let Ok(mut room) = pumped.lock() {
                        room.event(ev);
                        over = room.over;
                    }
                    if closed || over {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { room, gateway, tx, thread: Some(thread) })
    }

    /// The room looks again.
    fn wake(&self) {
        let _ = self.tx.send(NetEvent::Wake);
    }

    /// Closes the room for good.
    fn close(mut self) {
        self.say_close();
    }

    fn say_close(&mut self) {
        // the room's thread ends the game; whoever panics while they hold the room must not wait for it
        let _ = self.tx.send(NetEvent::Close);
        if let Some(t) = self.thread.take().filter(|_| !std::thread::panicking()) {
            let _ = t.join();
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The host's own player joins, and the room knows it as the one that the host's window speaks for.
    pub fn join_host(&self, name: &str) -> Arc<super::net::MemLink> {
        let link = Arc::new(self.gateway.memory.join(name));
        self.lock().set_host(link.key);
        link
    }

    /// The code to give to the others, if the room is on the internet.
    pub fn code(&self) -> Option<String> {
        self.gateway.code()
    }
}

impl Drop for Server {
    /// Closes the room. Its thread goes, and with it the last hold on the connection, which ends the code. A room that
    /// is kept on disk is only given up: it ends with `Server::end` (or `NetEvent::Close`), not with the program.
    fn drop(&mut self) {
        if self.thread.is_none() {
            return;
        }
        let kept = !std::thread::panicking() && self.lock().store.is_some();
        if kept { self.put_away() } else { self.say_close() }
    }
}
