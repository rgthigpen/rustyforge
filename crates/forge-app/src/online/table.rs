//! What every person at the table is shown while somebody else decides, and how the cards are numbered for each of them.
//!
//! While one player is asked, the others get `watch`: their own view of the board and who is waited for, nothing about
//! the question. It is sent only when it changed for that player, at most ten times a second for each, and the last
//! state always arrives (the seat that waits looks again every tenth of a second). What the computers do shows the same
//! way. In a game on this computer's window nobody watches: the window sees its own questions only.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use forge_engine::{Agent, Decision, Game, PlayerId};
use serde_json::{Value, json};

use crate::seat::{Ctl, Line};
use crate::view::{Book, Viewer};

/// Sees every message that goes to a person, with the game as it is at that moment. For tests, which check that nothing
/// hidden is sent against what is true in the game.
pub trait Spy: Send + Sync {
    /// `kind` is `ask`, `watch` or `over`.
    fn sent(&self, seat: usize, game: &Game, message: &Value, kind: &str);
    /// The game as it is at a question of anybody: for a spy that keeps track of what was seen.
    fn look(&self, _game: &Game) {}
    /// Entries of the log that were just made for the person in this seat, as they will read them.
    fn told(&self, _seat: usize, _game: &Game, _entries: &[Value]) {}
}

/// The shortest time between two `watch` messages to one player.
const EVERY: Duration = Duration::from_millis(100);

/// The line and control of a person at a seat.
pub type Seated = (Arc<dyn Line>, Arc<Ctl>, Arc<Book>);

/// A person who watches, and the state of what they were sent.
struct Watcher {
    line: Arc<dyn Line>,
    ctl: Arc<Ctl>,
    sent: Mutex<Sent>,
}

#[derive(Default)]
struct Sent {
    last: Option<String>,
    /// Who was said to be away to somebody who is asked.
    away: Vec<usize>,
    at: Option<Instant>,
    /// Something was not sent because it was too soon.
    waiting: bool,
}

pub struct Table {
    names: Vec<String>,
    views: Vec<Mutex<Viewer>>,
    /// Whose view keeps a log, and so looks at the game whenever the table does.
    keeps: Vec<bool>,
    /// By seat: persons who are told how the table is, or nobody.
    watchers: Vec<Option<Watcher>>,
    /// Who the game waits for now.
    asked: Mutex<Option<PlayerId>>,
    /// Someone came or went: the watchers have news.
    stale: AtomicBool,
    spy: Option<Arc<dyn Spy>>,
}

impl Table {
    /// A game on this computer's window: the engine's numbers, and nobody watches. `books` are the logs of the seats
    /// that people sit in.
    pub fn local(names: Vec<String>, books: Vec<Option<Arc<Book>>>) -> Self {
        let keeps = books.iter().map(Option::is_some).collect();
        let views = (0..names.len())
            .map(|i| {
                let view = Viewer::local(PlayerId(i as u8));
                Mutex::new(match books.get(i).cloned().flatten() {
                    Some(book) => view.reading(book),
                    None => view,
                })
            })
            .collect();
        Self {
            keeps,
            watchers: names.iter().map(|_| None).collect(),
            names,
            views,
            asked: Mutex::new(None),
            stale: AtomicBool::new(false),
            spy: None,
        }
    }

    /// A game over the internet: each person has their own numbers and watches. `persons` is the line and control of
    /// the seats that people sit in.
    pub fn online(
        names: Vec<String>,
        persons: Vec<Option<Seated>>,
        printings: &[crate::view::Printings],
        spy: Option<Arc<dyn Spy>>,
    ) -> Self {
        let views = (0..names.len())
            .map(|i| {
                let me = PlayerId(i as u8);
                Mutex::new(match &persons[i] {
                    Some((_, _, book)) => Viewer::online(me, printings.to_vec()).reading(Arc::clone(book)),
                    None => Viewer::local(me),
                })
            })
            .collect();
        let keeps = persons.iter().map(Option::is_some).collect();
        let watchers = persons
            .into_iter()
            .map(|p| p.map(|(line, ctl, _)| Watcher { line, ctl, sent: Mutex::new(Sent::default()) }))
            .collect();
        Self { names, views, keeps, watchers, asked: Mutex::new(None), stale: AtomicBool::new(false), spy }
    }

