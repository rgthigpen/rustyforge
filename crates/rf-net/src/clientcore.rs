//! The joiner's side of the protocol, over any byte stream (no iroh in here).

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;
use tokio::time::{Instant, timeout};

use crate::hostcore::PathFn;
use crate::pump::{End, Shared, pump};
use crate::session::{Overflow, Session};
use crate::types::{ClientEvent, Error, Path};
use crate::wire::{
    Hello, MAX_BEFORE_GREETING, MAX_PAYLOAD, PROTOCOL, Reply, Resume, clean_reason, decode_json, encode_json,
    read_frame, write_frame,
};

/// Time for one try to connect and greet.
pub const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// After a stop request, how long a polite goodbye may take.
pub const LEAVE_GRACE: Duration = Duration::from_millis(1500);

pub type BoxRead = Box<dyn AsyncRead + Send + Unpin>;
pub type BoxWrite = Box<dyn AsyncWrite + Send + Unpin>;
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A connection that was made, and what the core needs to know about it.
pub struct Dialed {
    pub r: BoxRead,
    pub w: BoxWrite,
    /// Known to both ends of this connection only.
    pub binding: Vec<u8>,
    pub path: PathFn,
    /// Closes the connection; `true` first waits a moment for the other side to hang up,
    /// so that a goodbye just sent is not lost.
    pub close: Box<dyn FnOnce(bool) -> BoxFuture<()> + Send>,
}

pub type Dial = Box<dyn Fn() -> BoxFuture<Result<Dialed, String>> + Send + Sync>;
pub type SignFn = Box<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

pub struct ClientCore {
    pub shared: Arc<Shared>,
    events: Sender<ClientEvent>,
    name: String,
    version: String,
    sign: SignFn,
    session_id: Mutex<Option<String>>,
    path: Mutex<Option<PathFn>>,
    stop: watch::Sender<bool>,
    pause: Duration,
}

impl ClientCore {
    pub fn new(
        name: String,
        version: String,
        sign: SignFn,
        pause: Duration,
        events: Sender<ClientEvent>,
    ) -> ClientCore {
        ClientCore {
            shared: Arc::new(Shared::new(Session::default())),
            events,
            name,
            version,
            sign,
            session_id: Mutex::new(None),
            path: Mutex::new(None),
            stop: watch::channel(false).0,
            pause,
        }
    }

    fn emit(&self, e: ClientEvent) {
        let _ = self.events.send(e);
    }

