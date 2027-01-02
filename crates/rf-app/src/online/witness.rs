//! The check after a match, on the computer of each player: was everything as it was shown?
//!
//! While a match goes on, the player's own program keeps what the host sent of the deals, a hash of every question and
//! board, and what the player answered ([`Witness`]). When the match is over the host sends the record of its games
//! (`deal::Proof`), and each game is played again here from that record, with this program's own rules ([`check`]):
//!
//! - the shuffle comes from what the host had settled before the deal and has this player's number in it;
//! - this player's deck is the one that they brought, or since they sideboarded in the match the one that they sent then,
//!   and the others' decks are legal;
//! - in a match of an ordinary room everybody has the same cards in every game, wherever they put them;
//! - every move that is in the record is one that the rules allow, and leads to the end that was shown;
//! - every question and board that this player was shown is what the game was at that moment, and their answers are the
//!   ones that they gave;
//! - nobody took back a move after they had seen something new, unless this player had agreed.
//!
//! The numbers of cards are made up for each message (`view::numbers`), so they are compared by where they appear, not by
//! what they are.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rf_engine::decide::{Refusal, Then};
use rf_engine::{Agent, Choice, Decision, Game, Mulligan, Outcome, PlayerId, Question};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::deal::{self, Proof, Terms};
use super::event_client;
use super::event_msg::{self, Act, DeckSent, Stage};
use super::proto::{RoomView, ToClient, ToHost};
use super::runner;
use super::tour_msg::{MORE_TURNS, TourStage};
use crate::decks::{Deck, Line};
use crate::formats::{self, Kind};
use crate::limited::packs::Card;
use crate::seat::Reply;
use crate::setup;
use crate::undo::{self, Entry, NOBODY, Step};
use crate::view::{self, Viewer};
use crate::world::World;

/// What came out of the check of a match, or of all matches of an event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// The games that were played again and are as they were shown.
    pub fine: u32,
    /// What is not as it was shown, in a sentence each.
    pub wrong: Vec<String>,
    /// Games that could not be checked: this program did not see them from the start, or they broke off.
    pub unknown: u32,
    /// Players whose deck is not legal in this format.
    pub illegal: Vec<String>,
}

/// The records of a match have to be here this long after its end.
const PATIENCE: Duration = Duration::from_secs(30);
/// The longest game that is played again.
const MOST_ENTRIES: usize = 4_000_000;
/// The longest that the games of one match are played again.
const MOST_TIME: Duration = Duration::from_secs(300);

type Hash = [u8; 16];

/// A question or board as it came.
#[derive(Clone, Debug)]
struct Shown {
    /// Which one of this game.
    n: usize,
    board: Hash,
    ask: Option<Asked>,
}

#[derive(Clone, Debug)]
struct Asked {
    q: u64,
    what: Hash,
    /// Only shown, to be clicked away.
    notice: bool,
    /// Something is tried on a copy of the game: this choice, once it is only to be confirmed.
    trying: bool,
    confirm: Option<usize>,
    reply: Option<Reply>,
}

/// What this program saw of one game.
#[derive(Clone, Debug, Default)]
struct Seen {
    /// Before the first question: only then is all of it known.
    commit: String,
    share: String,
    /// The hashes of everybody's numbers, as they were before this player's was said.
    seals: Option<Vec<Option<String>>>,
    name: String,
    /// The cards that this player's deck may have been, if it is known: how many of each, by name. More than one if
    /// they sent a change and have not heard yet whether it was taken.
    decks: Vec<Cards>,
    room: Option<RoomView>,
    shown: Vec<Shown>,
    /// The number of things shown before the player gave up.
    gave_up: Option<usize>,
    /// How often the player let somebody take something back.
    allowed: usize,
    over: Option<(String, bool, Hash)>,
    /// In a tournament: the number of things shown when this player was first told that the round's time was over.
    heard_over: Option<usize>,
}

/// How many of each card there are: main deck with commanders, and sideboard (not in an event, where it is what is left
/// of the pool).
type Cards = (HashMap<String, usize>, Option<HashMap<String, usize>>);

/// Keeps what one player's program sees and says.
#[derive(Default)]
pub struct Witness {
    name: String,
    /// The deck that was brought, or in an event the event's own.
    deck: Option<Cards>,
    /// A deck that was sent before the room said where it is.
    early: Option<Cards>,
    /// The deck for the rest of the match, since a change between games was taken.
    swapped: Option<Cards>,
    /// Changes that were sent and not yet answered, with their number in an event.
    tried: Vec<(u32, Cards)>,
    /// The round of the event that the changes are of.
    round: usize,
    room: Option<RoomView>,
    /// By the number of the deal.
    games: HashMap<u32, Seen>,
    /// The deals that were given to be checked: a host that was started again may send their records again.
    done: HashSet<u32>,
    /// The deal of the game that is played.
    now: Option<u32>,
    proofs: Vec<Proof>,
    /// The records should be here by then.
    due: Option<Instant>,
    /// They are waited for when the connection is back: that it is cut is not the host's doing.
    waits: bool,
    /// The connection is gone for good.
    lost: bool,
}

fn count<'a>(lines: impl Iterator<Item = (&'a str, usize)>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for (name, n) in lines {
        *out.entry(name.to_lowercase()).or_default() += n;
    }
    out
}

fn cards_of(deck: &Deck) -> Cards {
    let of = |l: &'_ Line| (l.name.clone(), l.count);
    let main: Vec<_> = deck.main.iter().chain(&deck.commander).map(of).collect();
    let side: Vec<_> = deck.sideboard.iter().map(of).collect();
    (count(main.iter().map(|(n, c)| (n.as_str(), *c))), Some(count(side.iter().map(|(n, c)| (n.as_str(), *c)))))
}

fn cards_sent(deck: &DeckSent) -> Cards {
    (count(deck.main.iter().chain(&deck.commanders).map(|s| (s.name.as_str(), usize::from(s.n)))), None)
}