    /// Entries of the log that this person will read, as they were just made.
    pub fn told(&self, seat: usize, game: &Game, entries: &[Value]) {
        if let Some(spy) = &self.spy
            && !entries.is_empty()
        {
            spy.told(seat, game, entries);
        }
    }

    /// A message to the person in this seat is about to go: a test looks at it.
    pub fn spied(&self, seat: usize, game: &Game, message: &Value, kind: &str) {
        if let Some(spy) = &self.spy {
            spy.sent(seat, game, message, kind);
        }
    }

    /// What this player is shown, and how their cards are numbered.
    pub fn view(&self, p: PlayerId) -> MutexGuard<'_, Viewer> {
        self.views[usize::from(p.0)].lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Looks at the game for everybody whose cards are numbered for them, so that no card keeps a number after it went
    /// where they can't follow it.
    pub fn observe(&self, game: &Game) {
        if let Some(spy) = &self.spy {
            spy.look(game);
        }
        for (seat, (v, keeps)) in self.views.iter().zip(&self.keeps).enumerate() {
            if *keeps {
                let new = v.lock().unwrap_or_else(|e| e.into_inner()).observe(game);
                self.told(seat, game, &new);
            }
        }
    }

    /// Somebody's connection changed: the others are told at the next look.
    pub fn changed(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }

    /// Tells every person but the one that is asked how the table is. `asked` is who the game waits for, if anyone.
    pub fn watch(&self, game: &Game, asked: Option<PlayerId>) {
        if self.watchers.iter().all(Option::is_none) {
            return;
        }
        if let Ok(mut now) = self.asked.lock() {
            *now = asked;
        }
        for (i, w) in self.watchers.iter().enumerate() {
            let Some(w) = w else { continue };
            if asked == Some(PlayerId(i as u8)) {
                // they have the board with their question
                if let Ok(mut sent) = w.sent.lock() {
                    sent.last = None;
                    sent.waiting = false;
                }
                continue;
            }
            self.tell(game, i, w, asked, false);
        }
    }

    /// Sends what was held back, or what changed because somebody went away or came back.
    pub fn flush(&self, game: &Game) {
        if self.watchers.iter().all(Option::is_none) {
            return;
        }
        let mut stale = self.stale.swap(false, Ordering::SeqCst);
        for w in self.watchers.iter().flatten() {
            stale |= w.ctl.news.swap(false, Ordering::SeqCst);
        }
        let asked = self.asked.lock().map_or(None, |a| *a);
        for (i, w) in self.watchers.iter().enumerate() {
            let Some(w) = w else { continue };
            if asked == Some(PlayerId(i as u8)) {
                // the question stays; only who is away is said again
                if stale {
                    let list = self.away_list();
                    let changed = w.sent.lock().is_ok_and(|mut s| std::mem::replace(&mut s.away, list.clone()) != list);
                    if changed {
                        w.line.away(list);
                    }
                }
                continue;
            }
            let held = w.sent.lock().is_ok_and(|s| s.waiting);
            if held || stale {
                self.tell(game, i, w, asked, true);
            }
        }
    }

    /// Whether everybody but this player is out of the game: they have lost it (`out`, by seat) or given it up. Then
    /// there is nothing left to decide, and the game ends as soon as the engine looks.
    pub fn alone(&self, me: PlayerId, out: &[bool]) -> bool {
        let gave_up = |o: &Watcher| o.ctl.conceded.load(Ordering::SeqCst);
        self.watchers.iter().enumerate().all(|(i, w)| {
            i == usize::from(me.0) || out.get(i).copied().unwrap_or(false) || w.as_ref().is_some_and(gave_up)
        })
    }

