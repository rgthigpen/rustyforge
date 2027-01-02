//! What every person at the table is shown while somebody else decides, and how the cards are numbered for each of them.
//!
//! While one player is asked, the others get `watch`: their own view of the board and who is waited for, nothing about
//! the question. It is sent only when it changed for that player, at most ten times a second for each, and the last
//! state always arrives: what was too soon is sent a tenth of a second later, unless a question came first. What the
//! computers do shows the same way, in a game on this computer's window as on the internet, so that the window follows
//! the turn (which step it is) also when nobody asks it anything.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rf_engine::{Agent, Decision, Game, PlayerId};
use serde_json::{Value, json};

use super::gallery::Gallery;
use crate::seat::{Ctl, Line};
use crate::undo::Undo;
use crate::view::{Arts, Book, Viewer};

/// Sees every message that goes to a person, with the game as it is at that moment. For tests, which check that nothing
/// hidden is sent against what is true in the game.
pub trait Spy: Send + Sync {
    /// `kind` is `ask`, `watch` or `over`.
    fn sent(&self, seat: usize, game: &Game, message: &Value, kind: &str);
    /// The game as it is at a question of anybody: for a spy that keeps track of what was seen.
    fn look(&self, _game: &Game) {}
    /// Entries of the log that were just made for the person in this seat, as they will read them.
    fn told(&self, _seat: usize, _game: &Game, _entries: &[Value]) {}
    /// The seat is given priority, whether it is asked or passes at once.
    fn handed(&self, _seat: usize, _game: &Game) {}
    /// A board for those who watch without playing (`Gallery`), whether anybody does at the moment or not.
    fn outsider(&self, _game: &Game, _message: &Value) {}
    /// Entries of the log that were just made for those who watch.
    fn outsider_told(&self, _game: &Game, _entries: &[Value]) {}
    /// What a person in this seat of a draft or sealed event is about to be told, and what is true then.
    fn event(&self, _seat: usize, _truth: &super::event::Truth, _state: &super::event_msg::State) {}
}

/// The shortest time between two `watch` messages to one player.
const EVERY: Duration = Duration::from_millis(100);

/// The line and control of a person at a seat.
pub type Seated = (Arc<dyn Line>, Arc<Ctl>, Arc<Book>);

/// A person who watches, and the state of what they were sent.
struct Watcher {
    line: Arc<dyn Line>,
    ctl: Arc<Ctl>,
    sent: Arc<Mutex<Sent>>,
}

#[derive(Default)]
struct Sent {
    last: Option<String>,
    /// The number of a question that they were asked at the same time as others (`Agent::ahead`), until the game takes
    /// the answer or it is known that they gave one.
    open: Option<u64>,
    /// Who was said to be away to somebody who is asked.
    away: Vec<usize>,
    at: Option<Instant>,
    /// Something was not sent because it was too soon.
    waiting: bool,
    /// What was too soon, as it was then, and where in the game that was: sent a little later, unless something newer or
    /// a question comes first.
    pending: Option<(Value, Option<usize>)>,
    /// A thread is to send `pending`.
    scheduled: bool,
    /// The game is over: nothing more is sent, so that nothing comes after what says so.
    closed: bool,
}

/// What the people at the table see of the seats that Claude plays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Claude {
    /// Who thinks now.
    thinking: Option<u8>,
    /// Where the built-in AI made the last decision instead, and why, in a sentence: by seat.
    stepped_in: BTreeMap<u8, String>,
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
    /// Whether the board names who is waited for: on the internet, where it is somebody else's turn to think; not on
    /// this computer, where it would only flash the computer's name at each of its moves.
    names_who: bool,
    spy: Option<Arc<dyn Spy>>,
    /// Where those who watch see the game, and what an outsider knows of it.
    gallery: Option<(Arc<Gallery>, Mutex<Viewer>)>,
    /// The journal of the game: each message says where in it it belongs (`at`), which stays on this computer
    /// (`net::Remote`).
    undo: Option<Arc<Undo>>,
    /// `None` if Claude does not play here.
    claude: Mutex<Option<Claude>>,
    /// Everybody may look up every deck, and each message to a person says so (`lists`).
    lists: AtomicBool,
}

impl Watcher {
    /// Whether they still think about a question that they were asked at the same time as others.
    fn thinks(&self) -> bool {
        self.sent.lock().is_ok_and(|s| s.open.is_some_and(|q| q != self.ctl.answered.load(Ordering::SeqCst)))
    }