impl Witness {
    /// Looks at a message from the host. Gives back what is to be said to it at once, and whether the message is only for
    /// this check and nobody else's.
    pub fn hears(&mut self, message: &ToClient) -> (Option<ToHost>, bool) {
        match message {
            ToClient::Welcome { name, .. } => self.name.clone_from(name),
            ToClient::Room(room) => {
                let lobby = room.phase == "lobby";
                if let Some(early) = self.early.take().filter(|_| lobby) {
                    self.deck = Some(early);
                }
                // no match is on: the next one begins with the deck as it was brought
                if lobby {
                    self.swapped = None;
                    self.tried.clear();
                }
                self.room = Some(room.clone());
            }
            // the host has taken a change that was sent; nothing that was not sent is believed
            ToClient::Yours { now, .. } => {
                let now = cards_of(&Deck::parse(now, "Deck"));
                if let Some(at) = self.tried.iter().position(|(_, c)| *c == now) {
                    self.swapped = Some(self.tried.swap_remove(at).1);
                    self.tried.clear();
                }
            }
            ToClient::Verdict { ok: false, .. } if self.room.as_ref().is_some_and(|r| r.phase != "lobby") => {
                self.tried.pop();
            }
            ToClient::Event { event } => {
                self.follow(event);
                // the records of all its matches come at the end
                if event.stage == Stage::Over && self.due.is_none() && self.played() {
                    self.due = Some(Instant::now() + PATIENCE);
                }
            }
            // the table is closed: nothing more comes
            ToClient::Gone { .. } if self.due.is_some() => self.due = Some(Instant::now()),
            ToClient::Tour { tour } => {
                // every match of a round begins with the deck as it was brought
                if tour.rounds.len() != self.round {
                    self.round = tour.rounds.len();
                    self.swapped = None;
                    self.tried.clear();
                }
                if tour.time_over
                    && let Some(g) = self.now.and_then(|d| self.games.get_mut(&d)).filter(|g| g.over.is_none())
                {
                    g.heard_over.get_or_insert(g.shown.len());
                }
                // the records of all its matches come at the end
                if tour.stage == TourStage::Over && self.due.is_none() && self.played() {
                    self.due = Some(Instant::now() + PATIENCE);
                }
            }
            ToClient::Deal { deal, commit } => {
                // the same deal again, after a new connection: the same number
                let known = self.games.get(deal).filter(|g| g.commit == *commit);
                let share = known.map_or_else(|| deal::hex(&super::chance::key()), |g| g.share.clone());
                if known.is_none() {
                    let seen = Seen {
                        commit: commit.clone(),
                        share: share.clone(),
                        name: self.name.clone(),
                        decks: self.decks(),
                        room: self.room.clone(),
                        ..Seen::default()
                    };
                    self.games.insert(*deal, seen);
                }
                self.now = Some(*deal);
                let seal = deal::unhex(&share).map(|s| deal::hex(&deal::seal(&s))).unwrap_or_default();
                return (Some(ToHost::Seal { deal: *deal, seal }), true);
            }
            ToClient::Seals { deal, seals } => {
                let Some(g) = self.games.get_mut(deal) else { return (None, true) };
                // the number is said once the others' hashes are here, and they can't be others after that
                if g.seals.get_or_insert_with(|| seals.clone()) != seals {
                    return (None, true);
                }
                return (Some(ToHost::Share { deal: *deal, share: g.share.clone() }), true);
            }
            ToClient::Ask { ask } => self.shown(ask, true),
            ToClient::Watch { watch } => self.shown(watch, false),
            ToClient::Over { over } => {
                let text = over["text"].as_str().unwrap_or_default().to_owned();
                if let Some(g) = self.now.and_then(|d| self.games.get_mut(&d)) {
                    g.over = Some((text, over["won"] == true, hash_board(&over["view"])));
                    // in an event or a tournament the records come when all of it is over
                    let event = g.room.as_ref().is_some_and(|r| r.limited.is_some() || r.tour.is_some());
                    if over["match"]["over"] == true && !event {
                        self.due = Some(Instant::now() + PATIENCE);
                    }
                }
            }
            ToClient::Proof { proof, .. } => {
                self.proofs.push((**proof).clone());
                return (None, true);
            }
            _ => {}
        }
        (None, false)
    }

    /// The connection is cut, or is back.
    pub fn linked(&mut self, up: bool) {
        if up && std::mem::take(&mut self.waits) {
            self.due = Some(Instant::now() + PATIENCE);
        } else if !up && self.due.take().is_some() {
            self.waits = true;
        }
    }

    /// The connection is gone, and the host has not said that the table is closed.
    pub fn lost(&mut self) {
        self.lost = true;
        if self.due.is_some() || std::mem::take(&mut self.waits) {
            self.due = Some(Instant::now());
        }
    }

    /// Whether there is a game that was played to its end and not checked.
    fn played(&self) -> bool {
        self.games.values().any(|g| g.over.is_some())
    }

    /// What the event says of this player's deck: a change between games that was taken or refused, and that it is over
    /// with its match.
    fn follow(&mut self, event: &event_msg::State) {
        if let Some(at) = self.tried.iter().position(|(seq, _)| *seq == event.ack) {
            let (_, cards) = self.tried.remove(at);
            if event.refused.is_none() {
                self.swapped = Some(cards);
                self.tried.clear();
            }
        }
        let round = event.table.rounds.len();
        if round != self.round || !event_client::playing(event) {
            self.swapped = None;
            self.tried.clear();
            self.round = round;
        }
        // a program that was started again knows the event's deck only from here, and what is played of it too
        let of = |cards: &[Card]| (count(cards.iter().map(|c| (c.name.as_str(), 1))), None);
        if self.deck.is_none() && !event.deck.is_empty() {
            let mut all = event.deck.clone();
            all.extend(event.deck_commanders.iter().cloned());
            self.deck = Some(of(&all));
            if !event.swapped.is_empty() {
                self.swapped = Some(of(&event.swapped));
            }
        }
    }

    /// What this player's deck may be now; none if it is not known.
    fn decks(&self) -> Vec<Cards> {
        let Some(known) = self.swapped.as_ref().or(self.deck.as_ref()) else { return Vec::new() };
        std::iter::once(known).chain(self.tried.iter().map(|(_, c)| c)).cloned().collect()
    }

