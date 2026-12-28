//! How messages travel. The host's code talks to `Net` and gets `NetEvent`s; a joiner's to `Link`. Two ways to travel:
//! `rf-net` (the internet), and memory (the host's own player, tests). The host's own player comes in by memory, as a
//! client like the others.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rf_engine::PlayerId;
use rf_net::{ClientEvent, HostEvent, PlayerKey};
use serde_json::Value;

use super::proto::{self, ToClient};
use super::save::GameLog;
use crate::seat::{Ctl, Line, Over};

/// Names a person to the host. The host's own player and test players have keys from `MEMORY` up.
pub type Key = u64;

/// Keys from here are in memory.
pub const MEMORY: Key = 1 << 62;

/// What happens to the people who joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetEvent {
    Joined(Key, String),
    Message(Key, Vec<u8>),
    Away(Key),
    Back(Key),
    Left(Key),
    /// Nobody did anything; the room is to look at its game again.
    Wake,
    /// The host closes the room: everybody is told, and its thread ends.
    Close,
}

/// What the host can do to a person.
pub trait Net: Send + Sync {
    /// A message that arrives once, in order, also over a connection that is cut meanwhile.
    fn send(&self, to: Key, bytes: &[u8]);
    /// Removes them, saying why.
    fn drop_player(&self, who: Key, why: &str);
}

/// A joiner's way to the host.
pub trait Link: Send + Sync {
    fn send(&self, bytes: &[u8]) -> bool;
    /// The events, once; the second call gives nothing.
    fn events(&self) -> Option<Receiver<ClientEvent>>;
    /// Says goodbye.
    fn leave(&self);
    /// For tests and the robot: cuts the connection, which comes back by itself (rf-net) or by `restore`.
    fn cut(&self) {}
    /// What to say first if the host has to be joined anew because it was restarted (`rf_net::Client::set_opening`).
    fn opening(&self, _bytes: &[u8]) {}
}

// ---- rf-net ----------------------------------------------------------------------------------------------------

impl Link for Mutex<Option<rf_net::Client>> {
    fn send(&self, bytes: &[u8]) -> bool {
        self.lock().ok().and_then(|c| c.as_ref().map(|c| c.send(bytes).is_ok())).unwrap_or(false)
    }

    fn events(&self) -> Option<Receiver<ClientEvent>> {
        self.lock().ok()?.as_ref()?.events()
    }

    fn leave(&self) {
        // dropping the client says goodbye
        if let Ok(mut c) = self.lock() {
            c.take();
        }
    }

    fn cut(&self) {
        if let Ok(c) = self.lock()
            && let Some(c) = c.as_ref()
        {
            c.cut();
        }
    }

    fn opening(&self, bytes: &[u8]) {
        if let Ok(c) = self.lock()
            && let Some(c) = c.as_ref()
        {
            c.set_opening(bytes);
        }
    }
}

/// Everything that connects the host to people: rf-net for those who join with the code, and memory for the host's
/// own player.
pub struct Gateway {
    pub memory: Arc<MemNet>,
    host: Option<rf_net::Host>,
    /// Nothing more is sent: the room is given up (`Server::suspend`).
    muted: AtomicBool,
}

impl Gateway {
    /// Opens a host on the internet (or, with `host` of `None`, for the host's own player only). The events of both
    /// go to `events`.
    pub fn new(host: Option<rf_net::Host>, events: Sender<NetEvent>) -> Arc<Self> {
        let memory = Arc::new(MemNet::new(events.clone()));
        if let Some(h) = &host
            && let Some(rx) = h.events()
        {
            std::thread::Builder::new()
                .name("net events".into())
                .spawn(move || {
                    while let Ok(ev) = rx.recv() {
                        let ev = match ev {
                            HostEvent::Joined { player, name } => NetEvent::Joined(player.0, name),
                            HostEvent::Message { player, bytes } => NetEvent::Message(player.0, bytes),
                            HostEvent::Away { player } => NetEvent::Away(player.0),
                            HostEvent::Back { player } => NetEvent::Back(player.0),
                            HostEvent::Left { player } => NetEvent::Left(player.0),
                        };
                        if events.send(ev).is_err() {
                            break;
                        }
                    }
                })
                .ok();
        }
        Arc::new(Self { memory, host, muted: AtomicBool::new(false) })
    }