    /// Over for good. Whoever hears of it finds that nothing can be sent any more.
    fn over(&self, why: String) {
        self.stop.send_replace(true);
        self.emit(ClientEvent::Closed(why));
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<(), Error> {
        if bytes.len() > MAX_PAYLOAD {
            return Err(Error::TooBig);
        }
        if *self.stop.borrow() {
            return Err(Error::Ended);
        }
        let queued = self.shared.lock().session.queue(bytes);
        match queued {
            Ok(_) => {
                self.shared.wake.notify_one();
                Ok(())
            }
            Err(Overflow) => {
                self.leave("The host is not keeping up.");
                self.emit(ClientEvent::Closed("The host is not keeping up.".into()));
                Err(Error::TooMuchUnsent)
            }
        }
    }

    /// Says goodbye (if connected) and ends `run`.
    pub fn leave(&self, why: &str) {
        self.shared.say_bye(why);
        self.stop.send_replace(true);
    }

    pub fn path(&self) -> Option<Path> {
        let f = self.path.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        f()
    }

    /// For tests: breaks the running connection as if the network failed.
    pub fn cut(&self) {
        self.shared.cut();
    }

    /// Connects, and keeps the connection alive until the host ends it or `leave` is called.
    /// `first` gets the result of the first connection attempt.
    pub async fn run(&self, dial: Dial, first: Sender<Result<(), Error>>, connect_timeout: Duration) {
        let run = async {
            self.run_inner(dial, first, connect_timeout).await;
            // over for good: later sends say so
            self.stop.send_replace(true);
        };
        let mut stop = self.stop.subscribe();
        let grace = async {
            let _ = stop.wait_for(|s| *s).await;
            tokio::time::sleep(LEAVE_GRACE).await;
        };
        tokio::select! {
            _ = run => {}
            _ = grace => {}
        }
    }

    async fn pause_or_stop(&self, d: Duration) -> bool {
        let mut stop = self.stop.subscribe();
        tokio::select! {
            _ = tokio::time::sleep(d) => false,
            _ = stop.wait_for(|s| *s) => true,
        }
    }

    async fn run_inner(&self, dial: Dial, first: Sender<Result<(), Error>>, connect_timeout: Duration) {
        let started = Instant::now();
        let mut reported = false;
        let mut away = false;
        let max_pause = self.pause * 10;
        let mut pause = self.pause;
        let mut stop = self.stop.subscribe();

        loop {
            if *self.stop.borrow() {
                return;
            }
            let dialed = tokio::select! {
                d = timeout(ATTEMPT_TIMEOUT, dial()) => d.ok().and_then(|r| r.ok()),
                _ = stop.wait_for(|s| *s) => return,
            };
            let Some(mut conn) = dialed else {
                if !reported && started.elapsed() >= connect_timeout {
                    let _ = first.send(Err(Error::NobodyHosting));
                    return;
                }
                if self.pause_or_stop(pause).await {
                    return;
                }
                pause = (pause * 2).min(max_pause);
                continue;
            };

            // greet
            let resume = self
                .session_id
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .map(|session| Resume { session, received: self.shared.lock().session.received() });
            let hello = Hello {
                protocol: PROTOCOL,
                version: self.version.clone(),
                name: self.name.clone(),
                resume,
                proof: (self.sign)(&conn.binding),
            };
            let reply = async {
                write_frame(&mut conn.w, &encode_json(&hello)).await.ok()?;
                conn.w.flush().await.ok()?;
                let body = read_frame(&mut conn.r, MAX_BEFORE_GREETING).await.ok()?;
                decode_json::<Reply>(&body).ok()
            };
            let reply = tokio::select! {
                r = timeout(ATTEMPT_TIMEOUT, reply) => r.ok().flatten(),
                _ = stop.wait_for(|s| *s) => return,
            };

            let welcomed = match reply {
                Some(Reply::Refused(why)) => {
                    let error = Error::from(why);
                    (conn.close)(true).await;
                    if reported {
                        self.over(error.to_string());
                    } else {
                        let _ = first.send(Err(error));
                    }
                    return;
                }
                // a host that let in somebody who plays another version: the joiner does not play it
                Some(Reply::Welcome { version, .. }) if version != self.version => {
                    let error = Error::OtherVersion { host: version, you: self.version.clone() };
                    (conn.close)(true).await;
                    if reported {
                        self.over(error.to_string());
                    } else {
                        let _ = first.send(Err(error));
                    }
                    return;
                }
                Some(Reply::Welcome { session, received, .. }) => {
                    let mut id = self.session_id.lock().unwrap_or_else(|e| e.into_inner());
                    let same = id.as_ref().is_none_or(|s| *s == session);
                    if same {
                        *id = Some(session);
                    }
                    drop(id);
                    same && self.shared.lock().session.begin_connection(received).is_ok()
                }
                None => false,
            };
            if !welcomed {
                (conn.close)(false).await;
                if !reported && started.elapsed() >= connect_timeout {
                    let _ = first.send(Err(Error::NobodyHosting));
                    return;
                }
                if self.pause_or_stop(pause).await {
                    return;
                }
                pause = (pause * 2).min(max_pause);
                continue;
            }

            pause = self.pause;
            if !reported {
                reported = true;
                let _ = first.send(Ok(()));
            } else if away {
                away = false;
                self.emit(ClientEvent::Back);
            }
            *self.path.lock().unwrap_or_else(|e| e.into_inner()) = Some(conn.path.clone());

            let epoch = *self.shared.epoch.borrow();
            let deliver = |bytes: Vec<u8>| self.emit(ClientEvent::Message(bytes));
            let end = pump(conn.r, conn.w, &self.shared, epoch, &deliver).await;
            *self.path.lock().unwrap_or_else(|e| e.into_inner()) = None;

            match end {
                End::PeerBye(reason) => {
                    (conn.close)(false).await;
                    self.over(clean_reason(&reason));
                    return;
                }
                End::WeBye => {
                    (conn.close)(true).await;
                    return;
                }
                End::Cut | End::Protocol(_) | End::Replaced => {
                    (conn.close)(false).await;
                    if !away {
                        away = true;
                        self.emit(ClientEvent::Away);
                    }
                    if self.pause_or_stop(pause).await {
                        return;
                    }
                    pause = (pause * 2).min(max_pause);
                }
            }
        }
    }
}
