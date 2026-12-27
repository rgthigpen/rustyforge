//! The public `Host` and `Client`: the protocol cores on top of iroh, on a runtime of their own.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use iroh::endpoint::{Builder, Connection, QuicTransportConfig, RecvStream, SendStream, VarInt, presets};
use iroh::{Endpoint, EndpointAddr, PublicKey, SecretKey, TransportAddr};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout, timeout_at};

use crate::clientcore::{BoxFuture, ClientCore, Dial, Dialed};
use crate::code::Code;
use crate::hostcore::{GREET_WITHIN, HostCore, PathFn, Served, Ungreeted, Who};
use crate::pump::End;
use crate::relay::DEFAULT_RELAYS;
use crate::types::{ClientEvent, Error, HostEvent, Options, Path, PathKind, PlayerKey, RelayMode};

/// Protocol name of the connections to a host.
pub(crate) const ALPN: &[u8] = b"rustyforge/1";
/// Label for the key material that ties a greeting to its connection.
const BINDING_LABEL: &[u8] = b"rustyforge/1 join";
/// What the joiner signs, so that the signature is good for nothing else.
pub(crate) const PROOF_PREFIX: &[u8] = b"rustyforge-net join proof\0";
/// A dead connection is noticed within this time.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Keep-alive packets: three per idle timeout.
const KEEP_ALIVE: Duration = Duration::from_secs(3);
/// How long `Host::open` waits for the relay and the published address.
pub(crate) const ONLINE_WAIT: Duration = Duration::from_secs(5);
/// How long a goodbye may take at the end.
pub(crate) const CLOSE_GRACE: Duration = Duration::from_millis(1500);
/// How long to wait for the other side to hang up after a goodbye.
pub(crate) const HANGUP_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn setup_error(e: impl std::fmt::Display) -> Error {
    Error::Setup(e.to_string())
}

fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into().expect("a small timeout fits")))
        .keep_alive_interval(KEEP_ALIVE)
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .build()
}

fn relay_mode(relay: &RelayMode) -> Result<Option<iroh::RelayMode>, Error> {
    let urls = |list: &[&str]| -> Result<iroh::RelayMode, Error> {
        let parsed: Result<Vec<_>, _> = list.iter().map(|u| u.parse::<iroh::RelayUrl>()).collect();
        Ok(iroh::RelayMode::custom(parsed.map_err(|_| Error::BadRelay)?))
    };
    Ok(match relay {
        RelayMode::Default if DEFAULT_RELAYS.is_empty() => Some(iroh::RelayMode::Default),
        RelayMode::Default => Some(urls(DEFAULT_RELAYS)?),
        RelayMode::Only => Some(iroh::RelayMode::Default),
        RelayMode::Custom(url) => Some(urls(&[url.as_str()])?),
        RelayMode::Off => None,
    })
}

/// Builds the endpoint. With the lookup on this is iroh's default setup: the address is
/// published to and read from the public lookup service; with it off, nothing leaves the machine
/// except what the relay needs, and only the loopback address is used when there is no relay.
/// `accept` is the protocol name to take connections for; `port` a fixed UDP port.
pub(crate) async fn bind(
    key: [u8; 32],
    opts: &Options,
    accept: Option<&[u8]>,
    port: Option<u16>,
) -> Result<Endpoint, Error> {
    let mode = relay_mode(&opts.relay)?;
    let mut b: Builder = match (opts.lookup, &mode) {
        (true, _) => Endpoint::builder(presets::N0),
        (false, _) => Endpoint::builder(presets::Minimal),
    };
    b = match &mode {
        Some(m) => b.relay_mode(m.clone()),
        None => b.relay_mode(iroh::RelayMode::Disabled),
    };
    if opts.relay == RelayMode::Only {
        // no IP sockets at all: nothing can be direct
        b = b.clear_ip_transports();
    } else if !opts.lookup && mode.is_none() {
        b = b.clear_ip_transports().bind_addr((Ipv4Addr::LOCALHOST, port.unwrap_or(0))).map_err(setup_error)?;
    } else if let Some(port) = port {
        b = b.bind_addr((Ipv4Addr::UNSPECIFIED, port)).map_err(setup_error)?;
    }
    b = b.secret_key(SecretKey::from_bytes(&key)).transport_config(transport());
    if let Some(alpn) = accept {
        b = b.alpns(vec![alpn.to_vec()]);
    }
    b.bind().await.map_err(setup_error)
}