    /// Looks at what the player says to the host.
    pub fn says(&mut self, message: &ToHost) {
        match message {
            ToHost::Deck { text } => {
                let cards = cards_of(&Deck::parse(text, "Deck"));
                match self.room.as_ref().map(|r| r.phase.as_str()) {
                    None => self.early = Some(cards),
                    Some("lobby") => self.deck = Some(cards),
                    // the host does not take it once a match is on
                    Some(_) => {}
                }
            }
            ToHost::Sideboard { text } => self.tried.push((0, cards_of(&Deck::parse(text, "Deck")))),
            ToHost::Event { act: Act::Deck { deck, .. }, .. } => self.deck = Some(cards_sent(deck)),
            ToHost::Event { seq, act: Act::Sideboard { deck } } => self.tried.push((*seq, cards_sent(deck))),
            _ => {}
        }
        let Some(g) = self.now.and_then(|d| self.games.get_mut(&d)) else { return };
        match message {
            ToHost::Answer { q, reply } => {
                // the first answer to a question is the one that counts
                let asked = g.shown.iter_mut().rev().filter_map(|s| s.ask.as_mut()).find(|a| a.q == *q);
                if let Some(a) = asked.filter(|a| a.reply.is_none()) {
                    a.reply = Some(reply.clone());
                }
            }
            ToHost::Concede | ToHost::Leave => {
                g.gave_up.get_or_insert(g.shown.len());
            }
            ToHost::Vote { allow: true } => g.allowed += 1,
            _ => {}
        }
    }

    fn shown(&mut self, message: &Value, asks: bool) {
        let Some(g) = self.now.and_then(|d| self.games.get_mut(&d)) else { return };
        let Some(n) = message["n"].as_u64() else { return };
        let trying = message["trying"].is_object();
        let ask = asks.then(|| Asked {
            q: message["q"].as_u64().unwrap_or(0),
            what: hash_ask(message),
            notice: message.get("notice").is_some(),
            trying,
            confirm: message["trying"]["choice"].as_u64().map(|i| i as usize),
            reply: None,
        });
        let new = Shown { n: n as usize, board: hash_board(&message["board"]), ask };
        // the last thing comes again after a new connection
        let same = |s: &Shown| {
            s.n == new.n && s.board == new.board && s.ask.as_ref().map(|a| a.what) == new.ask.as_ref().map(|a| a.what)
        };
        if !g.shown.iter().any(same) {
            g.shown.push(new);
        }
    }

    /// The games whose records are all here, or should be: to be given to [`check_all`].
    pub fn ready(&mut self, last: bool) -> Option<Case> {
        let late = self.due.is_some_and(|t| Instant::now() >= t);
        if !last && !late {
            return None;
        }
        self.due = None;
        let mut proofs = std::mem::take(&mut self.proofs);
        let had = !proofs.is_empty();
        proofs.retain(|p| !self.done.contains(&p.deal) || self.games.contains_key(&p.deal));
        // nothing but what was checked before
        if had && proofs.is_empty() {
            return None;
        }
        let newest = proofs.iter().map(|p| p.deal).max();
        // a game that was begun since then is not of this match
        let of = |deal: u32| late && !last || newest.is_some_and(|n| deal <= n);
        let (games, rest) = std::mem::take(&mut self.games).into_iter().partition(|(deal, _)| of(*deal));
        self.games = rest;
        let games: HashMap<u32, Seen> = games;
        self.done.extend(games.keys().copied().chain(proofs.iter().map(|p| p.deal)));
        // deals whose shuffle the host knew and that were not played
        // (but for a deal that a tournament's round ran out of time over)
        let never = |g: &&Seen| g.seals.is_some() && g.shown.is_empty() && g.over.is_none() && g.heard_over.is_none();
        let dropped = games.values().filter(never).count();
        Some(Case { proofs, games, dropped, lost: self.lost })
    }
}

/// The games of a match, as they were seen and as the host says they were.
#[derive(Default)]
pub struct Case {
    proofs: Vec<Proof>,
    games: HashMap<u32, Seen>,
    dropped: usize,
    /// The connection was lost before all records were there.
    lost: bool,
}

/// So many deals of a match may come to nothing: somebody left, or the host's program was in trouble, just when the cards
/// were dealt. A host that deals until it likes the shuffle has more.
const MOST_DROPPED: usize = 1;

// ---- hashes ---------------------------------------------------------------------------------------------------------

/// Numbers of cards in messages are not below this (`view::numbers`).
const NUMBERS: u64 = 0x0010_0000;

fn hash_board(board: &Value) -> Hash {
    let mut board = board.clone();
    if let Some(b) = board.as_object_mut() {
        // how much of the log there was, and who is waited for, are not of the game
        b.remove("log_len");
        b.remove("priority");
    }
    hash(&board)
}

/// The question itself: what the game asks, not how the seat dresses it (`seat::Seat::question`). The board is hashed for
/// itself.
fn hash_ask(ask: &Value) -> Hash {
    let mut ask = ask.clone();
    if let Some(a) = ask.as_object_mut() {
        for key in [
            "q", "n", "at", "stops", "refusal", "refused", "undo", "away", "picked", "planned", "declared", "trying",
            "board", "claude", "lists",
        ] {
            a.remove(key);
        }
        if a.remove("notice").is_some() {
            for key in ["choices", "min", "max"] {
                a.remove(key);
            }
        }
    }
    hash(&ask)
}

fn hash(v: &Value) -> Hash {
    let mut h = Sha256::new();
    feed(&mut h, v, &mut HashMap::new());
    let whole: [u8; 32] = h.finalize().into();
    std::array::from_fn(|i| whole[i])
}