    /// Whether they have just answered such a question, which the game has not taken yet: said once.
    fn just_answered(&self) -> bool {
        !self.thinks() && self.sent.lock().is_ok_and(|mut s| s.open.take().is_some())
    }
}

impl Table {
    /// A game on this computer's window: the engine's numbers. `persons` is the line and control of the seats that
    /// people sit in: they watch what the others do.
    pub fn local(names: Vec<String>, persons: Vec<Option<Seated>>, arts: &Arts) -> Self {
        let keeps = persons.iter().map(Option::is_some).collect();
        let views = (0..names.len())
            .map(|i| {
                let view = Viewer::local(PlayerId(i as u8), Arc::clone(arts));
                Mutex::new(match persons.get(i).and_then(|p| p.as_ref()) {
                    Some((_, _, book)) => view.reading(Arc::clone(book)),
                    None => view,
                })
            })
            .collect();
        let watchers =
            persons.into_iter().map(|p| p.map(|(line, ctl, _)| Watcher { line, ctl, sent: Arc::default() })).collect();
        let (asked, stale) = (Mutex::new(None), AtomicBool::new(false));
        Self {
            keeps,
            watchers,
            names,
            views,
            asked,
            stale,
            names_who: false,
            spy: None,
            gallery: None,
            undo: None,
            claude: Mutex::default(),
            lists: AtomicBool::new(false),
        }
    }

    /// A game over the internet: each person has their own numbers and watches. `persons` is the line and control of
    /// the seats that people sit in.
    pub fn online(names: Vec<String>, persons: Vec<Option<Seated>>, arts: &Arts, spy: Option<Arc<dyn Spy>>) -> Self {
        let views = (0..names.len())
            .map(|i| {
                let me = PlayerId(i as u8);
                Mutex::new(match &persons[i] {
                    Some((_, _, book)) => Viewer::online(me, Arc::clone(arts)).reading(Arc::clone(book)),
                    None => Viewer::local(me, Arc::clone(arts)),
                })
            })
            .collect();
        let keeps = persons.iter().map(Option::is_some).collect();
        let watchers =
            persons.into_iter().map(|p| p.map(|(line, ctl, _)| Watcher { line, ctl, sent: Arc::default() })).collect();
        let (asked, stale) = (Mutex::new(None), AtomicBool::new(false));
        Self {
            names,
            views,
            keeps,
            watchers,
            asked,
            stale,
            names_who: true,
            spy,
            gallery: None,
            undo: None,
            claude: Mutex::default(),
            lists: AtomicBool::new(false),
        }
    }

    /// The same table, and what goes on at it can be watched from `gallery`.
    pub fn watched_from(mut self, gallery: Arc<Gallery>, arts: &Arts) -> Self {
        let book = Arc::new(Book::default());
        gallery.begin(Arc::clone(&book));
        let eyes = Viewer::outsider(Arc::clone(arts)).reading(book);
        self.gallery = Some((gallery, Mutex::new(eyes)));
        self
    }

    /// The same table, and what is shown to its people says where in this journal it belongs.
    pub fn following(mut self, undo: Arc<Undo>) -> Self {
        self.undo = Some(undo);
        self
    }

    /// Claude plays at this table.
    pub fn seats_claude(&self) {
        if let Ok(mut c) = self.claude.lock() {
            c.get_or_insert_default();
        }
    }

    /// The decklists of this game are public.
    pub fn opens_lists(&self) {
        self.lists.store(true, Ordering::SeqCst);
    }

    pub fn lists_open(&self) -> bool {
        self.lists.load(Ordering::SeqCst)
    }

    /// Claude begins to think for this seat, or nobody does any longer. Everybody sees it with the next
    /// [`Table::watch`].
    pub fn claude_thinks(&self, seat: Option<PlayerId>) {
        if let Ok(mut c) = self.claude.lock()
            && let Some(c) = c.as_mut()
        {
            c.thinking = seat.map(|p| p.0);
        }
    }

    /// The built-in AI decided for this seat of Claude's, and why; or Claude did (`None`).
    pub fn claude_replaced(&self, seat: PlayerId, why: Option<&str>) {
        if let Ok(mut c) = self.claude.lock()
            && let Some(c) = c.as_mut()
        {
            match why {
                Some(why) => c.stepped_in.insert(seat.0, why.to_owned()),
                None => c.stepped_in.remove(&seat.0),
            };
        }
    }