pub(crate) fn path_of(conn: &Connection) -> Option<Path> {
    if conn.close_reason().is_some() {
        return None;
    }
    let paths = conn.paths();
    let p = paths.iter().find(|p| p.is_selected())?;
    Some(Path { kind: if p.is_relay() { PathKind::Relay } else { PathKind::Direct }, rtt: p.rtt() })
}

pub(crate) fn binding_of(conn: &Connection) -> Option<Vec<u8>> {
    let mut out = [0u8; 32];
    conn.export_keying_material(&mut out, BINDING_LABEL, b"").ok()?;
    Some(out.to_vec())
}

pub(crate) fn proof_message(binding: &[u8]) -> Vec<u8> {
    [PROOF_PREFIX, binding].concat()
}

fn closer(conn: Connection) -> Box<dyn FnOnce(bool) -> BoxFuture<()> + Send> {
    Box::new(move |graceful| {
        Box::pin(async move {
            if graceful {
                let _ = timeout(HANGUP_WAIT, conn.closed()).await;
            }
            conn.close(VarInt::from_u32(if graceful { 0 } else { 1 }), b"");
        })
    })
}

/// A thread with a tokio runtime of its own; the public types talk to it without being async.
pub(crate) struct Engine {
    stop: watch::Sender<bool>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    pub(crate) fn spawn<F, Fut>(name: &str, body: F) -> Engine
    where
        F: FnOnce(watch::Receiver<bool>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()>,
    {
        let (stop, stop_rx) = watch::channel(false);
        let thread = std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() else {
                    return;
                };
                rt.block_on(body(stop_rx));
                // whatever is stuck is abandoned: dropping must not hang
                rt.shutdown_timeout(Duration::from_secs(2));
            })
            .expect("a thread can be started");
        Engine { stop, thread: Mutex::new(Some(thread)) }
    }

    pub(crate) fn stop(&self) {
        self.stop.send_replace(true);
        let t = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = t {
            // the thread has a runtime of its own, so this is fine even inside another runtime
            let _ = t.join();
        }
    }
}

/// Waits for an event, shared by `Host` and `Client`.
struct Events<T> {
    rx: Mutex<Option<Receiver<T>>>,
}

