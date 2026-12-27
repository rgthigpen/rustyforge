//! The server's side of the network: one endpoint with a lasting key and many doors (see the crate's description).

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use iroh::{PublicKey, SecretKey};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout, timeout_at};

use crate::address::ServerId;
use crate::code::{Code, derive};
use crate::hostcore::{GREET_WITHIN, HostCore, PathFn, Served, Who, read_hello};
use crate::net::{
    CLOSE_GRACE, Client, Engine, HANGUP_WAIT, Host, ONLINE_WAIT, bind, binding_of, path_of, setup_error, verify,
};
use crate::pump::End;
use crate::types::{Error, Options, RelayMode};
use crate::wire::Why;

/// Protocol name of the connections to a server.
const ALPN: &[u8] = b"rustyforge/server/1";
/// Keep the keys made from a password and from a code apart from each other and from a friend's table.
const PASSWORD_SALT: &[u8] = b"rustyforge-server-password\0";
const TABLE_SALT: &[u8] = b"rustyforge-server-table\0";
/// Connections that have not greeted yet, at most, for all doors together.
const MOST_UNGREETED: usize = 64;
/// What a wrong password, a wrong code or a missing table costs. The place among the ungreeted is kept meanwhile, also
/// if the caller hangs up, which limits how fast anybody can guess.
const WRONG_COSTS: Duration = Duration::from_secs(2);

