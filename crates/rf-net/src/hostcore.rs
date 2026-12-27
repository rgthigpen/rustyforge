//! The host's side of the protocol, over any byte stream (no iroh in here).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout_at};

use crate::pump::{End, Shared, pump};
use crate::session::{Overflow, Session};
use crate::types::{Error, HostEvent, Path, PlayerKey};
use crate::wire::{
    FrameError, Hello, MAX_BEFORE_GREETING, MAX_PAYLOAD, PROTOCOL, Reply, Why, clean_name, decode_json, encode_json,
    read_frame, same_secret, write_frame,
};

/// Connections that have not greeted yet, at most.
pub const MAX_UNGREETED: usize = 8;
/// Time a connection has to greet.
pub const GREET_WITHIN: Duration = Duration::from_secs(10);

/// Reads the first frame of a connection; the error is the note that goes back with the closing.
pub async fn read_hello<R: AsyncRead + Unpin>(r: &mut R, deadline: Instant) -> Result<Hello, &'static str> {
    let body = match timeout_at(deadline, read_frame(r, MAX_BEFORE_GREETING)).await {
        Err(_) => return Err("too slow"),
        Ok(Err(FrameError::TooLong { .. })) => return Err("greeting too long"),
        Ok(Err(_)) => return Err("no greeting"),
        Ok(Ok(b)) => b,
    };
    decode_json::<Hello>(&body).map_err(|_| "garbage")
}

/// Reports the current way to a player (direct or relay).
pub type PathFn = Arc<dyn Fn() -> Option<Path> + Send + Sync>;
/// Checks that the proof of a joiner fits the connection (binding bytes, proof bytes).
pub type VerifyFn = Box<dyn Fn(&[u8], &[u8]) -> bool + Send + Sync>;

struct Player {
    name: String,
    /// Hex of 128 random bits.
    secret: String,
    shared: Arc<Shared>,
    /// Held while a connection of this player runs, so that two never run at once.
    gate: Arc<tokio::sync::Mutex<()>>,
    present: bool,
    /// Has the app been told that this player joined?
    announced: bool,
    path: Option<PathFn>,
    /// Who is on the other end (the joiner's key for the whole run), as far as the transport says.
    peer: Vec<u8>,
}

struct State {
    players: HashMap<PlayerKey, Player>,
    next_key: u64,
    closed: bool,
}

pub struct HostCore {
    version: String,
    max_players: usize,
    verify: VerifyFn,
    state: Mutex<State>,
    events: Sender<HostEvent>,
    ungreeted: AtomicUsize,
}

/// Counts a connection that has not greeted; frees its place when dropped.
pub struct Ungreeted(Arc<HostCore>);