impl<T> Events<T> {
    fn new(rx: Receiver<T>) -> Events<T> {
        Events { rx: Mutex::new(Some(rx)) }
    }
    fn next(&self, wait: Duration) -> Option<T> {
        let g = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()?.recv_timeout(wait).ok()
    }
    fn try_next(&self) -> Option<T> {
        let g = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        g.as_ref()?.try_recv().ok()
    }
    fn take(&self) -> Option<Receiver<T>> {
        self.rx.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// The host of a game: one with a connection of its own, or one door of a server (`ServerEndpoint::table`).
pub struct Host {
    code: Code,
    core: Arc<HostCore>,
    events: Events<HostEvent>,
    addrs: Vec<SocketAddr>,
    engine: Option<Engine>,
    /// Takes the door off the server.
    unhang: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Host {
    /// Starts hosting. Blocks for a moment: the key is derived from the code and the relay is
    /// reached.
    pub fn open(opts: Options) -> Result<Host, Error> {
        let code = opts.code.clone().unwrap_or_else(Code::generate);
        let key = code.key();
        let host_key = SecretKey::from_bytes(&key).public();
        let (events_tx, events_rx) = mpsc::channel();
        let core = Arc::new(HostCore::new(
            opts.version.clone(),
            opts.players,
            Box::new(move |binding: &[u8], proof: &[u8]| verify(&host_key, binding, proof)),
            events_tx,
        ));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<Vec<SocketAddr>, Error>>();
        let engine = {
            let core = core.clone();
            Engine::spawn("rf-net host", move |stop| host_main(key, opts, core, stop, ready_tx))
        };
        match ready_rx.recv() {
            Ok(Ok(addrs)) => {
                Ok(Host { code, core, events: Events::new(events_rx), addrs, engine: Some(engine), unhang: None })
            }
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

    /// A door of a server: the server's connection runs it, this handle talks to those who came through it.
    pub(crate) fn door(
        code: Code,
        core: Arc<HostCore>,
        events: Receiver<HostEvent>,
        addrs: Vec<SocketAddr>,
        unhang: Box<dyn Fn() + Send + Sync>,
    ) -> Host {
        Host { code, core, events: Events::new(events), addrs, engine: None, unhang: Some(unhang) }
    }

    /// The code to give to the others.
    pub fn code(&self) -> &Code {
        &self.code
    }

    /// The addresses this host listens on directly (the unspecified one is shown as loopback).
    /// For tests and for showing; players normally join by the code alone.
    pub fn local_addrs(&self) -> &[SocketAddr] {
        &self.addrs
    }

    /// Waits up to `wait` for the next event.
    pub fn next(&self, wait: Duration) -> Option<HostEvent> {
        self.events.next(wait)
    }

    pub fn try_next(&self) -> Option<HostEvent> {
        self.events.try_next()
    }

    /// Hands out the receiver of the events; `next` and `try_next` give nothing afterwards.
    pub fn events(&self) -> Option<Receiver<HostEvent>> {
        self.events.take()
    }

    /// Sends a message to a player; it arrives once, in order, even over cut connections.
    pub fn send(&self, player: PlayerKey, bytes: &[u8]) -> Result<(), Error> {
        self.core.send(player, bytes.to_vec())
    }

    /// Removes a player, telling them why.
    pub fn drop_player(&self, player: PlayerKey, why: &str) {
        self.core.drop_player(player, why);
    }

    /// Direct or relayed, and the round trip time; `None` while the player is away.
    pub fn path(&self, player: PlayerKey) -> Option<Path> {
        self.core.path(player)
    }

    /// For tests: cuts the connection of a player; the player's side connects again by itself.
    #[doc(hidden)]
    pub fn cut(&self, player: PlayerKey) {
        self.core.cut(player);
    }

    /// Closes the game: everybody is told, new players are refused, everything ends.
    pub fn close(self) {
        drop(self);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.core.close();
        if let Some(engine) = &self.engine {
            engine.stop();
        }
        if let Some(unhang) = &self.unhang {
            unhang();
        }
    }
}

pub(crate) fn verify(host_key: &PublicKey, binding: &[u8], proof: &[u8]) -> bool {
    let Ok(sig) = <[u8; 64]>::try_from(proof) else { return false };
    host_key.verify(&proof_message(binding), &iroh::Signature::from_bytes(&sig)).is_ok()
}

async fn host_main(
    key: [u8; 32],
    opts: Options,
    core: Arc<HostCore>,
    mut stop: watch::Receiver<bool>,
    ready: mpsc::Sender<Result<Vec<SocketAddr>, Error>>,
) {
    let ep = match bind(key, &opts, Some(ALPN), None).await {
        Ok(ep) => ep,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    if opts.lookup || opts.relay != RelayMode::Off {
        // Not an error when it takes long: a host on a closed network still serves direct joiners.
        let _ = timeout(ONLINE_WAIT, ep.online()).await;
    }
    let addrs = ep
        .bound_sockets()
        .into_iter()
        .map(|a| if a.ip().is_unspecified() { SocketAddr::new(Ipv4Addr::LOCALHOST.into(), a.port()) } else { a })
        .collect();
    let _ = ready.send(Ok(addrs));

    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = stop.wait_for(|s| *s) => break,
            incoming = ep.accept() => {
                let Some(incoming) = incoming else { break };
                let Some(ungreeted) = core.enter() else {
                    incoming.refuse();
                    continue;
                };
                let core = core.clone();
                tasks.spawn(async move { serve_incoming(core, ungreeted, incoming).await });
            }
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
    }
    core.close();
    // the goodbyes need a moment to go out
    let _ = timeout(CLOSE_GRACE, async { while tasks.join_next().await.is_some() {} }).await;
    tasks.abort_all();
    let _ = timeout(CLOSE_GRACE, ep.close()).await;
}

async fn serve_incoming(core: Arc<HostCore>, ungreeted: Ungreeted, incoming: iroh::endpoint::Incoming) {
    let deadline = Instant::now() + GREET_WITHIN;
    let Ok(accepting) = incoming.accept() else { return };
    let Ok(Ok(conn)) = timeout_at(deadline, accepting).await else { return };
    let Ok(Ok((send, recv))) = timeout_at(deadline, conn.accept_bi()).await else {
        conn.close(VarInt::from_u32(1), b"no greeting");
        return;
    };
    let Some(binding) = binding_of(&conn) else {
        conn.close(VarInt::from_u32(1), b"");
        return;
    };
    let c = conn.clone();
    let path: PathFn = Arc::new(move || path_of(&c));
    let peer = conn.remote_id();
    let served = core
        .serve::<RecvStream, SendStream>(
            ungreeted,
            deadline,
            recv,
            send,
            Who { binding: &binding, peer: peer.as_bytes(), path },
        )
        .await;
    match served {
        Served::Rejected(why) => conn.close(VarInt::from_u32(1), why.as_bytes()),
        Served::Ended(End::WeBye) => {
            let _ = timeout(HANGUP_WAIT, conn.closed()).await;
            conn.close(VarInt::from_u32(0), b"");
        }
        Served::Ended(_) => conn.close(VarInt::from_u32(1), b""),
    }
}

/// A player who joined a host.
pub struct Client {
    core: Arc<ClientCore>,
    events: Events<ClientEvent>,
    engine: Engine,
}

impl Client {
    /// Joins the game with this code. Blocks until the host has let us in, was not found within
    /// `connect_timeout`, or refused.
    pub fn join(code: &Code, opts: Options) -> Result<Client, Error> {
        let secret = SecretKey::from_bytes(&code.key());
        let host_id = secret.public();
        Self::dial(host_id, ALPN, secret, None, opts)
    }

    /// Comes to a server, whose public key is known and checked by the connection itself: to a table with its code, or
    /// to the desk with the password. `secret` is the key made from either.
    pub(crate) fn dial(
        host_id: PublicKey,
        alpn: &'static [u8],
        secret: SecretKey,
        door: Option<String>,
        opts: Options,
    ) -> Result<Client, Error> {
        let (events_tx, events_rx) = mpsc::channel();
        let core = ClientCore::new(
            opts.name.clone(),
            opts.version.clone(),
            Box::new(move |binding: &[u8]| secret.sign(&proof_message(binding)).to_bytes().to_vec()),
            opts.reconnect_pause,
            events_tx,
        );
        let core = Arc::new(core.at_door(door).rejoining_for(opts.rejoin_for));
        let (first_tx, first_rx) = mpsc::channel::<Result<(), Error>>();
        let connect_timeout = opts.connect_timeout;
        let engine = {
            let core = core.clone();
            Engine::spawn("rf-net client", move |_stop| client_main(host_id, alpn, opts, core, first_tx))
        };
        let client = Client { core, events: Events::new(events_rx), engine };
        match first_rx.recv_timeout(connect_timeout + Duration::from_secs(30)) {
            Ok(Ok(())) => Ok(client),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(Error::NobodyHosting),
        }
    }

    pub fn next(&self, wait: Duration) -> Option<ClientEvent> {
        self.events.next(wait)
    }

    pub fn try_next(&self) -> Option<ClientEvent> {
        self.events.try_next()
    }

    /// Hands out the receiver of the events; `next` and `try_next` give nothing afterwards.
    pub fn events(&self) -> Option<Receiver<ClientEvent>> {
        self.events.take()
    }

    /// Sends a message to the host; it arrives once, in order, even over cut connections.
    pub fn send(&self, bytes: &[u8]) -> Result<(), Error> {
        self.core.send(bytes.to_vec())
    }

    /// From now on a host that does not know this client any more (it was restarted) is joined anew, with this as the
    /// first message. For up to `Options::rejoin_for`; the events say `Away` and `Back` meanwhile.
    pub fn set_opening(&self, bytes: &[u8]) {
        self.core.set_opening(Some(bytes.to_vec()));
    }

    /// Direct or relayed, and the round trip time; `None` while the connection is cut.
    pub fn path(&self) -> Option<Path> {
        self.core.path()
    }

    /// For tests: cuts the connection; it is restored by itself.
    #[doc(hidden)]
    pub fn cut(&self) {
        self.core.cut();
    }

    /// Says goodbye and ends everything.
    pub fn leave(self) {
        drop(self);
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.core.leave("The player left.");
        self.engine.stop();
    }
}

async fn client_main(
    host_id: PublicKey,
    alpn: &'static [u8],
    opts: Options,
    core: Arc<ClientCore>,
    first: mpsc::Sender<Result<(), Error>>,
) {
    let mut joiner_key = [0u8; 32];
    getrandom::fill(&mut joiner_key).expect("the system has no secure random source");
    let ep = match bind(joiner_key, &opts, None, None).await {
        Ok(ep) => ep,
        Err(e) => {
            let _ = first.send(Err(e));
            return;
        }
    };
    let addr = EndpointAddr::from_parts(host_id, opts.direct.iter().map(|a| TransportAddr::Ip(*a)));
    let dial: Dial = {
        let ep = ep.clone();
        Box::new(move || {
            let ep = ep.clone();
            let addr = addr.clone();
            Box::pin(async move {
                let conn = ep.connect(addr, alpn).await.map_err(|e| e.to_string())?;
                let (send, recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
                let binding = binding_of(&conn).ok_or("no key material")?;
                let c = conn.clone();
                Ok(Dialed {
                    r: Box::new(recv),
                    w: Box::new(send),
                    binding,
                    path: Arc::new(move || path_of(&c)),
                    close: closer(conn),
                })
            })
        })
    };
    core.run(dial, first, opts.connect_timeout).await;
    let _ = timeout(CLOSE_GRACE, ep.close()).await;
}