/// The key that a greeting is signed with, made from the password or the table's code and the server it is for.
fn door_key(salt: &[u8], server: &ServerId, secret: &[u8]) -> SecretKey {
    SecretKey::from_bytes(&derive(secret, &[salt, &server.0].concat()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if text.len() != 64 || !text.is_ascii() {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// How a server is set up.
#[derive(Clone)]
pub struct ServerOptions {
    /// The server's own secret key: it is what its address stands for.
    pub key: [u8; 32],
    /// Version of the program; both sides must have the same.
    pub version: String,
    /// Who opens a table needs it.
    pub password: String,
    pub relay: RelayMode,
    /// Publish the address in the public lookup. Switched off for tests.
    pub lookup: bool,
    /// A fixed UDP port, as a container needs one.
    pub port: Option<u16>,
    /// Take no connection before [`ServerEndpoint::let_in`]: whoever comes early tries again and is told nothing, so
    /// that nobody hears "no such table" of a table that is still being brought back.
    pub wait: bool,
}

#[derive(Default)]
struct Doors {
    open: Mutex<HashMap<[u8; 32], Arc<HostCore>>>,
    ungreeted: AtomicUsize,
}

impl Doors {
    fn open(&self) -> MutexGuard<'_, HashMap<[u8; 32], Arc<HostCore>>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A place among the connections that have not greeted.
struct Waiting(Arc<Doors>);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.ungreeted.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The server's endpoint. Each table and the desk is a `Host` to talk to those who came through that door.
pub struct ServerEndpoint {
    id: ServerId,
    version: String,
    /// The public half of the password's key, and the desk's own events.
    desk: [u8; 32],
    doors: Arc<Doors>,
    addrs: Vec<SocketAddr>,
    /// Whether connections are taken.
    open: watch::Sender<bool>,
    engine: Engine,
}

impl ServerEndpoint {
    /// Starts listening. Blocks for a moment: the password's key is derived and the relay is reached.
    pub fn open(opts: ServerOptions) -> Result<ServerEndpoint, Error> {
        let id = ServerId(*SecretKey::from_bytes(&opts.key).public().as_bytes());
        let desk = *door_key(PASSWORD_SALT, &id, opts.password.as_bytes()).public().as_bytes();
        let doors = Arc::new(Doors::default());
        let (ready_tx, ready_rx) = mpsc::channel();
        let version = opts.version.clone();
        let open = watch::Sender::new(!opts.wait);
        let engine = {
            let (doors, open) = (doors.clone(), open.subscribe());
            Engine::spawn("rf-net server", move |stop| main(opts, doors, open, stop, ready_tx))
        };
        match ready_rx.recv() {
            Ok(Ok(addrs)) => Ok(ServerEndpoint { id, version, desk, doors, addrs, open, engine }),
            Ok(Err(e)) => {
                engine.stop();
                Err(e)
            }
            Err(_) => {
                engine.stop();
                Err(Error::Setup("the network thread stopped".into()))
            }
        }
    }

    /// Begins to take connections (`ServerOptions::wait`).
    pub fn let_in(&self) {
        self.open.send_replace(true);
    }

    pub fn id(&self) -> ServerId {
        self.id
    }

    /// The addresses it listens on directly (the unspecified one is shown as loopback).
    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.addrs
    }

    fn hang(&self, door: [u8; 32], code: Code, players: usize) -> Result<Host, Error> {
        let key = PublicKey::from_bytes(&door).map_err(setup_error)?;
        let (events_tx, events_rx) = mpsc::channel();
        let core = Arc::new(HostCore::new(
            self.version.clone(),
            players,
            Box::new(move |binding: &[u8], proof: &[u8]| verify(&key, binding, proof)),
            events_tx,
        ));
        {
            let mut open = self.doors.open();
            if open.contains_key(&door) {
                return Err(Error::Setup("that door is taken".into()));
            }
            open.insert(door, core.clone());
        }
        let (doors, mine) = (self.doors.clone(), core.clone());
        let unhang = Box::new(move || {
            let mut open = doors.open();
            if open.get(&door).is_some_and(|c| Arc::ptr_eq(c, &mine)) {
                open.remove(&door);
            }
        });
        Ok(Host::door(code, core, events_rx, self.addrs.clone(), unhang))
    }

    /// The door for who has the password. Once; its `code` means nothing.
    pub fn desk(&self, players: usize) -> Result<Host, Error> {
        self.hang(self.desk, Code::generate(), players)
    }

    /// The door of the table with this code, until the `Host` is dropped. Derives a key, which takes a moment.
    pub fn table(&self, code: Code, players: usize) -> Result<Host, Error> {
        let door = *door_key(TABLE_SALT, &self.id, &code.canonical()).public().as_bytes();
        self.hang(door, code, players)
    }

    /// Ends every connection without a goodbye, as a cut would: those at the tables try again, which finds them when
    /// the server is back. Tables that are dropped afterwards tell nobody.
    pub fn shutdown(&self) {
        self.engine.stop();
    }
}

impl Drop for ServerEndpoint {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn main(
    opts: ServerOptions,
    doors: Arc<Doors>,
    mut open: watch::Receiver<bool>,
    mut stop: watch::Receiver<bool>,
    ready: Sender<Result<Vec<SocketAddr>, Error>>,
) {
    let online = opts.lookup || opts.relay != RelayMode::Off;
    let net = Options { relay: opts.relay.clone(), lookup: opts.lookup, ..Options::default() };
    let ep = match bind(opts.key, &net, Some(ALPN), opts.port).await {
        Ok(ep) => ep,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    if online {
        let _ = timeout(ONLINE_WAIT, ep.online()).await;
    }
    let addrs = ep
        .bound_sockets()
        .into_iter()
        .map(|a| if a.ip().is_unspecified() { SocketAddr::new(Ipv4Addr::LOCALHOST.into(), a.port()) } else { a })
        .collect();
    let _ = ready.send(Ok(addrs));

    let mut tasks = JoinSet::new();
    tokio::select! {
        _ = stop.wait_for(|s| *s) => {}
        _ = open.wait_for(|o| *o) => {}
    }
    loop {
        tokio::select! {
            _ = stop.wait_for(|s| *s) => break,
            incoming = ep.accept() => {
                let Some(incoming) = incoming else { break };
                if doors.ungreeted.fetch_add(1, Ordering::SeqCst) >= MOST_UNGREETED {
                    doors.ungreeted.fetch_sub(1, Ordering::SeqCst);
                    incoming.refuse();
                    continue;
                }
                let waiting = Waiting(doors.clone());
                tasks.spawn(serve(waiting, incoming));
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    let _ = timeout(CLOSE_GRACE, ep.close()).await;
    tasks.abort_all();
}

async fn serve(waiting: Waiting, incoming: iroh::endpoint::Incoming) {
    let deadline = Instant::now() + GREET_WITHIN;
    let Ok(accepting) = incoming.accept() else { return };
    let Ok(Ok(conn)) = timeout_at(deadline, accepting).await else { return };
    let Ok(Ok((send, recv))) = timeout_at(deadline, conn.accept_bi()).await else {
        conn.close(VarInt::from_u32(1), b"no greeting");
        return;
    };
    let served = greet(waiting, deadline, &conn, send, recv).await;
    match served {
        Served::Rejected(why) => conn.close(VarInt::from_u32(1), why.as_bytes()),
        Served::Ended(End::WeBye) => {
            let _ = timeout(HANGUP_WAIT, conn.closed()).await;
            conn.close(VarInt::from_u32(0), b"");
        }
        Served::Ended(_) => conn.close(VarInt::from_u32(1), b""),
    }
}

async fn greet(waiting: Waiting, deadline: Instant, conn: &Connection, send: SendStream, recv: RecvStream) -> Served {
    let Some(binding) = binding_of(conn) else { return Served::Rejected("") };
    let c = conn.clone();
    let path: PathFn = Arc::new(move || path_of(&c));
    let peer = conn.remote_id();
    let who = Who { binding: &binding, peer: peer.as_bytes(), path };
    let doors = waiting.0.clone();
    through(&doors, waiting, deadline, recv, send, who).await
}

/// Reads the greeting and lets the connection through its door, to the end of it.
async fn through<G, R, W>(doors: &Doors, waiting: G, deadline: Instant, mut r: R, mut w: W, who: Who<'_>) -> Served
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let hello = match read_hello(&mut r, deadline).await {
        Ok(h) => h,
        Err(why) => return Served::Rejected(why),
    };
    let door = hello.door.as_deref().and_then(unhex);
    let core = door.and_then(|d| doors.open().get(&d).cloned());
    let Some(core) = core.filter(|c| c.allows(who.binding, &hello.proof)) else {
        tokio::time::sleep(WRONG_COSTS).await;
        return HostCore::refuse(&mut w, Why::Denied).await;
    };
    drop(waiting);
    core.greeted(hello, r, w, who).await
}

impl Client {
    /// Joins the table of a server with its code. `Options::direct` are addresses to try besides what is looked up.
    pub fn join_table(server: ServerId, code: &Code, opts: Options) -> Result<Client, Error> {
        Self::to_door(server, door_key(TABLE_SALT, &server, &code.canonical()), opts)
    }

    /// Comes to a server's desk with its password.
    pub fn join_desk(server: ServerId, password: &str, opts: Options) -> Result<Client, Error> {
        Self::to_door(server, door_key(PASSWORD_SALT, &server, password.as_bytes()), opts)
    }

    fn to_door(server: ServerId, key: SecretKey, opts: Options) -> Result<Client, Error> {
        let host = PublicKey::from_bytes(&server.0).map_err(|_| Error::BadAddress)?;
        let door = hex(key.public().as_bytes());
        Self::dial(host, ALPN, key, Some(door), opts)
    }
}

/// Blocks until the program is asked to end (SIGTERM or Ctrl-C).
pub fn wait_for_stop() -> Result<(), Error> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(setup_error)?;
    rt.block_on(async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let mut term = signal(SignalKind::terminate()).map_err(setup_error)?;
            let mut int = signal(SignalKind::interrupt()).map_err(setup_error)?;
            tokio::select! { _ = term.recv() => {} _ = int.recv() => {} }
            Ok(())
        }
        #[cfg(not(unix))]
        {
            tokio::signal::ctrl_c().await.map_err(setup_error)
        }
    })
}

#[cfg(test)]
mod tests {
    use tokio::io::duplex;

    use super::*;
    use crate::wire::{Hello, PROTOCOL, Reply, decode_json, encode_json, read_frame, write_frame};

    async fn answer(doors: &Arc<Doors>, door: Option<String>, proof: &[u8]) -> (Reply, Duration) {
        let (mut mine, theirs) = duplex(4096);
        let doors = doors.clone();
        tokio::spawn(async move {
            let (r, w) = tokio::io::split(theirs);
            let who = Who { binding: b"b", peer: b"p", path: Arc::new(|| None) };
            through(&doors, (), Instant::now() + Duration::from_secs(5), r, w, who).await
        });
        let hello = Hello {
            protocol: PROTOCOL,
            version: "v1".into(),
            name: "a".into(),
            resume: None,
            proof: proof.to_vec(),
            door,
        };
        let began = std::time::Instant::now();
        write_frame(&mut mine, &encode_json(&hello)).await.unwrap();
        let reply = decode_json(&read_frame(&mut mine, 4096).await.unwrap()).unwrap();
        (reply, began.elapsed())
    }

    /// A wrong door and a wrong proof get the same answer, late; the right ones are let in at once.
    #[tokio::test]
    async fn doors() {
        let doors = Arc::new(Doors::default());
        let (tx, rx) = mpsc::channel();
        let core = HostCore::new("v1".into(), 2, Box::new(|b: &[u8], p: &[u8]| b == p), tx);
        doors.open().insert([1; 32], Arc::new(core));
        let right = Some(hex(&[1; 32]));
        for (door, proof) in [
            (Some(hex(&[2; 32])), &b"b"[..]),
            (right.clone(), b"wrong"),
            (None, b"b"),
            (Some("not hex".into()), b"b"),
            (Some("é".repeat(32)), b"b"),
        ] {
            let (reply, took) = answer(&doors, door, proof).await;
            assert_eq!(reply, Reply::Refused(Why::Denied));
            assert!(took >= WRONG_COSTS, "{took:?}");
        }
        assert!(rx.try_recv().is_err(), "the table heard nothing");
        let (reply, took) = answer(&doors, right, b"b").await;
        assert!(matches!(reply, Reply::Welcome { .. }), "{reply:?}");
        assert!(took < WRONG_COSTS);
    }

    #[test]
    fn keys_of_passwords_and_codes_are_apart() {
        let a = ServerId([1; 32]);
        let b = ServerId([2; 32]);
        let code = Code::parse("K7MQ2-XRD4B").unwrap();
        let table = door_key(TABLE_SALT, &a, &code.canonical()).public();
        assert_ne!(table, door_key(PASSWORD_SALT, &a, &code.canonical()).public());
        assert_ne!(table, door_key(TABLE_SALT, &b, &code.canonical()).public());
        assert_ne!(table, SecretKey::from_bytes(&code.key()).public());
    }
}