    /// What a message to the people at the table says of Claude's seats (`claude`): who is `thinking` (a seat or null)
    /// and where the built-in AI `steppedIn` (`[seat, why]` each). Not before everybody has kept their opening hand,
    /// because nobody is told who still thinks about theirs. Nothing at a table without Claude.
    pub fn claude_said(&self, game: &Game) -> Option<Value> {
        let c = self.claude.lock().ok()?.clone()?;
        let thinking = c.thinking.filter(|_| game.opening.is_none());
        let stepped: Vec<Value> = c.stepped_in.iter().map(|(seat, why)| json!([seat, why])).collect();
        Some(json!({ "thinking": thinking, "steppedIn": stepped }))
    }

    /// Whether somebody gave the game up and the engine has not seen it yet: nobody should think on.
    pub fn given_up(&self, game: &Game) -> bool {
        self.watchers.iter().enumerate().any(|(i, w)| {
            w.as_ref().is_some_and(|w| w.ctl.conceded.load(Ordering::SeqCst)) && !game.player(PlayerId(i as u8)).lost
        })
    }

    /// Where in the journal the game is.
    pub fn place(&self) -> Option<usize> {
        self.undo.as_ref().map(|u| u.place())
    }

    /// The outsider looks at the game, so that their numbers and log follow it.
    fn observe_outsider(&self, game: &Game) {
        let Some((_, eyes)) = &self.gallery else { return };
        let new = eyes.lock().unwrap_or_else(|e| e.into_inner()).observe(game);
        if let Some(spy) = &self.spy
            && !new.is_empty()
        {
            spy.outsider_told(game, &new);
        }
    }

    /// Puts up what there is to see for those who watch, if it is not too soon. `result` is the end of the game.
    fn show_gallery(&self, game: &Game, asked: Option<PlayerId>, result: Option<&str>) {
        let Some((gallery, eyes)) = &self.gallery else { return };
        if result.is_none() && !gallery.due() {
            return;
        }
        self.observe_outsider(game);
        let waiting = self.waits_for(game, asked, None);
        let board = eyes.lock().unwrap_or_else(|e| e.into_inner()).board(game, asked);
        let mut message = json!({ "board": board, "waiting": waiting, "away": self.away_list() });
        if let Some(text) = result {
            message["result"] = text.into();
        }
        if let Some(spy) = &self.spy {
            spy.outsider(game, &message);
        }
        gallery.show(message);
    }