    pub(super) fn mute(&self) {
        self.muted.store(true, Ordering::SeqCst);
    }

    fn mutes(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }

    /// The code to give to the others.
    pub fn code(&self) -> Option<String> {
        self.host.as_ref().map(|h| h.code().to_string())
    }
}

impl Net for Gateway {
    fn send(&self, to: Key, bytes: &[u8]) {
        if self.mutes() {
        } else if to >= MEMORY {
            self.memory.send(to, bytes);
        } else if let Some(h) = &self.host {
            let _ = h.send(PlayerKey(to), bytes);
        }
    }

    fn drop_player(&self, who: Key, why: &str) {
        if self.mutes() {
        } else if who >= MEMORY {
            self.memory.drop_player(who, why);
        } else if let Some(h) = &self.host {
            h.drop_player(PlayerKey(who), why);
        }
    }
}

// ---- memory -------------------------------------------------------------------------------------------------------

/// The other end of a person in memory.
struct Peer {
    to_client: Sender<ClientEvent>,
    /// While the connection is cut, what the host sent waits here, as rf-net keeps it.
    cut: bool,
    held: VecDeque<Vec<u8>>,
    /// What the joiner sent while it was cut.
    out: Vec<Vec<u8>>,
}

/// Players that are in the same program as the host. Tests use many; the host's own player is one.
pub struct MemNet {
    events: Sender<NetEvent>,
    peers: Mutex<HashMap<Key, Peer>>,
    next: AtomicU64,
}

impl MemNet {
    pub fn new(events: Sender<NetEvent>) -> Self {
        Self { events, peers: Mutex::new(HashMap::new()), next: AtomicU64::new(MEMORY) }
    }

    /// A player joins, as `name`.
    pub fn join(self: &Arc<Self>, name: &str) -> MemLink {
        let key = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        if let Ok(mut peers) = self.peers.lock() {
            peers.insert(key, Peer { to_client: tx, cut: false, held: VecDeque::new(), out: Vec::new() });
        }
        let _ = self.events.send(NetEvent::Joined(key, name.to_owned()));
        MemLink { net: Arc::clone(self), key, events: Mutex::new(Some(rx)), left: AtomicBool::new(false) }
    }
}

impl Net for MemNet {
    fn send(&self, to: Key, bytes: &[u8]) {
        let Ok(mut peers) = self.peers.lock() else { return };
        if let Some(p) = peers.get_mut(&to) {
            if p.cut {
                p.held.push_back(bytes.to_vec());
            } else {
                let _ = p.to_client.send(ClientEvent::Message(bytes.to_vec()));
            }
        }
    }

    fn drop_player(&self, who: Key, why: &str) {
        if let Ok(mut peers) = self.peers.lock()
            && let Some(p) = peers.remove(&who)
        {
            let _ = p.to_client.send(ClientEvent::Closed(why.to_owned()));
        }
    }
}

/// A joiner in memory.
pub struct MemLink {
    net: Arc<MemNet>,
    pub key: Key,
    events: Mutex<Option<Receiver<ClientEvent>>>,
    left: AtomicBool,
}

impl MemLink {
    /// Cuts the connection: the host sees the player away, and what it sends waits.
    pub fn cut_now(&self) {
        let cut = self.net.peers.lock().ok().and_then(|mut peers| {
            let p = peers.get_mut(&self.key)?;
            let was = p.cut;
            p.cut = true;
            let _ = p.to_client.send(ClientEvent::Away);
            Some(!was)
        });
        if cut == Some(true) {
            let _ = self.net.events.send(NetEvent::Away(self.key));
        }
    }