fn feed(h: &mut Sha256, v: &Value, seen: &mut HashMap<u64, usize>) {
    match v {
        Value::Null => h.update(b"n"),
        Value::Bool(b) => h.update(if *b { b"t" } else { b"f" }),
        Value::Number(n) => match n.as_u64().filter(|n| *n >= NUMBERS) {
            // a card goes by when it was first named
            Some(card) => {
                let next = seen.len();
                h.update(format!("#{};", seen.entry(card).or_insert(next)));
            }
            None => h.update(format!("{n};")),
        },
        Value::String(s) => {
            h.update(format!("s{};", s.len()));
            h.update(s.as_bytes());
        }
        Value::Array(list) => {
            h.update(format!("[{};", list.len()));
            for v in list {
                feed(h, v, seen);
            }
        }
        Value::Object(map) => {
            h.update(format!("{{{};", map.len()));
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_unstable();
            for k in keys {
                h.update(format!("s{};", k.len()));
                h.update(k.as_bytes());
                feed(h, &map[k.as_str()], seen);
            }
        }
    }
}

// ---- the check --------------------------------------------------------------------------------------------------------

/// How the check of one game ended, when it is not as it was shown.
#[derive(Debug, PartialEq, Eq)]
enum Fault {
    /// It can't be checked.
    Unknown,
    /// In a sentence.
    Wrong(String),
}

fn wrong(text: impl Into<String>) -> Fault {
    Fault::Wrong(text.into())
}

/// Plays the games of a match again. Slow: seconds for a long match. The engine wants a big stack:
/// call it on a thread that has one ([`STACK`]).
pub fn check_all(world: &World, case: Case) -> Checked {
    let mut out = Checked::default();
    let end = Instant::now() + MOST_TIME;
    let Case { mut proofs, mut games, dropped, lost } = case;
    proofs.sort_by_key(|p| p.deal);
    let several = proofs.len() > 1;
    let mut changed = cards_changed(&proofs, &games);
    for (i, proof) in proofs.iter().enumerate() {
        let Some(seen) = games.remove(&proof.deal) else {
            out.unknown += 1;
            continue;
        };
        for name in illegal(world, proof, &seen) {
            if !out.illegal.contains(&name) {
                out.illegal.push(name);
            }
        }
        let result = catch_unwind(AssertUnwindSafe(|| check(world, proof, &seen, end)))
            // a bug of this program
            .unwrap_or(Err(Fault::Unknown));
        match result {
            Ok(()) => out.fine += 1,
            Err(Fault::Unknown) => out.unknown += 1,
            Err(Fault::Wrong(text)) if several => out.wrong.push(format!("Game {}: {text}", i + 1)),
            Err(Fault::Wrong(text)) => out.wrong.push(text),
        }
    }
    if dropped > MOST_DROPPED {
        out.wrong.push("The host shuffled again and again before a game.".to_owned());
    }
    out.wrong.append(&mut changed);
    // a game that was played to its end and that the host says nothing of (one that was stopped has no record)
    let missing = games.values().filter(|g| g.over.is_some()).count();
    if lost {
        out.unknown += missing as u32;
    } else if missing > 0 {
        out.wrong.push("The host sent no record.".to_owned());
    }
    out
}

/// What the engine's own thread has on the host.
pub const STACK: usize = 64 << 20;

fn terms_of(proof: &Proof) -> Option<Terms> {
    serde_json::from_str(&proof.terms).ok()
}

/// The people whose cards, main deck and sideboard together, were not the same in all games of an ordinary room's match.
/// (In an event the sideboard is what is left of the pool, and basic lands come as they are wanted.)
fn cards_changed(proofs: &[Proof], games: &HashMap<u32, Seen>) -> Vec<String> {
    let ordinary =
        |p: &&Proof| games.get(&p.deal).is_some_and(|g| g.room.as_ref().is_some_and(|r| r.limited.is_none()));
    let mut first: HashMap<String, HashMap<String, usize>> = HashMap::new();
    let mut out: Vec<String> = Vec::new();
    for terms in proofs.iter().filter(ordinary).filter_map(terms_of) {
        for p in terms.seats.iter().filter(|p| p.person) {
            let lines = p.deck.main.iter().chain(&p.deck.sideboard).chain(&p.deck.commander);
            let cards = count(lines.map(|l| (l.name.as_str(), l.count)));
            let said = format!("{}'s cards were not the same in every game.", p.name);
            if *first.entry(p.name.clone()).or_insert_with(|| cards.clone()) != cards && !out.contains(&said) {
                out.push(said);
            }
        }
    }
    out
}

/// The others at the table whose deck is not legal for the game that the room said it was. In an event the decks come from
/// what everybody opened, which is not known here.
fn illegal(world: &World, proof: &Proof, seen: &Seen) -> Vec<String> {
    let (Some(terms), Some(room)) = (terms_of(proof), seen.room.as_ref().filter(|r| r.limited.is_none())) else {
        return Vec::new();
    };
    let Some(kind) = Kind::from_key(&room.kind) else { return Vec::new() };
    let format = world.format(&room.format);
    let others = terms.seats.iter().filter(|p| p.name != seen.name);
    others
        .filter(|p| formats::check(kind, format, &p.deck, &world.cards, &world.formats).is_some())
        .map(|p| p.name.clone())
        .collect()
}

