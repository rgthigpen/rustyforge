//! A room that is kept on disk (`online::save`) and brought back: what its snapshot says, and how a game that was
//! being played is played again from its journal up to where it was. Nothing is sent meanwhile; a person is away until
//! they come with their token, and whoever is asked then gets the question that was open.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rf_engine::Mulligan;
use serde::{Deserialize, Serialize};

use super::{Config, Match, Note, Person, Phase, Room, Server, Slot, owning};
use crate::decks::Deck;
use crate::formats::Kind;
use crate::limited::Limited;
use crate::online::deal::{Proof, Terms, hex, unhex};
use crate::online::event::OnlineEvent;
use crate::online::event::saved::SavedEvent;
use crate::online::gallery::Gallery;
use crate::online::matches::MatchResult;
use crate::online::net::{Gateway, Key, Net, Remote};
use crate::online::runner::{Entry, Plan, Who};
use crate::online::save::{Header, Store};
use crate::online::table::Spy;
use crate::online::tour::Tour;
use crate::online::tour::saved::SavedTour;
use crate::seat::Ctl;
use crate::setup::{Planechase, Settings};
use crate::stops::GameStops;
use crate::undo::Undo;
use crate::world::World;

/// A person who is brought back has a key from here down until they come: no connection ever has one.
const NOBODYS_KEY: Key = Key::MAX;

#[derive(Serialize, Deserialize)]
enum SavedSlot {
    Open,
    Nobody,
    Computer { ai: String, name: String, avatar: String },
    Person(Key),
}