    /// The connection is back: what waited arrives, and the host sees the player back.
    pub fn restore(&self) {
        let held = self.net.peers.lock().ok().and_then(|mut peers| {
            let p = peers.get_mut(&self.key)?;
            if !p.cut {
                return None;
            }
            p.cut = false;
            let _ = p.to_client.send(ClientEvent::Back);
            Some((std::mem::take(&mut p.held), std::mem::take(&mut p.out)))
        });
        if let Some((held, out)) = held {
            if let Some(p) = self.net.peers.lock().ok().and_then(|p| p.get(&self.key).map(|p| p.to_client.clone())) {
                for m in held {
                    let _ = p.send(ClientEvent::Message(m));
                }
            }
            let _ = self.net.events.send(NetEvent::Back(self.key));
            for m in out {
                let _ = self.net.events.send(NetEvent::Message(self.key, m));
            }
        }
    }
}

impl Link for MemLink {
    fn send(&self, bytes: &[u8]) -> bool {
        let mut peers = match self.net.peers.lock() {
            Ok(p) => p,
            Err(_) => return false,
        };
        match peers.get_mut(&self.key) {
            Some(p) if p.cut => {
                p.out.push(bytes.to_vec());
                true
            }
            Some(_) => self.net.events.send(NetEvent::Message(self.key, bytes.to_vec())).is_ok(),
            None => false,
        }
    }

    fn events(&self) -> Option<Receiver<ClientEvent>> {
        self.events.lock().ok()?.take()
    }

    fn leave(&self) {
        if !self.left.swap(true, Ordering::SeqCst) {
            if let Ok(mut peers) = self.net.peers.lock() {
                peers.remove(&self.key);
            }
            let _ = self.net.events.send(NetEvent::Left(self.key));
        }
    }

    /// Cut for a moment (a fifth to a second), then back.
    fn cut(&self) {
        self.cut_now();
        let (net, key) = (Arc::clone(&self.net), self.key);
        let mut raw = [0u8; 2];
        super::chance::fill(&mut raw);
        let ms = 200 + u64::from(u16::from_le_bytes(raw)) % 800;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            let link = MemLink { net, key, events: Mutex::new(None), left: AtomicBool::new(false) };
            link.restore();
        });
    }
}

// ---- the line of a person on the host's side -----------------------------------------------------------------------

/// A person at a seat, from the host's side: what the seat says goes to them as messages. While they are away nothing
/// is sent (the connection would only keep it, and a watcher says a lot); the last thing is sent when they are back.
pub struct Remote {
    key: AtomicU64,
    net: Arc<dyn Net>,
    ctl: Arc<Ctl>,
    last: Mutex<Option<Vec<u8>>>,
    /// The number of the question that is open, and since when it has been.
    asked: Mutex<Option<(u64, Instant)>>,
    /// For each question and board of this game, in order: where in the game's journal it belongs. The person is only
    /// told how many there were (`n`): the place would tell them how often the others had something to decide.
    marks: Mutex<Vec<usize>>,
    /// Where the marks are kept on disk, and this person's seat in the game.
    kept: Mutex<Option<(Arc<GameLog>, usize)>>,
    /// The end of the last game as they were told it, until the next one begins.
    over: Mutex<Option<Vec<u8>>>,
}

impl Remote {
    pub fn new(key: Key, net: Arc<dyn Net>, ctl: Arc<Ctl>) -> Self {
        Self {
            key: AtomicU64::new(key),
            net,
            ctl,
            last: Mutex::new(None),
            asked: Mutex::default(),
            marks: Mutex::default(),
            kept: Mutex::default(),
            over: Mutex::default(),
        }
    }

    /// The person comes back on another connection: what is sent from now on goes there.
    pub fn rebind(&self, key: Key) {
        self.key.store(key, Ordering::SeqCst);
    }

    fn key(&self) -> Key {
        self.key.load(Ordering::SeqCst)
    }

    /// Whether their connection is cut at the moment.
    pub fn is_away(&self) -> bool {
        self.ctl.away.load(Ordering::SeqCst)
    }

    /// A message that is not about the game: sent now, not kept.
    pub fn tell(&self, message: &ToClient) {
        self.net.send(self.key(), &proto::write(message));
    }

    /// What the table asked or showed last, again, for somebody who is back.
    pub fn again(&self) {
        let last = self.last.lock().ok().and_then(|l| l.clone());
        if let Some(bytes) = last {
            self.net.send(self.key(), &bytes);
        }
    }