fn check(world: &World, proof: &Proof, seen: &Seen, end: Instant) -> Result<(), Fault> {
    let terms = terms_of(proof).ok_or(wrong("The host's record can't be read."))?;
    let me = terms.seats.iter().position(|p| p.person && p.name == seen.name);
    let me = me.ok_or(wrong("The host's record is of another table."))?;
    // the shuffle
    let secret = deal::unhex(&proof.secret).ok_or(wrong("The host's record can't be read."))?;
    if deal::hex(&deal::commit(&secret, &proof.terms)) != seen.commit {
        return Err(wrong("The decks or the shuffle were changed after the deal."));
    }
    if proof.shares.len() != terms.seats.len() || proof.shares[me].as_deref() != Some(&seen.share) {
        return Err(wrong("Your number isn't in the shuffle."));
    }
    let sealed = |s: &Option<String>| s.as_deref().and_then(deal::unhex).map(|s| deal::hex(&deal::seal(&s)));
    if seen.seals != Some(proof.shares.iter().map(sealed).collect()) {
        return Err(wrong("A number of the shuffle was changed after yours was known."));
    }
    let shares: Vec<Option<[u8; 32]>> = proof.shares.iter().map(|s| s.as_deref().and_then(deal::unhex)).collect();
    let key = deal::key(&secret, &proof.terms, &shares);
    // what is played
    let (mine, my_side) = cards_of(&terms.seats[me].deck);
    let is_mine = |(main, side): &Cards| *main == mine && side.as_ref().is_none_or(|s| Some(s) == my_side.as_ref());
    if !seen.decks.is_empty() && !seen.decks.iter().any(is_mine) {
        return Err(wrong("You played with another deck than yours."));
    }
    let kind = Kind::from_key(&terms.kind).ok_or(wrong("The host's record can't be read."))?;
    if let Some(room) = seen.room.as_ref().filter(|r| r.limited.is_none())
        && (room.kind != terms.kind || room.planechase != terms.planechase || room.communal != terms.communal)
    {
        return Err(wrong("The host's record is of another kind of game."));
    }
    let rule = Mulligan::named(&terms.mulligan).ok_or(wrong("The host's record can't be read."))?;
    let Some(tape) = &proof.tape else { return Err(Fault::Unknown) };
    let tape = undo::read(tape, MOST_ENTRIES).ok_or(wrong("The host's record can't be read."))?;
    if tape.iter().any(|e| matches!(e, Entry::Back(who, _) if *who == NOBODY)) {
        return Err(Fault::Unknown);
    }
    // the game again
    let players: Vec<(String, Deck)> = terms.seats.iter().map(|p| (p.name.clone(), p.deck.clone())).collect();
    let begin = || {
        let game = setup::keyed_game(&world.library, kind, players.clone(), &world.cards, true, terms.planes(), key);
        game.map(|mut g| {
            g.mulligan = rule;
            g
        })
        .map_err(|_| Fault::Unknown)
    };
    let mut game = begin()?;
    let arts = view::arts(&game, players.iter().map(|(_, d)| d));
    let mut shown: HashMap<usize, Vec<(Shown, bool)>> = HashMap::new();
    for s in &seen.shown {
        let Some(at) = proof.marks.get(s.n) else {
            return Err(wrong("The host's record leaves out what you were shown."));
        };
        shown.entry(*at).or_default().push((s.clone(), false));
    }
    let gave_up = seen.gave_up.map(|n| n.checked_sub(1).and_then(|n| proof.marks.get(n)).copied().unwrap_or(0));
    let reading = Arc::new(Mutex::new(Reading {
        me: PlayerId(me as u8),
        backs: backs(&tape, me),
        tape,
        pos: 0,
        live: Vec::new(),
        next: 0,
        until: 0,
        wanted: None,
        fault: None,
        viewer: Viewer::online(PlayerId(me as u8), arts),
        shown,
        gave_up,
        allowed: seen.allowed,
        known: HashMap::new(),
        tried: false,
        mana: false,
        pending: None,
        early: None,
        doubt: None,
        end,
    }));
    let mut agents: Vec<Box<dyn Agent>> = terms
        .seats
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let reader = Reader { me: PlayerId(i as u8), person: p.person, reading: Arc::clone(&reading) };
            Box::new(reader) as Box<dyn Agent>
        })
        .collect();
    let open = || reading.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // as `runner::play_watched` goes back to where an answer was taken back
    let mut copies: VecDeque<(Game, usize, usize)> = VecDeque::new();
    let mut fresh = true;
    // where in the record each turn ended
    let mut turns: Vec<usize> = Vec::new();
    if proof.last_turn.is_some() {
        let tournament = seen.room.as_ref().and_then(|r| r.tour.as_ref()).is_some_and(|t| t.minutes > 0);
        if !tournament || seen.heard_over.is_none() {
            return Err(wrong("The host ended the game before the round's time was over."));
        }
    }
    let result = loop {
        let result = if fresh { game.play(&mut agents, 1) } else { game.resume(&mut agents, game.turn + 1) };
        let mut r = open();
        if let Some(fault) = r.fault.take() {
            return Err(fault);
        }
        if let Some(cut) = r.wanted.take() {
            while copies.back().is_some_and(|(_, step, _)| *step > cut) {
                copies.pop_back();
            }
            r.live.truncate(cut);
            r.until = cut;
            (r.tried, r.mana) = (false, false);
            (r.pending, r.early) = (None, None);
            match copies.back() {
                Some((copy, step, done)) => {
                    (game, r.next, fresh) = (copy.clone(), *step, false);
                    turns.truncate(*done);
                }
                None => {
                    r.next = 0;
                    drop(r);
                    (game, fresh) = (begin()?, true);
                    turns.clear();
                }
            }
            continue;
        }
        match result {
            Ok(Outcome::TurnLimit) => {
                let step = if r.next < r.until { r.next } else { r.live.len() };
                turns.push(r.pos);
                if proof.last_turn.is_some_and(|last| turns.len() >= last as usize) {
                    break Ok(Outcome::TurnLimit);
                }
                copies.push_back((game.clone(), step, turns.len()));
                if copies.len() > 4 {
                    copies.pop_front();
                }
                fresh = false;
            }
            other => break other,
        }
    };
    let mut r = open();
    let turn = game.turn;
    // a round ends a game only so many turns after the player heard that its time was over
    if let Some(last) = proof.last_turn
        && matches!(result, Ok(Outcome::TurnLimit))
    {
        let heard = seen.heard_over.unwrap_or(0).checked_sub(1).and_then(|i| seen.shown.get(i));
        let at = heard.and_then(|s| proof.marks.get(s.n)).copied().unwrap_or(0);
        let done = turns.iter().filter(|end| **end < at).count();
        if (last as usize) < done + MORE_TURNS as usize {
            return Err(wrong("The host ended the game too soon after the round's time was over."));
        }
    }
    let (text, winner) = runner::ending(&game, result);
    let won = winner == Some(me);
    if r.pos < r.tape.len() {
        return Err(wrong(format!("The game was over on turn {turn}, but the host went on.")));
    }
    if r.shown.values().flatten().any(|(_, found)| !found) {
        return Err(not_so(turn));
    }
    // what was answered for the player at the end, when nothing was left to decide
    let others_out = game.player_ids().all(|p| usize::from(p.0) == me || game.player(p).lost);
    if let Some(turn) = r.doubt
        && !won
        && !others_out
    {
        return Err(answered(turn));
    }
    if let Some((said, said_won, board)) = &seen.over {
        r.viewer.observe(&game);
        let view = hash_board(&r.viewer.board(&game, None));
        if *said != runner::told(&game, &text, won) || *said_won != won || *board != view {
            return Err(wrong("The game ended another way than you were shown."));
        }
    }
    Ok(())
}

