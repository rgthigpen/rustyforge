//! Runs one connection of a session: sends what is queued, delivers what arrives.
//!
//! Works over any ordered byte stream, so tests can use memory instead of a network.

use std::sync::Mutex;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

use crate::session::{Incoming, Session};
use crate::wire::{Frame, FrameError, MAX_AFTER_GREETING, read_frame, write_frame};

/// An acknowledgement with nothing else to send waits this long, hoping to travel with a message.
pub const ACK_DELAY: Duration = Duration::from_millis(40);
/// How long the messages before a goodbye may take.
const BYE_AFTER: Duration = Duration::from_secs(2);

/// The state of one player's session, kept across connections.
pub struct Shared {
    pub inner: Mutex<Inner>,
    /// Wakes the writer: something was queued or must be acknowledged.
    pub wake: Notify,
    /// The number of the current connection; a bump ends the running one.
    pub epoch: watch::Sender<u64>,
}

pub struct Inner {
    pub session: Session,
    /// Goodbye to say on the running connection.
    pub bye: Option<String>,
    /// For tests: break the running connection.
    pub cut: bool,
}

impl Shared {
    pub fn new(session: Session) -> Shared {
        Shared {
            inner: Mutex::new(Inner { session, bye: None, cut: false }),
            wake: Notify::new(),
            epoch: watch::channel(0).0,
        }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // a panic elsewhere must not take every other player down with it
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends the running connection (if any) and returns the number of the next one.
    pub fn new_epoch(&self) -> u64 {
        self.epoch.send_modify(|e| *e += 1);
        *self.epoch.borrow()
    }

    /// Breaks the running connection as if the network failed (for tests and the test program).
    pub fn cut(&self) {
        self.lock().cut = true;
        self.wake.notify_one();
    }

    pub fn say_bye(&self, reason: &str) {
        self.lock().bye = Some(reason.to_string());
        self.wake.notify_one();
    }
}

/// How a connection ended.
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// The stream broke or went quiet.
    Cut,
    /// The other side said goodbye, with this reason.
    PeerBye(String),
    /// We said goodbye.
    WeBye,
    /// A newer connection took over.
    Replaced,
    /// The other side broke the rules.
    Protocol(String),
}

/// Runs the connection until it ends. `deliver` gets each new message once, in order.
pub async fn pump<R, W>(
    mut r: R,
    mut w: W,
    shared: &Shared,
    epoch: u64,
    deliver: &(dyn Fn(Vec<u8>) + Send + Sync),
) -> End
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    shared.lock().cut = false;
    let reader = async {
        loop {
            let body = match read_frame(&mut r, MAX_AFTER_GREETING).await {
                Ok(b) => b,
                Err(FrameError::Io(_)) => return End::Cut,
                Err(e) => return End::Protocol(e.to_string()),
            };
            match Frame::decode(&body) {
                Ok(Frame::Data { seq, ack, payload }) => {
                    let mut g = shared.lock();
                    if g.session.on_ack(ack).is_err() {
                        return End::Protocol("acknowledged what was never sent".into());
                    }
                    match g.session.on_data(seq) {
                        Incoming::New => {
                            deliver(payload);
                            shared.wake.notify_one();
                        }
                        Incoming::Old => {}
                        Incoming::Gap => return End::Protocol("a message was skipped".into()),
                    }
                }
                Ok(Frame::Ack { ack }) => {
                    if shared.lock().session.on_ack(ack).is_err() {
                        return End::Protocol("acknowledged what was never sent".into());
                    }
                }
                Ok(Frame::Bye { reason }) => return End::PeerBye(reason),
                Err(e) => return End::Protocol(e.to_string()),
            }
        }
    };

    let writer = async {
        let mut ack_since: Option<Instant> = None;
        let mut leaving: Option<Instant> = None;
        loop {
            enum Next {
                Send(Vec<u8>),
                Bye(String),
                AckLater,
                Idle,
            }
            let next = {
                let mut g = shared.lock();
                if std::mem::take(&mut g.cut) {
                    return End::Cut;
                } else {
                    // whatever was said before the goodbye goes first, unless the other side doesn't take it
                    if g.bye.is_some() {
                        leaving.get_or_insert_with(Instant::now);
                    }
                    let late = leaving.is_some_and(|t| t.elapsed() >= BYE_AFTER);
                    let ack = g.session.received();
                    if late && let Some(reason) = g.bye.take() {
                        Next::Bye(reason)
                    } else if let Some((seq, payload)) = g.session.next_to_send() {
                        let frame = Frame::Data { seq, ack, payload: payload.to_vec() }.encode();
                        g.session.take_ack();
                        Next::Send(frame)
                    } else if let Some(reason) = g.bye.take() {
                        Next::Bye(reason)
                    } else if g.session.ack_urgent()
                        || (g.session.ack_pending() && ack_since.is_some_and(|t| t.elapsed() >= ACK_DELAY))
                    {
                        let ack = g.session.take_ack();
                        Next::Send(Frame::Ack { ack }.encode())
                    } else if g.session.ack_pending() {
                        Next::AckLater
                    } else {
                        Next::Idle
                    }
                }
            };
            match next {
                Next::Send(frame) => {
                    ack_since = None;
                    let sent = write_frame(&mut w, &frame);
                    let sent = match leaving {
                        Some(t) => tokio::time::timeout_at(t + BYE_AFTER, sent).await.is_ok_and(|r| r.is_ok()),
                        None => sent.await.is_ok(),
                    };
                    if !sent {
                        return End::Cut;
                    }
                }
                Next::Bye(reason) => {
                    let _ = write_frame(&mut w, &Frame::Bye { reason }.encode()).await;
                    let _ = w.flush().await;
                    let _ = w.shutdown().await;
                    return End::WeBye;
                }
                Next::AckLater => {
                    let since = *ack_since.get_or_insert_with(Instant::now);
                    tokio::select! {
                        _ = tokio::time::sleep_until(since + ACK_DELAY) => {}
                        _ = shared.wake.notified() => {}
                    }
                }
                Next::Idle => {
                    ack_since = None;
                    shared.wake.notified().await;
                }
            }
        }
    };

    let mut epoch_rx = shared.epoch.subscribe();
    let replaced = async {
        let _ = epoch_rx.wait_for(|e| *e != epoch).await;
    };

    tokio::select! {
        end = reader => end,
        end = writer => end,
        _ = replaced => End::Replaced,
    }
}