    /// The last thing is forgotten: a new game begins.
    pub fn forget(&self) {
        if let Ok(mut l) = self.last.lock() {
            *l = None;
        }
        self.open_question(None);
        self.keep_marks(None, Vec::new());
        if let Ok(mut o) = self.over.lock() {
            *o = None;
        }
        self.marks();
    }

    fn open_question(&self, q: Option<u64>) {
        if let Ok(mut asked) = self.asked.lock() {
            *asked = q.map(|q| asked.filter(|a| a.0 == q).unwrap_or((q, Instant::now())));
        }
    }

    /// Since when the question that is open has been, if one is.
    pub(super) fn question_since(&self) -> Option<Instant> {
        self.asked.lock().ok()?.map(|a| a.1)
    }

    /// The marks of the game that begins, or is brought back with `marks`, are kept in `log` as this seat's.
    pub(super) fn keep_marks(&self, log: Option<(Arc<GameLog>, usize)>, marks: Vec<usize>) {
        if let Ok(mut m) = self.marks.lock() {
            *m = marks;
        }
        if let Ok(mut k) = self.kept.lock() {
            *k = log;
        }
    }

    /// The end of the last game, if that is the last thing of a game that they were told.
    pub(super) fn ending(&self) -> Option<Vec<u8>> {
        self.over.lock().ok().and_then(|o| o.clone())
    }

    /// The same for a room that was brought back: it goes to them when they are back.
    pub(super) fn keep_ending(&self, bytes: Vec<u8>) {
        if let Ok(mut l) = self.last.lock() {
            *l = Some(bytes.clone());
        }
        if let Ok(mut o) = self.over.lock() {
            *o = Some(bytes);
        }
    }

    /// Where the questions and boards of this game belong, which are forgotten here.
    pub fn marks(&self) -> Vec<usize> {
        self.marks.lock().map(|mut m| std::mem::take(&mut *m)).unwrap_or_default()
    }

    fn numbered(&self, mut message: Value) -> Value {
        if let Some(o) = message.as_object_mut()
            && let Some(at) = o.remove("at").and_then(|at| at.as_u64())
            && let Ok(mut marks) = self.marks.lock()
        {
            o.insert("n".into(), marks.len().into());
            marks.push(at as usize);
            // on disk before it goes out; `marks` is held, so that they are written in their order
            if let Ok(kept) = self.kept.lock()
                && let Some((log, seat)) = &*kept
            {
                log.mark(*seat, at as usize);
            }
        }
        message
    }

    fn keep(&self, message: &ToClient) {
        let bytes = proto::write(message);
        if let Ok(mut l) = self.last.lock() {
            *l = Some(bytes.clone());
        }
        if !self.ctl.away.load(Ordering::SeqCst) {
            self.net.send(self.key(), &bytes);
        }
    }
}

impl Line for Remote {
    fn ask(&self, ask: Value) {
        self.open_question(ask["q"].as_u64());
        self.keep(&ToClient::Ask { ask: self.numbered(ask) });
    }

    fn watch(&self, watch: Value) {
        self.open_question(None);
        self.keep(&ToClient::Watch { watch: self.numbered(watch) });
    }

    fn away(&self, away: Vec<usize>) {
        self.tell(&ToClient::Absent { away });
    }

    fn undo_asked(&self, by: Option<String>) {
        self.tell(&ToClient::Undo { by });
    }

    fn over(&self, over: Over) {
        self.open_question(None);
        let over = serde_json::json!({ "text": over.text, "won": over.won, "view": over.view, "match": over.score });
        let message = ToClient::Over { over };
        if let Ok(mut o) = self.over.lock() {
            *o = Some(proto::write(&message));
        }
        self.keep(&message);
    }

    fn asked_before(&self) -> u64 {
        // every question left a mark, and boards did too
        self.marks.lock().map_or(0, |m| m.len() as u64)
    }
}

/// The seat that a person has, for the tests that need to name it.
pub fn seat_of(p: PlayerId) -> usize {
    usize::from(p.0)
}