    /// The game is over: those who watch see how it ended.
    pub fn ended(&self, game: &Game, text: &str) {
        self.show_gallery(game, None, Some(text));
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

    /// The player of this seat is given priority: a test looks at the order.
    pub fn handed(&self, seat: usize, game: &Game) {
        if let Some(spy) = &self.spy {
            spy.handed(seat, game);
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
        self.observe_outsider(game);
    }

    /// A question is about to go to this player: what was held back for them is older than it, and is not sent.
    pub fn hold_off(&self, p: PlayerId) {
        if let Some(Some(w)) = self.watchers.get(usize::from(p.0))
            && let Ok(mut sent) = w.sent.lock()
        {
            sent.pending = None;
            sent.waiting = false;
        }
    }

    /// This player was asked question `q` while others are asked too: they keep it until they answer.
    pub fn asks(&self, p: PlayerId, q: u64) {
        self.set_open(p, Some(q));
    }

    /// The game waits for the answer of this player now, as for any other.
    pub fn taken(&self, p: PlayerId) {
        self.set_open(p, None);
    }

    fn set_open(&self, p: PlayerId, q: Option<u64>) {
        if let Some(Some(w)) = self.watchers.get(usize::from(p.0))
            && let Ok(mut sent) = w.sent.lock()
        {
            sent.open = q;
            sent.last = None;
        }
    }

    /// Who is waited for, as this player is told, or somebody who only watches (`None`). Who has kept their opening
    /// hand and who thinks about another one is not told before everybody has kept.
    fn waits_for(&self, game: &Game, asked: Option<PlayerId>, me: Option<usize>) -> Value {
        let Some(p) = asked else { return Value::Null };
        let named = |p: PlayerId| json!({ "id": p.0, "name": self.names[usize::from(p.0)] });
        if game.opening.is_none() {
            return named(p);
        }
        let others: Vec<PlayerId> =
            game.player_ids().filter(|p| Some(usize::from(p.0)) != me && !game.player(*p).lost).collect();
        match others[..] {
            [only] => named(only),
            _ => json!({ "id": null, "name": if me.is_some() { "the others" } else { "the players" } }),
        }
    }

    /// The game is over: what was held back is dropped and nothing more is sent, so that the end of the game is the last
    /// thing each person was told (it is sent again to one who comes back).
    pub fn close(&self) {
        for w in self.watchers.iter().flatten() {
            if let Ok(mut sent) = w.sent.lock() {
                sent.closed = true;
                sent.pending = None;
                sent.waiting = false;
            }
        }
    }

    /// Somebody's connection changed: the others are told at the next look.
    pub fn changed(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }

    /// Tells every person but the one that is asked how the table is. `asked` is who the game waits for, if anyone.
    pub fn watch(&self, game: &Game, asked: Option<PlayerId>) {
        if let Ok(mut now) = self.asked.lock() {
            *now = asked;
        }
        self.show_gallery(game, asked, None);
        for (i, w) in self.watchers.iter().enumerate() {
            let Some(w) = w else { continue };
            if asked == Some(PlayerId(i as u8)) {
                // they have the board with their question
                if let Ok(mut sent) = w.sent.lock() {
                    sent.last = None;
                    sent.waiting = false;
                    sent.pending = None;
                }
                continue;
            }
            // they have a question of their own
            if w.thinks() {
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
        if stale || self.gallery.as_ref().is_some_and(|(g, _)| g.owed()) {
            self.show_gallery(game, asked, None);
        }
        for (i, w) in self.watchers.iter().enumerate() {
            let Some(w) = w else { continue };
            if asked == Some(PlayerId(i as u8)) || w.thinks() {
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
            if w.just_answered() || held || stale {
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
        if let Some((_, eyes)) = &self.gallery {
            let mut eyes = eyes.lock().unwrap_or_else(|e| e.into_inner());
            eyes.played_again(log, crate::undo::note(game, who, crate::view::NOBODY));
        }
        for w in self.watchers.iter().flatten() {
            if let Ok(mut sent) = w.sent.lock() {
                sent.last = None;
                sent.open = None;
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
        if sent.closed {
            return;
        }
        let _ = held;
        let away = self.away_list();
        let waiting = self.waits_for(game, asked.filter(|_| self.names_who), Some(i));
        let board = self.view(PlayerId(i as u8)).board(game, asked);
        let mut message = json!({ "board": board, "waiting": waiting, "away": away });
        if let Some(claude) = self.claude_said(game) {
            message["claude"] = claude;
        }
        if self.lists_open() {
            message["lists"] = json!(true);
        }
        let soon = sent.at.is_some_and(|t| t.elapsed() < EVERY);
        if soon {
            // too soon: it goes a little later, as it is now, unless something newer or a question comes first
            sent.waiting = true;
            self.spied(i, game, &message, "watch");
            sent.pending = Some((message, self.place()));
            if !sent.scheduled {
                sent.scheduled = true;
                let wait = EVERY.saturating_sub(sent.at.map_or(Duration::ZERO, |t| t.elapsed()));
                let (shared, line) = (Arc::clone(&w.sent), Arc::clone(&w.line));
                let spawned = std::thread::Builder::new().name("watch".into()).spawn(move || {
                    std::thread::sleep(wait);
                    let Ok(mut s) = shared.lock() else { return };
                    s.scheduled = false;
                    if s.closed {
                        s.pending = None;
                        return;
                    }
                    if let Some((mut message, at)) = s.pending.take() {
                        let text = message.to_string();
                        s.waiting = false;
                        if s.last.as_deref() != Some(text.as_str()) {
                            s.last = Some(text);
                            s.at = Some(Instant::now());
                            // sent while `sent` is held, so that a question that comes now goes after it
                            if let Some(at) = at {
                                message["at"] = at.into();
                            }
                            line.watch(message);
                        }
                    }
                });
                if spawned.is_err() {
                    sent.scheduled = false;
                }
            }
            return;
        }
        let text = message.to_string();
        sent.waiting = false;
        sent.pending = None;
        if sent.last.as_deref() == Some(text.as_str()) {
            return;
        }
        sent.last = Some(text);
        sent.at = Some(Instant::now());
        drop(sent);
        self.spied(i, game, &message, "watch");
        if let Some(at) = self.place() {
            message["at"] = at.into();
        }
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

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[rf_engine::Choice]) -> bool {
        self.table.handed(usize::from(player.0), game);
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