#[derive(Serialize, Deserialize)]
struct SavedPerson {
    key: Key,
    name: String,
    avatar: String,
    token: String,
    seat: Option<usize>,
    ready: bool,
    deck: Option<Deck>,
    brought: Option<Deck>,
    settings: Settings,
    stops: GameStops,
    leaving: bool,
    watching: Option<u32>,
    watched: Option<u32>,
    ending: Option<String>,
    given: Vec<Proof>,
    /// The order in which they sat down: who the table passes to.
    arrived: u32,
    #[serde(default)]
    deck_bad: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedMatch {
    id: u32,
    seats: Vec<usize>,
    kind: String,
    games: u32,
    planechase: (bool, bool),
    phase: Phase,
    played: u32,
    wins: Vec<u32>,
    points: Vec<u32>,
    playing: Vec<usize>,
    names: Vec<String>,
    labels: Vec<String>,
    left: Vec<usize>,
    proofs: Vec<(usize, Proof)>,
    watchable: bool,
    /// The deal of the game that is played, and of one that is being dealt.
    running: Option<u32>,
    dealing: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    /// First, and read by itself: the rest may look different in another version.
    version: String,
    kind: String,
    format: String,
    games: u32,
    planechase: (bool, bool),
    people_wanted: usize,
    computers: Vec<String>,
    settings: Settings,
    key: Option<String>,
    auto: bool,
    auto_next: bool,
    seats: Vec<SavedSlot>,
    people: Vec<SavedPerson>,
    computer_decks: Vec<Option<Deck>>,
    matches: Vec<SavedMatch>,
    set: bool,
    gathering: bool,
    vacated: Vec<usize>,
    deals: u32,
    next_id: u32,
    results: Vec<MatchResult>,
    /// The records that are kept until the end, each in a file of its own that is written once: by the seat they are
    /// for and the deal.
    held: Vec<(usize, u32)>,
    host: Option<Key>,
    event: Option<SavedEvent>,
    event_serial: u32,
    arrivals: u32,
    /// Set for a server's table.
    table: Option<owning::SavedTable>,
    #[serde(default)]
    tour: Option<SavedTour>,
}

/// A match whose game was on: the deal of the game that was played, and of one that was being dealt.
type WasOn = (usize, Option<u32>, Option<u32>);

fn flags(p: Planechase) -> (bool, bool) {
    (p.on(), p == Planechase::Communal)
}

impl Room {
    /// Something of the room changed that lasts: it is written down when the room is done with what it does.
    pub(crate) fn touch(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    fn snapshot(&self, version: &str) -> Snapshot {
        Snapshot {
            version: version.to_owned(),
            kind: self.cfg.kind.key().to_owned(),
            format: self.cfg.format.clone(),
            games: self.cfg.games,
            planechase: flags(self.cfg.planechase),
            people_wanted: self.cfg.people,
            computers: self.cfg.computers.clone(),
            settings: self.live.lock().map(|s| s.clone()).unwrap_or_default(),
            key: self.cfg.key.map(|k| hex(&k)),
            auto: self.auto,
            auto_next: self.auto_next,
            seats: self
                .seats
                .iter()
                .map(|s| match s {
                    Slot::Open => SavedSlot::Open,
                    Slot::Nobody => SavedSlot::Nobody,
                    Slot::Computer { ai, name, avatar } => {
                        SavedSlot::Computer { ai: ai.clone(), name: name.clone(), avatar: avatar.clone() }
                    }
                    Slot::Person(k) => SavedSlot::Person(*k),
                })
                .collect(),
            people: {
                let mut all: Vec<SavedPerson> = self
                    .people
                    .iter()
                    .map(|(key, p)| SavedPerson {
                        key: *key,
                        name: p.name.clone(),
                        avatar: p.avatar.clone(),
                        token: hex_of(&p.token),
                        seat: p.seat,
                        ready: p.ready,
                        deck: p.deck.clone(),
                        brought: p.brought.clone(),
                        settings: p.settings.lock().map(|s| s.clone()).unwrap_or_default(),
                        stops: p.stops.lock().map(|s| s.clone()).unwrap_or_default(),
                        leaving: p.leaving,
                        watching: p.watching,
                        watched: p.watched,
                        ending: p.line.ending().and_then(|b| String::from_utf8(b).ok()),
                        given: p.given.clone(),
                        arrived: p.arrived,
                        deck_bad: p.deck_bad,
                    })
                    .collect();
                // the same room is the same text
                all.sort_by_key(|p| p.key);
                all
            },
            computer_decks: self.computer_decks.clone(),
            matches: self
                .matches
                .iter()
                .map(|m| SavedMatch {
                    id: m.id,
                    seats: m.seats.clone(),
                    kind: m.kind.key().to_owned(),
                    games: m.games,
                    planechase: flags(m.planechase),
                    phase: m.phase,
                    played: m.played,
                    wins: m.wins.clone(),
                    points: m.points.clone(),
                    playing: m.playing.clone(),
                    names: m.names.clone(),
                    labels: m.labels.clone(),
                    left: m.left.clone(),
                    proofs: m.proofs.clone(),
                    watchable: m.gallery.is_some(),
                    running: m.dealt.as_ref().filter(|_| m.phase == Phase::Playing).map(|p| p.deal),
                    dealing: m.dealing.as_ref().map(|d| d.deal),
                })
                .collect(),
            set: self.set,
            gathering: self.gathering,
            vacated: self.vacated.clone(),
            deals: self.deals,
            next_id: self.next_id,
            results: self.results.clone(),
            held: self.held.iter().map(|(seat, proof)| (*seat, proof.deal)).collect(),
            host: self.host,
            event: self.event.as_ref().map(|e| e.saved()),
            event_serial: self.event_serial,
            arrivals: self.arrivals,
            table: self.table.as_ref().map(owning::Table::saved),
            tour: self.tour.as_ref().map(|t| t.saved()),
        }
    }

    /// Writes the snapshot, if there is a store and something changed. `now`: also if nothing says that it did.
    pub(in crate::online) fn keep(&mut self, now: bool) {
        // what changed stays marked until the round has begun
        if self.starting_round {
            return;
        }
        if !self.dirty.swap(false, Ordering::Relaxed) && !now {
            return;
        }
        let Some(version) = self.store.as_ref().map(|s| s.version().to_owned()) else { return };
        let text = serde_json::to_string(&self.snapshot(&version));
        let running: Vec<u32> = self
            .matches
            .iter()
            .filter(|m| m.phase == Phase::Playing)
            .filter_map(|m| m.dealt.as_ref().map(|p| p.deal))
            .collect();
        let Some(store) = &mut self.store else { return };
        for (seat, proof) in &self.held {
            if let Err(e) = store.write_held(*seat, proof.deal, proof) {
                let trouble = format!("A record could not be saved: {e}");
                if let Some(n) = &self.notes {
                    let _ = n.send(Note::Trouble(trouble));
                }
            }
        }
        match text.map_err(|e| e.to_string()).and_then(|t| store.write_room(t)) {
            Ok(()) => store.keep_only(&running),
            Err(e) => self.note(Note::Trouble(format!("The table could not be saved: {e}"))),
        }
    }

    /// The journal of the game that is about to be played by the match `i`, if the room is kept: begun, and the
    /// snapshot says that the game is on.
    pub(super) fn journal_of(&mut self, i: usize, plan: &Plan) -> Arc<Undo> {
        let undo = Undo::default();
        let header = self.store.as_ref().zip(self.matches[i].dealt.clone()).zip(plan.key).map(|((_, proof), key)| {
            let ais = plan.entries.iter().map(|e| match &e.who {
                Who::Computer(ai) => Some(ai.clone()),
                Who::Person(_) => None,
            });
            Header {
                deal: proof.deal,
                key: hex(&key),
                proof,
                ais: ais.collect(),
                planning: plan.planning,
                boot: String::new(),
            }
        });
        if let Some(header) = header
            && let Some(log) = self.store.as_ref().and_then(|s| s.begin(header))
        {
            for (at, seat) in self.matches[i].playing.iter().enumerate() {
                if let Slot::Person(k) = &self.seats[*seat]
                    && let Some(p) = self.people.get(k)
                {
                    p.line.keep_marks(Some((Arc::clone(&log), at)), Vec::new());
                }
            }
            undo.keep_in(log);
        }
        self.keep(true);
        Arc::new(undo)
    }

    /// Plays the game of match `i` that `deal` dealt again up to where its journal ends, and on from there. `Ok(false)`
    /// if there is no journal of it.
    fn play_again(&mut self, i: usize, deal: u32) -> Result<bool, ()> {
        let Some(store) = &self.store else { return Err(()) };
        let Some((header, read, log)) = store.journal(deal)? else { return Ok(false) };
        let terms: Terms = serde_json::from_str(&header.proof.terms).map_err(|_| ())?;
        let order = self.matches[i].playing.clone();
        let n = order.len();
        if terms.seats.len() != n || header.ais.len() != n {
            return Err(());
        }
        let kind = Kind::from_key(&terms.kind).ok_or(())?;
        let mulligan = Mulligan::named(&terms.mulligan).ok_or(())?;
        let key = unhex(&header.key).ok_or(())?;
        let mut entries = Vec::new();
        for (at, (seat, place)) in order.iter().zip(&terms.seats).enumerate() {
            let who = match (&header.ais[at], &self.seats[*seat]) {
                (Some(ai), _) => Who::Computer(ai.clone()),
                (None, Slot::Person(k)) => {
                    let k = *k;
                    let stops = self.people.get(&k).and_then(|p| p.stops.lock().ok().map(|s| s.clone())).ok_or(())?;
                    let person = self.seat_person(k, n, at).ok_or(())?;
                    // as they had them in this game
                    if let Ok(mut s) = person.stops.lock() {
                        *s = stops;
                    }
                    if let Some(p) = self.people.get(&k) {
                        p.line.keep_marks(Some((Arc::clone(&log), at)), read.marks[at].clone());
                        p.ctl.conceded.store(p.leaving, Ordering::SeqCst);
                    }
                    Who::Person(person)
                }
                _ => return Err(()),
            };
            entries.push(Entry { name: place.name.clone(), deck: place.deck.clone(), who });
        }
        let m = &mut self.matches[i];
        m.stop = Arc::new(AtomicBool::new(false));
        m.dealt = Some(header.proof);
        m.doubtful = read.doubtful;
        let plan = Plan {
            kind,
            entries,
            seed: 0,
            online: true,
            planning: header.planning,
            planechase: terms.planes(),
            live: Arc::clone(&self.live),
            stop: Arc::clone(&m.stop),
            spy: self.cfg.spy.clone(),
            key: Some(key),
            mulligan: Some(mulligan),
            puzzle: None,
            claude: None,
            open_lists: false,
        };
        let undo = Undo::resumed(read.tape, log);
        if let Some(turns) = read.last_turn {
            undo.ends_after(turns);
        }
        self.spawn_game(i, plan, Arc::new(undo));
        Ok(true)
    }

    /// The room as `store` has it.
    fn brought_back(
        world: Arc<World>,
        net: Arc<dyn Net>,
        wake: Sender<crate::online::net::NetEvent>,
        store: &Store,
        limited: Option<Arc<Limited>>,
        notes: Option<Sender<Note>>,
        spy: Option<Arc<dyn Spy>>,
    ) -> Option<(Self, Vec<WasOn>)> {
        let s: Snapshot = serde_json::from_str(&store.read_room()?).ok()?;
        let n = s.seats.len();
        let planes = |(on, communal): (bool, bool)| Planechase::new(on, communal);
        // nothing of it may point outside of it
        let inside = |seats: &[usize]| seats.iter().all(|i| *i < n);
        if s.computer_decks.len() != n
            || s.matches.is_empty()
            || !s.matches.iter().all(|m| inside(&m.seats) && inside(&m.playing) && m.wins.len() == m.seats.len())
            || !s.matches.iter().all(|m| m.points.len() == m.seats.len() && inside(&m.left))
            || s.people.iter().any(|p| p.seat.is_some_and(|i| i >= n))
        {
            return None;
        }
        let keys: HashMap<Key, Key> = s.people.iter().zip(0..).map(|(p, i)| (p.key, NOBODYS_KEY - i)).collect();
        let mut people = HashMap::new();
        for p in s.people {
            let key = keys[&p.key];
            let token: [u8; 16] = unhex_16(&p.token)?;
            let ctl = Arc::new(Ctl::default());
            ctl.away.store(true, Ordering::SeqCst);
            let line = Arc::new(Remote::new(key, Arc::clone(&net), Arc::clone(&ctl)));
            if let Some(ending) = p.ending {
                line.keep_ending(ending.into_bytes());
            }
            let person = Person {
                name: p.name,
                avatar: p.avatar,
                token,
                seat: p.seat,
                ready: p.ready,
                deck: p.deck,
                deck_bad: p.deck_bad,
                brought: p.brought,
                away: true,
                // from now: nobody may be taken out because the program was not there
                away_since: Some(Instant::now()),
                arrived: p.arrived,
                bad: 0,
                settings: Arc::new(Mutex::new(p.settings)),
                stops: Arc::new(Mutex::new(p.stops)),
                ctl,
                line,
                answers: None,
                book: Arc::default(),
                last_log: None,
                last_list: None,
                log_rush: 0,
                list_rush: 0,
                last_deck: None,
                leaving: p.leaving,
                watching: p.watching,
                watched: p.watched,
                last_spectate: None,
                spectate_rush: 0,
                last_act: None,
                act_rush: 0,
                given: p.given,
                restored: true,
            };
            people.insert(key, person);
        }
        let mut seats = Vec::new();
        for slot in s.seats {
            seats.push(match slot {
                SavedSlot::Open => Slot::Open,
                SavedSlot::Nobody => Slot::Nobody,
                SavedSlot::Computer { ai, name, avatar } => Slot::Computer { ai, name, avatar },
                SavedSlot::Person(k) => Slot::Person(*keys.get(&k)?),
            });
        }
        let mut matches = Vec::new();
        let mut games = Vec::new();
        for (i, saved) in s.matches.into_iter().enumerate() {
            let mut m = Match::new(saved.seats, Kind::from_key(&saved.kind)?, saved.games, planes(saved.planechase));
            (m.id, m.phase, m.played, m.wins, m.points) =
                (saved.id, saved.phase, saved.played, saved.wins, saved.points);
            (m.playing, m.names, m.labels, m.left, m.proofs) =
                (saved.playing, saved.names, saved.labels, saved.left, saved.proofs);
            if saved.watchable {
                let gallery = Arc::new(Gallery::new(m.id));
                for p in people.values().filter(|p| p.watching == Some(m.id)) {
                    gallery.join(Arc::clone(&p.line));
                }
                m.gallery = Some(gallery);
            }
            if saved.phase == Phase::Playing {
                games.push((i, saved.running, saved.dealing));
            }
            matches.push(m);
        }
        let event = match s.event {
            Some(e) => Some(OnlineEvent::restored(limited?, e, n)?),
            None => None,
        };
        let tour = match s.tour {
            Some(t) => Some(Tour::restored(t, n)?),
            None => None,
        };
        let held = s
            .held
            .into_iter()
            .map(|(seat, deal)| Some((seat, store.read_held(seat, deal).filter(|_| seat < n)?)))
            .collect::<Option<Vec<_>>>()?;
        let cfg = Config {
            kind: Kind::from_key(&s.kind)?,
            format: s.format,
            games: s.games,
            planechase: planes(s.planechase),
            people: s.people_wanted,
            computers: s.computers,
            settings: s.settings.clone(),
            spy,
            key: match s.key {
                Some(k) => Some(unhex(&k)?),
                None => None,
            },
            claude: None,
            open_lists: false,
        };
        let table = match s.table {
            Some(t) => Some(owning::Table::restored(t)?),
            None => None,
        };
        let room = Room {
            world,
            net,
            wake,
            cfg,
            seats,
            people,
            computer_decks: s.computer_decks,
            matches,
            set: s.set,
            next_id: s.next_id,
            results: s.results,
            gathering: s.gathering,
            vacated: s.vacated,
            host: s.host.and_then(|k| keys.get(&k).copied()),
            event,
            event_serial: s.event_serial,
            pending: HashMap::new(),
            live: Arc::new(Mutex::new(s.settings)),
            notes,
            auto: s.auto,
            auto_next: s.auto_next,
            table,
            arrivals: s.arrivals,
            deals: s.deals,
            held,
            tour,
            store: None,
            dirty: AtomicBool::new(true),
            starting_round: false,
            over: false,
        };
        Some((room, games))
    }

    /// The games that were on: each is played again from its journal, and one that was being dealt is dealt anew.
    fn go_on_with(&mut self, games: Vec<WasOn>) -> Result<(), ()> {
        let dealt: HashSet<u32> = games.iter().filter_map(|(_, r, d)| r.or(*d)).collect();
        for (i, running, dealing) in games {
            if let Some(deal) = running
                && self.play_again(i, deal)?
            {
                continue;
            }
            // the same number, so that the people's programs take it for the same deal, started over
            let (before, leavers) = (self.deals, self.leaving_in(i));
            if let Some(deal) = running.or(dealing) {
                self.deals = deal.saturating_sub(1);
            }
            let dealt_again = self.play_next(i);
            self.deals = self.deals.max(before).max(dealt.iter().copied().max().unwrap_or(0));
            for k in leavers {
                if let Some(p) = self.people.get(&k) {
                    p.ctl.conceded.store(true, Ordering::SeqCst);
                }
            }
            dealt_again.map_err(|_| ())?;
        }
        // with nobody left who did not give up, the games are over
        if !self.people.is_empty() && self.people.values().all(|p| p.leaving) {
            self.stop();
        }
        Ok(())
    }

    fn leaving_in(&self, i: usize) -> Vec<Key> {
        let m = &self.matches[i];
        self.people.iter().filter(|(_, p)| p.leaving && p.seat.is_some_and(|s| m.has(s))).map(|(k, _)| *k).collect()
    }
}

fn hex_of(token: &[u8; 16]) -> String {
    token.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn unhex_16(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

impl Server {
    /// The room is kept in `store` from now on: it is written down as it changes, and `resume` brings it back.
    pub fn keep_in(&self, store: Store) {
        let mut room = self.lock();
        room.store = Some(store);
        room.keep(true);
    }

    /// The room that `store` has, as it was: everybody is away until they come back with their token, and the games go
    /// on where they were. `limited` is needed for a draft or sealed event. A room that cannot be brought back, because
    /// its files can't be read or another version wrote them, is an error that says so, and its folder is moved aside.
    pub fn resume(
        world: Arc<World>,
        host: Option<rf_net::Host>,
        store: Store,
        limited: Option<Arc<Limited>>,
        notes: Option<Sender<Note>>,
        spy: Option<Arc<dyn Spy>>,
    ) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Version {
            version: String,
        }
        let refuse = |store: Store, why: &str| {
            store.set_aside();
            let said = format!("A saved table was not brought back: {why}. Its files were moved aside.");
            if let Some(n) = &notes {
                let _ = n.send(Note::Trouble(said.clone()));
            }
            Err(said)
        };
        let version = store.read_room().and_then(|t| serde_json::from_str::<Version>(&t).ok());
        match version {
            None => return refuse(store, "it can't be read"),
            Some(v) if v.version != store.version() => return refuse(store, "another version wrote it"),
            Some(_) => {}
        }
        let (tx, rx) = mpsc::channel();
        let gateway = Gateway::new(host, tx.clone());
        let net = Arc::clone(&gateway) as Arc<dyn Net>;
        let back = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            Room::brought_back(world, net, tx.clone(), &store, limited, notes.clone(), spy)
        }))
        .ok()
        .flatten();
        let Some((mut room, games)) = back else { return refuse(store, "it can't be read") };
        room.store = Some(store);
        let went_on = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| room.go_on_with(games)));
        if !matches!(went_on, Ok(Ok(()))) {
            // what was begun is not to write any more
            gateway.mute();
            room.over = true;
            let store = room.store.take();
            room.stop();
            return match store {
                Some(store) => refuse(store, "a game of it can't be read"),
                None => Err("A saved table was not brought back.".into()),
            };
        }
        room.keep(true);
        Server::run(Arc::new(Mutex::new(room)), gateway, tx, rx)
    }

    /// Gives the room up without a word to anybody, as a program that ends does: what is kept on disk stays, for
    /// `resume`. Its games stop here and nothing more is written or sent.
    pub fn suspend(mut self) {
        self.put_away();
    }

    pub(super) fn put_away(&mut self) {
        {
            let mut room = self.lock();
            // the time that is left of a round, as it is now
            if room.tour.is_some() {
                room.keep(true);
            }
            room.over = true;
            self.gateway.mute();
            if let Some(store) = room.store.take() {
                store.freeze(true);
            }
            room.stop();
        }
        self.wake();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// The room is over: everybody is told, and nothing of it is kept.
    pub fn end(self) {
        self.close();
    }
}