fn not_so(turn: u32) -> Fault {
    wrong(format!("What you were shown on turn {turn} isn't what happened."))
}

fn answered(turn: u32) -> Fault {
    wrong(format!("The host answered for you on turn {turn}."))
}

/// For each time that somebody else took an answer back: the entry of the tape with that answer.
fn backs(tape: &[Entry], me: usize) -> HashSet<usize> {
    let mut live: Vec<usize> = Vec::new();
    let mut out = HashSet::new();
    for (i, e) in tape.iter().enumerate() {
        match e {
            Entry::Step(_) => live.push(i),
            Entry::Back(who, to) => {
                if usize::from(*who) != me {
                    out.extend(live.get(*to));
                }
                live.truncate(*to);
            }
        }
    }
    out
}

/// A step that is of the game as it is now.
struct Live {
    step: Step,
    /// Its entry in the tape.
    at: usize,
    /// Who decided, if they did anything but pass.
    acts: Option<PlayerId>,
}

/// Where the check of a game is.
struct Reading {
    me: PlayerId,
    tape: Vec<Entry>,
    pos: usize,
    live: Vec<Live>,
    /// The steps that are given again after something was taken back.
    next: usize,
    until: usize,
    wanted: Option<usize>,
    fault: Option<Fault>,
    viewer: Viewer,
    /// By place in the tape: what was shown then, and whether it was found to be so.
    shown: HashMap<usize, Vec<(Shown, bool)>>,
    gave_up: Option<usize>,
    allowed: usize,
    /// The entries that somebody else took back, and what they knew there.
    backs: HashSet<usize>,
    known: HashMap<usize, (u128, Vec<bool>)>,
    /// The player tried an action: what they answered then is given again without asking.
    tried: bool,
    /// They said with a mana ability which kind of mana it is to make.
    mana: bool,
    /// What the player is asked while others are asked too, until their answer comes, and as it was shown to them.
    pending: Option<Decision>,
    early: Option<Asked>,
    /// The turn of the first answer that was given for the player, or is another than theirs, though they had not given
    /// up. That is so when nobody else is left; it is not if they are asked anything later.
    doubt: Option<u32>,
    end: Instant,
}

impl Reading {
    fn over(&mut self) -> bool {
        if self.fault.is_none() && Instant::now() > self.end {
            self.fault = Some(Fault::Unknown);
        }
        self.fault.is_some()
    }

    fn fail(&mut self, fault: Fault) {
        self.fault.get_or_insert(fault);
    }

    /// The next step, if the game is only played again up to where something was taken back.
    fn again(&mut self) -> Option<Step> {
        let step = (self.next < self.until).then(|| self.live[self.next].step.clone())?;
        self.next += 1;
        Some(step)
    }

    /// Compares what was shown at this place of the tape with the game as it is. `d` is the question that the player is
    /// asked now, if they are.
    fn look(&mut self, game: &Game, d: Option<&Decision>) {
        let Some(mut shown) = self.shown.remove(&self.pos) else { return };
        if shown.iter().any(|(_, found)| !found) {
            self.viewer.observe(game);
            let board = hash_board(&self.viewer.board(game, None));
            let asks = d.map(|d| {
                let mut ask = self.viewer.ask(game, d, None);
                let what = hash_ask(&ask);
                ask["notice"] = Value::Bool(true);
                (hash_board(&ask["board"]), what, hash_ask(&ask))
            });
            for (s, found) in &mut shown {
                *found |= match &s.ask {
                    None => s.board == board,
                    // on a copy of the game, for the player only: what is done then is compared like all else
                    Some(a) if a.trying => true,
                    Some(a) => asks.is_some_and(|(board, what, notice)| {
                        s.board == board && a.what == if a.notice { notice } else { what }
                    }),
                };
            }
        }
        self.shown.insert(self.pos, shown);
    }

    /// The same while somebody else is asked: the player may have a question of their own (`Agent::ahead`).
    fn look_early(&mut self, game: &Game) {
        let pending = self.pending.clone();
        self.look(game, pending.as_ref());
        if pending.is_some() {
            let here = self.shown.get(&self.pos).into_iter().flatten();
            let last = here.filter_map(|(s, _)| s.ask.as_ref()).rfind(|a| !a.notice).cloned();
            self.early = last.or(self.early.take());
        }
    }

    /// Goes to the next entry: all that was shown at this one must have been so.
    fn step(&mut self, game: &Game, step: Step, acts: Option<PlayerId>) {
        if self.shown.remove(&self.pos).is_some_and(|s| s.iter().any(|(_, found)| !found)) {
            self.fail(not_so(game.turn));
        }
        self.live.push(Live { step, at: self.pos, acts });
        self.pos += 1;
    }

    /// The next entry of the tape, which has to be a step.
    fn read(&mut self, game: &Game) -> Option<Step> {
        match self.tape.get(self.pos) {
            Some(Entry::Step(step)) => Some(step.clone()),
            _ => {
                self.fail(wrong(format!("The host's record ends on turn {}.", game.turn)));
                None
            }
        }
    }

    fn broken(&mut self, game: &Game) {
        self.fail(wrong(format!("The host's record doesn't keep to the rules on turn {}.", game.turn)));
    }

    /// Whether the player had given up by now.
    fn gave_up(&self) -> bool {
        self.gave_up.is_some_and(|at| self.pos >= at)
    }