impl Drop for Ungreeted {
    fn drop(&mut self) {
        self.0.ungreeted.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A player found or made for a connection: key, session, gate, connection number, secret.
type Registered = (PlayerKey, Arc<Shared>, Arc<tokio::sync::Mutex<()>>, u64, String);

/// What the transport knows about a connection.
pub struct Who<'a> {
    /// Known to both ends of this connection only (the proof covers it).
    pub binding: &'a [u8],
    /// Who is on the other end: stable for as long as that joiner runs.
    pub peer: &'a [u8],
    pub path: PathFn,
}

/// What became of a connection.
#[derive(Debug, PartialEq, Eq)]
pub enum Served {
    /// Closed without an answer, for this reason (it goes to the other side as a note).
    Rejected(&'static str),
    Ended(End),
}

fn random_secret() -> String {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).expect("the system has no secure random source");
    raw.iter().map(|b| format!("{b:02x}")).collect()
}

impl HostCore {
    pub fn new(version: String, max_players: usize, verify: VerifyFn, events: Sender<HostEvent>) -> HostCore {
        HostCore {
            version,
            max_players,
            verify,
            state: Mutex::new(State { players: HashMap::new(), next_key: 1, closed: false }),
            events,
            ungreeted: AtomicUsize::new(0),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, e: HostEvent) {
        let _ = self.events.send(e);
    }

    /// A connection arrives. `None` if too many are waiting to greet.
    pub fn enter(self: &Arc<Self>) -> Option<Ungreeted> {
        if self.ungreeted.fetch_add(1, Ordering::SeqCst) >= MAX_UNGREETED {
            self.ungreeted.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Ungreeted(self.clone()))
    }

    pub fn send(&self, player: PlayerKey, bytes: Vec<u8>) -> Result<(), Error> {
        if bytes.len() > MAX_PAYLOAD {
            return Err(Error::TooBig);
        }
        let shared = self.state().players.get(&player).map(|p| p.shared.clone()).ok_or(Error::NoSuchPlayer)?;
        let queued = shared.lock().session.queue(bytes);
        match queued {
            Ok(_) => {
                shared.wake.notify_one();
                Ok(())
            }
            Err(Overflow) => {
                self.drop_player(player, "You are too far behind to keep up.");
                Err(Error::TooMuchUnsent)
            }
        }
    }

    /// Removes a player; they are told why if they are connected.
    pub fn drop_player(&self, player: PlayerKey, why: &str) {
        let Some(p) = self.state().players.remove(&player) else { return };
        p.shared.say_bye(why);
        self.emit(HostEvent::Left { player });
    }

    /// Tells everybody the game is closed and refuses new players.
    pub fn close(&self) {
        let players: Vec<(PlayerKey, Player)> = {
            let mut st = self.state();
            st.closed = true;
            st.players.drain().collect()
        };
        for (key, p) in players {
            p.shared.say_bye("The host closed the game.");
            self.emit(HostEvent::Left { player: key });
        }
    }

    pub fn path(&self, player: PlayerKey) -> Option<Path> {
        let f = self.state().players.get(&player)?.path.clone()?;
        f()
    }

    /// For tests: breaks the running connection of a player as if the network failed.
    pub fn cut(&self, player: PlayerKey) {
        if let Some(p) = self.state().players.get(&player) {
            p.shared.cut();
        }
    }

    pub async fn refuse<W: AsyncWrite + Unpin>(w: &mut W, why: Why) -> Served {
        let _ = write_frame(w, &encode_json(&Reply::Refused(why))).await;
        let _ = w.flush().await;
        let _ = w.shutdown().await;
        Served::Ended(End::WeBye)
    }

    /// Whether the proof of a greeting is good for this connection.
    pub fn allows(&self, binding: &[u8], proof: &[u8]) -> bool {
        (self.verify)(binding, proof)
    }

    /// Runs one connection from the greeting to its end.
    pub async fn serve<R, W>(&self, ungreeted: Ungreeted, deadline: Instant, mut r: R, w: W, who: Who<'_>) -> Served
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let hello = read_hello(&mut r, deadline).await;
        drop(ungreeted);
        match hello {
            Ok(hello) => self.greeted(hello, r, w, who).await,
            Err(why) => Served::Rejected(why),
        }
    }

    /// Runs one connection whose greeting was read, to its end.
    pub async fn greeted<R, W>(&self, hello: Hello, r: R, mut w: W, who: Who<'_>) -> Served
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let Who { binding, peer, path } = who;
        if hello.protocol != PROTOCOL {
            return Self::refuse(&mut w, Why::OtherProtocol).await;
        }
        // A stranger who only knows the public address learns nothing, not even our version.
        if !(self.verify)(binding, &hello.proof) {
            return Served::Rejected("not allowed");
        }
        if hello.version != self.version {
            return Self::refuse(&mut w, Why::OtherVersion { host: self.version.clone(), you: hello.version }).await;
        }

        // Find or make the player.
        let registered: Result<Registered, Why> = {
            let mut st = self.state();
            if st.closed {
                Err(Why::Closed)
            } else if let Some(resume) = &hello.resume {
                // look at every player, so that the time says nothing about which one matched
                let mut found = None;
                for (key, p) in &st.players {
                    if same_secret(resume.session.as_bytes(), p.secret.as_bytes()) {
                        found = Some(*key);
                    }
                }
                match found {
                    None => Err(Why::UnknownSession),
                    Some(key) => {
                        let p = &st.players[&key];
                        // the old connection, which may only look alive, ends now
                        let epoch = p.shared.new_epoch();
                        Ok((key, p.shared.clone(), p.gate.clone(), epoch, p.secret.clone()))
                    }
                }
            } else if let Some((key, p)) = st.players.iter().find(|(_, p)| p.peer == peer) {
                // The same joiner greets again without a session: its welcome got lost. It is
                // the same player, not a second one.
                let epoch = p.shared.new_epoch();
                Ok((*key, p.shared.clone(), p.gate.clone(), epoch, p.secret.clone()))
            } else if st.players.len() >= self.max_players {
                Err(Why::Full)
            } else {
                let key = PlayerKey(st.next_key);
                st.next_key += 1;
                let shared = Arc::new(Shared::new(Session::default()));
                let gate = Arc::new(tokio::sync::Mutex::new(()));
                let secret = random_secret();
                let epoch = shared.new_epoch();
                st.players.insert(
                    key,
                    Player {
                        name: clean_name(&hello.name),
                        secret: secret.clone(),
                        shared: shared.clone(),
                        gate: gate.clone(),
                        present: false,
                        announced: false,
                        path: None,
                        peer: peer.to_vec(),
                    },
                );
                Ok((key, shared, gate, epoch, secret))
            }
        };
        let (key, shared, gate, epoch, secret) = match registered {
            Ok(x) => x,
            Err(why) => return Self::refuse(&mut w, why).await,
        };

        // wait for the old connection of this player to be gone
        let _gate = gate.lock().await;
        if *shared.epoch.borrow() != epoch {
            return Served::Ended(End::Replaced);
        }
        let peer_has = hello.resume.as_ref().map_or(0, |r| r.received);
        let began = {
            let mut g = shared.lock();
            g.session.begin_connection(peer_has).map(|()| g.session.received())
        };
        let Ok(have) = began else {
            return Self::refuse(&mut w, Why::UnknownSession).await;
        };
        let welcome = Reply::Welcome { version: self.version.clone(), session: secret, received: have };
        if write_frame(&mut w, &encode_json(&welcome)).await.is_err() || w.flush().await.is_err() {
            self.went_away(key, &shared, epoch);
            return Served::Ended(End::Cut);
        }

        {
            let mut st = self.state();
            if let Some(p) = st.players.get_mut(&key) {
                let was_present = p.present;
                let was_announced = p.announced;
                p.present = true;
                p.announced = true;
                p.path = Some(path);
                let name = p.name.clone();
                drop(st);
                if !was_announced {
                    self.emit(HostEvent::Joined { player: key, name });
                } else if !was_present {
                    self.emit(HostEvent::Back { player: key });
                }
            }
        }

        let deliver = |bytes: Vec<u8>| self.emit(HostEvent::Message { player: key, bytes });
        let end = pump(r, w, &shared, epoch, &deliver).await;
        match &end {
            End::Cut | End::Protocol(_) => self.went_away(key, &shared, epoch),
            End::PeerBye(_) => {
                if *shared.epoch.borrow() == epoch && self.state().players.remove(&key).is_some() {
                    self.emit(HostEvent::Left { player: key });
                }
            }
            End::WeBye | End::Replaced => {}
        }
        Served::Ended(end)
    }

    /// The connection of a player broke, unless a newer one already took over.
    fn went_away(&self, key: PlayerKey, shared: &Shared, epoch: u64) {
        let mut st = self.state();
        if *shared.epoch.borrow() != epoch {
            return;
        }
        if let Some(p) = st.players.get_mut(&key)
            && p.present
        {
            p.present = false;
            p.path = None;
            drop(st);
            self.emit(HostEvent::Away { player: key });
        }
    }
}
