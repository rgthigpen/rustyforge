//! Those who watch a match without playing in it. They are shown the board as an outsider sees it (`view::NOBODY`) and
//! the log without any player's own text; they are asked nothing and nothing they do reaches the game.
//!
//! One `Gallery` belongs to one match and lasts through its games. The game's thread puts what there is to see into it
//! and the room adds and removes the people. Sending never waits: the net layer keeps what is not yet sent, and drops
//! whoever falls too far behind.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::net::Remote;
use super::proto::ToClient;
use crate::view::Book;

/// The shortest time between two boards.
const EVERY: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Shown {
    lines: Vec<Arc<Remote>>,
    /// The last that there was to see, for those who come, and as text to tell when it changes.
    last: Option<Value>,
    text: String,
    at: Option<Instant>,
    /// The log of the game that is played, or of the last one, as an outsider reads it.
    book: Arc<Book>,
}

pub struct Gallery {
    /// The match's number.
    id: u32,
    shown: Mutex<Shown>,
    /// Something was not put up because it was too soon.
    held: AtomicBool,
}

impl Gallery {
    pub fn new(id: u32) -> Self {
        Self { id, shown: Mutex::default(), held: AtomicBool::new(false) }
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, line: &Remote, view: &Value) {
        if !line.is_away() {
            line.tell(&ToClient::Spectated { spectated: view.clone() });
        }
    }

    /// Somebody begins to watch: they are told so, and shown how it is.
    pub fn join(&self, line: Arc<Remote>) {
        let mut s = self.shown();
        line.tell(&ToClient::Spectating { id: self.id, on: true, why: None });
        if let Some(view) = &s.last {
            self.send(&line, view);
        }
        s.lines.retain(|l| !Arc::ptr_eq(l, &line));
        s.lines.push(line);
    }

    /// Somebody who watched is back, or came back on another connection.
    pub fn again(&self, line: &Arc<Remote>) {
        let s = self.shown();
        if s.lines.iter().any(|l| Arc::ptr_eq(l, line)) {
            line.tell(&ToClient::Spectating { id: self.id, on: true, why: None });
            if let Some(view) = &s.last {
                self.send(line, view);
            }
        }
    }

    /// Somebody stops watching, and is told so if there is a reason to say.
    pub fn leave(&self, line: &Arc<Remote>, why: Option<&str>) {
        let mut s = self.shown();
        s.lines.retain(|l| !Arc::ptr_eq(l, line));
        if let Some(why) = why {
            line.tell(&ToClient::Spectating { id: self.id, on: false, why: Some(why.to_owned()) });
        }
    }

    /// Nobody watches any more: the match is over.
    pub fn close(&self, why: &str) {
        for line in std::mem::take(&mut self.shown().lines) {
            line.tell(&ToClient::Spectating { id: self.id, on: false, why: Some(why.to_owned()) });
        }
    }

    pub fn count(&self) -> usize {
        self.shown().lines.len()
    }

    /// A new game begins, with a new log.
    pub fn begin(&self, book: Arc<Book>) {
        let mut s = self.shown();
        (s.last, s.text, s.at, s.book) = (None, String::new(), None, book);
    }

    pub fn book(&self) -> Arc<Book> {
        Arc::clone(&self.shown().book)
    }

    /// Whether the board may be put up now. If not, it is remembered that it is owed (`owed`).
    pub(super) fn due(&self) -> bool {
        let soon = self.shown().at.is_some_and(|t| t.elapsed() < EVERY);
        self.held.store(soon, Ordering::SeqCst);
        !soon
    }

    pub(super) fn owed(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// What there is to see now: kept, and sent to those who watch if it changed.
    pub(super) fn show(&self, mut view: Value) {
        view["id"] = self.id.into();
        let text = view.to_string();
        let mut s = self.shown();
        if s.text == text {
            return;
        }
        for line in &s.lines {
            self.send(line, &view);
        }
        (s.last, s.text, s.at) = (Some(view), text, Some(Instant::now()));
    }
}