    /// Whether the answer in the tape is the one that the player gave.
    fn mine(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        let early = self.early.take();
        if self.gave_up() {
            return;
        }
        let here = self.shown.get(&self.pos).into_iter().flatten();
        let last = here.filter_map(|(s, _)| s.ask.as_ref()).rfind(|a| !a.notice).cloned().or(early);
        let (tried, mana) = (self.tried, std::mem::take(&mut self.mana));
        let Some(ask) = last else {
            // not asked: they passed as their stops say, blocks are declared all at once, and what was answered while an
            // action was tried is not asked again
            let passes = d.question == Question::Priority && answer == [0];
            let known = passes
                || matches!(d.question, Question::Block(_))
                || tried
                || mana && d.question == Question::ManaColor;
            if !known {
                self.doubt.get_or_insert(game.turn);
            }
            return;
        };
        self.tried = false;
        let Some(reply) = &ask.reply else {
            self.doubt.get_or_insert(game.turn);
            return;
        };
        // they were there to answer after all
        if let Some(turn) = self.doubt {
            self.fail(answered(turn));
        }
        let same = match reply {
            Reply::Confirm if ask.confirm.is_some() => {
                self.tried = true;
                ask.confirm.is_some_and(|i| answer == [i])
            }
            // the card that is tried, clicked again, does it as well
            Reply::Pick(v) if ask.trying => {
                self.tried = true;
                v.len() != 1 || ask.confirm.is_none() || answer == v.as_slice()
            }
            Reply::Pick(v) => !d.allows(v) || answer == v.as_slice(),
            Reply::Make { pick, .. } => {
                self.mana = true;
                self.tried = ask.trying;
                ask.trying || !d.allows(&[*pick]) || answer == [*pick]
            }
            Reply::PassTurn | Reply::ResolveStack => d.question != Question::Priority || answer == [0],
            // blocks go by numbers of cards, which are not kept: the board shows them
            Reply::Blocks(_) | Reply::Confirm | Reply::Cancel | Reply::Undo => true,
        };
        // the others left while they were answering: it was answered for them before theirs came
        if !same {
            self.doubt.get_or_insert(game.turn);
        }
    }

    /// Somebody takes back what they had answered at step `to`.
    fn back(&mut self, game: &Game, who: PlayerId, to: usize) {
        let from = self.live.get(to).map(|l| l.at);
        let Some(from) = from else { return self.broken(game) };
        if who != self.me && !game.player(self.me).lost && !self.gave_up() {
            let acted = self.live[to..].iter().any(|l| l.acts.is_some_and(|p| p != who));
            let learned = self.known.get(&from).is_none_or(|(chance, known)| {
                undo::learned((*chance, game.rng.place()), (known, &view::known_to(game, who)))
            });
            if acted || learned {
                match self.allowed.checked_sub(1) {
                    Some(n) => self.allowed = n,
                    None => {
                        let name = &game.player(who).name;
                        self.fail(wrong(format!("{name} took back an action on turn {} without asking.", game.turn)));
                    }
                }
            }
        }
        if self.shown.remove(&self.pos).is_some_and(|s| s.iter().any(|(_, found)| !found)) {
            self.fail(not_so(game.turn));
        }
        self.wanted = Some(to);
        self.pos += 1;
    }
}

/// A player of the game that is played again: does what the tape says.
struct Reader {
    me: PlayerId,
    person: bool,
    reading: Arc<Mutex<Reading>>,
}

fn give_up() -> Vec<usize> {
    vec![usize::MAX]
}

impl Reader {
    fn open(&self) -> MutexGuard<'_, Reading> {
        self.reading.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A step that is a yes or no.
    fn flag(&self, game: &Game, look: Option<&Decision>, of: impl Fn(&Step) -> Option<bool>) -> bool {
        let mut r = self.open();
        if r.wanted.is_some() || r.over() {
            return false;
        }
        if let Some(step) = r.again() {
            return of(&step).unwrap_or(false);
        }
        r.look(game, look);
        let Some(step) = r.read(game) else { return false };
        let Some(b) = of(&step) else {
            r.broken(game);
            return false;
        };
        r.step(game, step, None);
        b
    }
}

impl Agent for Reader {
    /// A question that is shown to the player before the answers of others who are asked with them (`undo::Kept`).
    fn ahead(&mut self, game: &Game, d: &Decision, before: usize) {
        let mut r = self.open();
        if self.me != r.me || r.wanted.is_some() || r.next + before < r.until || r.over() {
            return;
        }
        (r.pending, r.early) = (Some(d.clone()), None);
        r.look_early(game);
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let mut r = self.open();
        if r.wanted.is_some() || r.over() {
            return give_up();
        }
        if let Some(step) = r.again() {
            return if let Step::Decide { answer, .. } = step { answer } else { give_up() };
        }
        if self.me == r.me {
            r.pending = None;
            r.look(game, Some(d));
        } else {
            r.look_early(game);
        }
        if r.backs.contains(&r.pos) {
            let (pos, known) = (r.pos, (game.rng.place(), view::known_to(game, self.me)));
            r.known.insert(pos, known);
        }
        if let Some(Entry::Back(who, to)) = r.tape.get(r.pos).cloned() {
            if who == self.me.0 {
                r.back(game, self.me, to);
            } else {
                r.broken(game);
            }
            return give_up();
        }
        let Some(step) = r.read(game) else { return give_up() };
        let Step::Decide { answer, .. } = &step else {
            r.broken(game);
            return give_up();
        };
        let answer = answer.clone();
        if self.me == r.me {
            r.mine(game, d, &answer);
        }
        let acts = undo::acts(game, d, &answer, self.person).then_some(d.player);
        r.step(game, step, acts);
        answer
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        // somebody with nothing to do but pass is shown what an opponent put on the stack (`Seat::has_priority`)
        let d = Decision {
            player,
            question: Question::Priority,
            source: None,
            choices: choices.to_vec(),
            min: 1,
            max: 1,
            about: None,
        };
        let mine = self.open().me == self.me;
        self.flag(game, mine.then_some(&d), |s| if let Step::Priority(b) = s { Some(*b) } else { None })
    }

    fn concedes(&mut self, game: &Game, _player: PlayerId) -> bool {
        let gives_up = self.flag(game, None, |s| if let Step::Concedes(b) = s { Some(*b) } else { None });
        let mut r = self.open();
        if gives_up && self.me == r.me && r.gave_up.is_none() {
            r.fail(wrong(format!("The host gave up for you on turn {}.", game.turn)));
        }
        gives_up
    }