    /// The game was played again up to an answer of `who` that was taken back, when the log was `log` entries long:
    /// what everybody was told stands, the log says what happened, and the watchers are shown the table anew.
    pub fn played_again(&self, game: &Game, who: PlayerId, log: usize) {
        for (seat, v) in self.views.iter().enumerate() {
            let me = PlayerId(seat as u8);
            v.lock().unwrap_or_else(|e| e.into_inner()).played_again(log, crate::undo::note(game, who, me));
        }
        for w in self.watchers.iter().flatten() {
            if let Ok(mut sent) = w.sent.lock() {
                sent.last = None;
            }
        }
        self.changed();
    }

    /// The people who would have to agree before `me` takes an answer back: everybody else who is still in the game
    /// (`out`, by seat).
    fn voters(&self, me: PlayerId, out: &[bool]) -> impl Iterator<Item = &Watcher> {
        self.watchers.iter().enumerate().filter_map(move |(i, w)| {
            let w = w.as_ref()?;
            let still = i != usize::from(me.0) && !out.get(i).copied().unwrap_or(false);
            (still && !w.ctl.conceded.load(Ordering::SeqCst)).then_some(w)
        })
    }

    /// Whether there is anybody to ask.
    pub fn can_ask(&self, me: PlayerId, out: &[bool]) -> bool {
        self.voters(me, out).next().is_some()
    }

    /// Asks the others whether `me` may take an answer back.
    pub fn ask_undo(&self, me: PlayerId, out: &[bool]) {
        let name = self.names[usize::from(me.0)].clone();
        for w in self.voters(me, out) {
            w.ctl.vote.store(0, Ordering::SeqCst);
            w.line.undo_asked(Some(name.clone()));
        }
    }

    /// What the others said: `None` while somebody has not answered yet. Somebody who is away says no.
    pub fn undo_votes(&self, me: PlayerId, out: &[bool]) -> Option<bool> {
        let mut all = true;
        for w in self.voters(me, out) {
            match w.ctl.vote.load(Ordering::SeqCst) {
                _ if w.ctl.away.load(Ordering::SeqCst) => return Some(false),
                2 => return Some(false),
                1 => {}
                _ => all = false,
            }
        }
        all.then_some(true)
    }

    /// The asking is over.
    pub fn undo_asked_over(&self, me: PlayerId, out: &[bool]) {
        for w in self.voters(me, out) {
            w.line.undo_asked(None);
        }
    }

    /// The seats whose people are away now.
    pub fn away_list(&self) -> Vec<usize> {
        self.watchers
            .iter()
            .enumerate()
            .filter(|(_, o)| o.as_ref().is_some_and(|o| o.ctl.away.load(Ordering::SeqCst)))
            .map(|(k, _)| k)
            .collect()
    }

    fn tell(&self, game: &Game, i: usize, w: &Watcher, asked: Option<PlayerId>, held: bool) {
        let Ok(mut sent) = w.sent.lock() else { return };
        if sent.at.is_some_and(|t| t.elapsed() < EVERY) {
            sent.waiting = true;
            return;
        }
        let _ = held;
        let away = self.away_list();
        let waiting = asked.map(|p| json!({ "id": p.0, "name": self.names[usize::from(p.0)] }));
        let board = self.view(PlayerId(i as u8)).board(game, asked);
        let message = json!({ "board": board, "waiting": waiting, "away": away });
        let text = message.to_string();
        sent.waiting = false;
        if sent.last.as_deref() == Some(text.as_str()) {
            return;
        }
        sent.last = Some(text);
        sent.at = Some(Instant::now());
        drop(sent);
        self.spied(i, game, &message, "watch");
        w.line.watch(message);
    }
}

/// A computer player whose moves are shown to the people at the table.
pub struct Watched {
    pub inner: Box<dyn Agent>,
    pub table: Arc<Table>,
    pub me: PlayerId,
}

impl Agent for Watched {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        self.table.observe(game);
        self.table.watch(game, Some(self.me));
        self.inner.decide(game, d)
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        self.inner.concedes(game, player)
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[forge_engine::Choice]) -> bool {
        self.inner.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        self.inner.settled(game, d, answer);
    }
}

/// The value that `watch` sends for a board that is `Value::Null`-free, for the tests to build on.
pub fn is_watch(v: &Value) -> bool {
    v.get("board").is_some() && v.get("waiting").is_some()
}