    fn refused(&mut self, game: &Game, _why: &Refusal) -> Then {
        let mut r = self.open();
        if r.wanted.is_some() || r.over() {
            return Then::Change;
        }
        if let Some(step) = r.again() {
            return if let Step::Refused(then) = step { then } else { Then::Change };
        }
        r.look(game, None);
        match r.read(game) {
            // blocks that the rules don't allow never stay
            Some(Step::Refused(then @ (Then::Change | Then::AskAgain))) => {
                r.step(game, Step::Refused(then), None);
                then
            }
            Some(_) => {
                r.broken(game);
                Then::Change
            }
            None => Then::Change,
        }
    }

    fn offer_mana(&self) -> bool {
        self.person
    }

    fn pays_by_hand(&mut self, game: &Game, _player: PlayerId) -> bool {
        self.flag(game, None, |s| if let Step::ByHand(b) = s { Some(*b) } else { None })
    }

    fn settled(&mut self, game: &Game, d: &Decision, _answer: &[usize]) {
        let mut r = self.open();
        if r.wanted.is_none() && r.next >= r.until && !r.over() {
            let mine = (self.me == r.me && d.player == self.me).then_some(d);
            r.look(game, mine);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over() -> ToClient {
        ToClient::Over { over: serde_json::json!({ "text": "", "won": false, "view": {}, "match": { "over": true } }) }
    }

    /// The deals of one match, all but the last of which come to nothing.
    fn dropped(deals: u32) -> usize {
        let mut w = Witness::default();
        for deal in 1..=deals {
            let (seal, _) = w.hears(&ToClient::Deal { deal, commit: "c".into() });
            let Some(ToHost::Seal { seal, .. }) = seal else { panic!("{seal:?}") };
            let (share, _) = w.hears(&ToClient::Seals { deal, seals: vec![Some(seal.clone()), None] });
            let Some(ToHost::Share { share, .. }) = share else { panic!("{share:?}") };
            assert_eq!(deal::unhex(&share).map(|s| deal::hex(&deal::seal(&s))), Some(seal));
        }
        w.hears(&over());
        w.hears(&ToClient::Proof { proof: Box::new(Proof { deal: deals, ..Proof::default() }), last: true });
        w.ready(true).map_or(0, |c| c.dropped)
    }

    #[test]
    fn a_host_that_deals_until_it_likes_the_shuffle_is_noticed() {
        assert_eq!(dropped(1), 0);
        assert_eq!(dropped(4), 3);
    }

    /// A connection that is cut when the records should come is no fault of the host's.
    #[test]
    fn a_lost_connection_is_waited_for_and_never_held_against_the_host() {
        let mut w = Witness::default();
        w.hears(&ToClient::Deal { deal: 1, commit: "c".into() });
        w.hears(&over());
        assert!(w.due.is_some());
        w.linked(false);
        assert!(w.due.is_none() && w.ready(false).is_none());
        w.linked(true);
        assert!(w.due.is_some() && w.ready(false).is_none());
        w.linked(false);
        w.lost();
        assert!(w.ready(false).is_some_and(|c| c.lost && c.games.len() == 1));
    }

    #[test]
    fn a_number_is_not_said_for_other_hashes_or_an_unknown_deal() {
        let mut w = Witness::default();
        assert!(w.hears(&ToClient::Seals { deal: 1, seals: Vec::new() }).0.is_none());
        w.hears(&ToClient::Deal { deal: 1, commit: "c".into() });
        assert!(w.hears(&ToClient::Seals { deal: 1, seals: vec![None] }).0.is_some());
        assert!(w.hears(&ToClient::Seals { deal: 1, seals: vec![Some("a".into())] }).0.is_none());
    }

    /// Only what the player sent and the host has taken counts as their deck, until the match is over.
    #[test]
    fn a_deck_that_was_sideboarded_is_followed() {
        let room = |phase: &str| {
            let view = serde_json::json!({
                "kind": "duel", "format": "Any", "games": 3, "played": 1, "wins": [], "phase": phase,
                "seats": [], "you": 0,
            });
            ToClient::Room(serde_json::from_value(view).expect("a room"))
        };
        let text = |n: u32| format!("[Main]\n{n} Island\n[Sideboard]\n1 Forest\n");
        let cards = |n: u32| cards_of(&Deck::parse(&text(n), "Deck"));
        let mut w = Witness::default();
        // sent before the room has said where it is
        w.says(&ToHost::Deck { text: text(60) });
        w.hears(&room("lobby"));
        assert_eq!(w.decks(), [cards(60)]);
        w.hears(&room("between"));
        w.says(&ToHost::Deck { text: text(61) });
        w.says(&ToHost::Sideboard { text: text(62) });
        assert_eq!(w.decks(), [cards(60), cards(62)]);
        w.hears(&ToClient::Verdict { ok: false, short: None, long: None });
        assert_eq!(w.decks(), [cards(60)]);
        w.says(&ToHost::Sideboard { text: text(63) });
        // the host cannot put a deck of its own in place of one that was sent
        w.hears(&ToClient::Yours { brought: text(60), now: text(64) });
        w.hears(&ToClient::Yours { brought: text(60), now: text(63) });
        assert_eq!(w.decks(), [cards(63)]);
        w.hears(&room("lobby"));
        assert_eq!(w.decks(), [cards(60)]);
        // a program that was started again in the middle of a match knows no deck
        let mut w = Witness::default();
        w.says(&ToHost::Deck { text: text(60) });
        w.hears(&room("between"));
        assert!(w.decks().is_empty());
    }

    #[test]
    fn cards_go_by_where_they_appear_and_not_by_their_number() {
        let v = |a: u64, b: u64, life: u64| serde_json::json!({ "a": [a, b, a], "life": life });
        let n = NUMBERS;
        assert_eq!(hash(&v(n + 5, n + 9, 20)), hash(&v(n + 70, n + 2, 20)));
        assert_ne!(hash(&v(n + 5, n + 9, 20)), hash(&v(n + 5, n + 5, 20)));
        assert_ne!(hash(&v(n + 5, n + 9, 20)), hash(&v(n + 5, n + 9, 19)));
    }
}
