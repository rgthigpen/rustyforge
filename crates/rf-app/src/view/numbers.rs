//! The numbers that cards go by in what a player is sent.
//!
//! The engine gives a card one number for the whole game. In a game over the internet that is too much: a modified
//! client could tell that a creature that went back to a hand and was cast face down is the one it saw before, or guess
//! a card from its place in a deck list. So every number in a message to a player is made for that player and means
//! nothing:
//!
//! - a card in a hand or library that the player may not look into goes by its place only (which hand, which place in
//!   it), so its number says nothing about the card;
//! - a card that the player may see, or follow as a thing on the table, has a random number that stays as long as the
//!   player can follow it, and is new whenever the card became unknown to them in between: it went to a hand or a
//!   library they can't see into, or was turned face down or exiled face down (unless they may look at it anyway).
//!
//! The numbers are looked at often (`Viewer::observe`, at every question of the game), so that a card that goes
//! unseen and returns between two messages cannot keep its number.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rf_engine::rules::Zone;
use rf_engine::state::CardId;
use rf_engine::{Decision, Game, PlayerId};
use serde_json::Value;

use super::log::{Book, Reader};
use super::{Arts, Eyes};

/// Numbers of cards that were seen: random ones are drawn from here up to `PLACES`, a place gets one from `PLACES` on,
/// and nothing from the engine is anywhere near.
const FRESH: u32 = 0x0010_0000;
const PLACES: u32 = 0x8000_0000;
/// A card that the copy of a game made (a try of an action) has and the game does not yet.
const STRANGE: u32 = 0x7000_0000;

/// What a player knows about a card, as far as the numbers go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Not seen yet.
    New,
    /// Hidden, in a hand or library they can't see into (or nowhere).
    Hidden,
    /// The player may see what it is.
    Open,
    /// The player can follow it on the table, but not see what it is.
    Down,
}

/// The numbers one player has been given.
#[derive(Clone, Debug, Default)]
pub struct Numbers {
    /// By engine number: the random number, and what the card was at the last look.
    fresh: Vec<u32>,
    mode: Vec<Mode>,
    /// By engine number: the number of its place, while it is hidden.
    place: Vec<u32>,
    /// The random numbers that were given out ever, so that none is given twice.
    used: HashSet<u32>,
    back: HashMap<u32, CardId>,
    /// By engine number: the card's `timestamp` and zone at the last look. The engine sets the timestamp whenever a card
    /// enters a zone and whenever one is turned up or down, so a card that went somewhere unseen and came back between
    /// two looks shows a new one. (Not set: phasing, which hides nothing; and what goes to the command zone or nowhere
    /// by `designations.rs`, `dungeon.rs`, `effect.rs`, `restart.rs`, `leaving.rs`, `lasting.rs`, `stack.rs` and the
    /// cleanup in `turn.rs`, which never come back.)
    stamp: Vec<(u64, Zone)>,
    /// By player: the face-down cards in their exile, in the order of the list, at the last look.
    exiled: Vec<Vec<CardId>>,
}

impl Numbers {
    /// The number a card goes by.
    pub fn of(&self, id: CardId) -> u32 {
        let i = id.0 as usize;
        match self.mode.get(i) {
            Some(Mode::Open | Mode::Down) => self.fresh[i],
            Some(Mode::Hidden) if self.place[i] != 0 => self.place[i],
            // not in a hand or library (a copy that is gone, say): a number of its own, which says nothing
            Some(Mode::Hidden) => self.fresh[i],
            _ => STRANGE.wrapping_add(id.0),
        }
    }

    /// The card that a number was given for, if the card can be named by it: not a place, which shifts.
    pub fn card(&self, number: u32) -> Option<CardId> {
        self.back.get(&number).copied()
    }

    fn draw(&mut self) -> u32 {
        loop {
            let mut raw = [0u8; 4];
            getrandom::fill(&mut raw).expect("the system has no secure random source");
            let n = FRESH + u32::from_le_bytes(raw) % (PLACES - FRESH);
            if self.used.insert(n) {
                return n;
            }
        }
    }

    /// Looks at the game: which card is what to this player now, and what that does to their numbers.
    fn observe(&mut self, game: &Game, me: PlayerId) {
        let eyes = Eyes::with(game, me, None, &[]);
        let n = game.cards.len();
        self.fresh.resize(n, 0);
        self.mode.resize(n, Mode::New);
        self.place.resize(n, 0);
        self.stamp.resize(n, (0, Zone::Nowhere));
        self.exiled.resize(game.players.len(), Vec::new());
        self.place.fill(0);
        for (p, player) in game.players.iter().enumerate() {
            let at = |zone: u32, i: usize| PLACES | ((p as u32 & 0x7f) << 24) | (zone << 23) | (i as u32 & 0x7f_ffff);
            for (i, id) in player.hand.iter().enumerate() {
                self.place[id.0 as usize] = at(0, i);
            }
            for (i, id) in player.library.iter().enumerate() {
                self.place[id.0 as usize] = at(1, i);
            }
        }
        self.back.clear();
        // face-down cards in exile that were shuffled together: where each lies says nothing, so none keeps its number
        let mut shuffled = vec![false; n];
        for (p, player) in game.players.iter().enumerate() {
            let down: Vec<CardId> = player.exile.iter().copied().filter(|id| !eyes.knows(*id)).collect();
            let before: Vec<CardId> = self.exiled[p].iter().copied().filter(|id| down.contains(id)).collect();
            let now: Vec<CardId> = down.iter().copied().filter(|id| before.contains(id)).collect();
            if before != now {
                for id in &down {
                    shuffled[id.0 as usize] = true;
                }
            }
            self.exiled[p] = down;
        }
        for i in 0..n {
            let id = CardId(i as u32);
            let c = game.card(id);
            let now = match c.zone {
                Zone::Hand | Zone::Library => {
                    if eyes.knows(id) || (c.zone == Zone::Hand && game.knows_card(me, id)) {
                        Mode::Open
                    } else {
                        Mode::Hidden
                    }
                }
                Zone::Exile | Zone::Battlefield | Zone::Stack | Zone::PhasedOut => {
                    if eyes.knows(id) {
                        Mode::Open
                    } else {
                        Mode::Down
                    }
                }
                Zone::AttractionDeck
                | Zone::ContraptionDeck
                | Zone::PlanarDeck
                | Zone::StickerSheets
                | Zone::Sideboard
                | Zone::Nowhere => Mode::Hidden,
                _ => Mode::Open,
            };
            let before = self.mode[i];
            // a card that entered a zone since the last look, and that this player can't identify now or couldn't
            // before, may be another: a card turned up where it lies is the same
            let (stamp, zone) = self.stamp[i];
            let came = c.timestamp != stamp && !(before == Mode::Down && now == Mode::Open && zone == c.zone);
            let fresh_again = shuffled[i] || (came && (now == Mode::Down || before == Mode::Down));
            let keeps = matches!((before, now), (Mode::Open, Mode::Open) | (Mode::Down, Mode::Down | Mode::Open))
                && !fresh_again;
            self.stamp[i] = (c.timestamp, c.zone);
            if matches!(now, Mode::Open | Mode::Down) && !keeps {
                self.fresh[i] = self.draw();
            }
            if now == Mode::Hidden && self.place[i] == 0 && (self.fresh[i] == 0 || before != Mode::Hidden) {
                self.fresh[i] = self.draw();
            }
            self.mode[i] = now;
            if matches!(now, Mode::Open | Mode::Down) {
                self.back.insert(self.fresh[i], id);
            }
        }
    }
}

/// What one player is shown, and how: the board and the questions as they see them, with the numbers they are given.
/// Local games keep the engine's numbers, so that the window's motion stays as it is.
#[derive(Clone, Debug)]
pub struct Viewer {
    pub me: PlayerId,
    numbers: Option<Numbers>,
    arts: Arts,
    /// What this player was told of the game's log, if they read one.
    book: Option<Arc<Book>>,
    reader: Reader,
}

impl Viewer {
    /// For the window of a game on this computer: the engine's numbers.
    pub fn local(me: PlayerId, arts: Arts) -> Self {
        Self { me, numbers: None, arts, book: None, reader: Reader::default() }
    }

    /// For a player of a game over the internet. `arts` are the printings of all cards of the game.
    pub fn online(me: PlayerId, arts: Arts) -> Self {
        Self { me, numbers: Some(Numbers::default()), arts, book: None, reader: Reader::default() }
    }

    /// For those who watch without playing ([`super::NOBODY`]): their own numbers, and nothing that is hidden from
    /// anybody.
    pub fn outsider(arts: Arts) -> Self {
        Self::online(super::NOBODY, arts)
    }

    /// The same, and it keeps this player's log in `book`.
    pub fn reading(mut self, book: Arc<Book>) -> Self {
        self.book = Some(book);
        self
    }

    /// The game was played again up to an answer that was taken back: what was told up to `len` entries of its log
    /// stands, nothing after it is told again, and `note` says what happened.
    pub fn played_again(&mut self, len: usize, note: Value) {
        self.reader.read_from(len);
        if let Some(book) = &self.book {
            book.add_all(vec![note]);
        }
    }

    /// Looks at the game, so that the numbers follow what this player can follow. Needs to be called often.
    /// Returns the entries of the log that this player was told now.
    pub fn observe(&mut self, game: &Game) -> Vec<Value> {
        let me = self.me;
        if let Some(n) = &mut self.numbers {
            n.observe(game, me);
        }
        if let Some(book) = &self.book
            && self.reader.pending(game)
        {
            let eyes = Eyes::with(game, me, self.numbers.as_ref(), &self.arts);
            let new = self.reader.read(&eyes);
            book.add_all(new.clone());
            return new;
        }
        Vec::new()
    }

    /// How many entries of the log this player was told.
    fn log_len(&self) -> usize {
        self.book.as_ref().map_or(0, |b| b.len())
    }

    fn eyes<'a>(&'a self, game: &'a Game, me: PlayerId) -> Eyes<'a> {
        Eyes::with(game, me, self.numbers.as_ref(), &self.arts)
    }

    /// The number of a card in a message.
    pub fn num(&self, id: CardId) -> u32 {
        self.numbers.as_ref().map_or(id.0, |n| n.of(id))
    }

    /// The card that a number from this player names, if there is one.
    pub fn card(&self, number: u32, game: &Game) -> Option<CardId> {
        match &self.numbers {
            None => (usize::try_from(number).is_ok_and(|n| n < game.cards.len())).then_some(CardId(number)),
            Some(n) => n.card(number),
        }
    }

    pub fn board(&self, game: &Game, priority: Option<PlayerId>) -> Value {
        let mut board = super::board_in(&self.eyes(game, self.me), priority);
        board["log_len"] = self.log_len().into();
        board
    }

    pub fn ask(&self, game: &Game, d: &Decision, refusal: Option<String>) -> Value {
        let mut ask = super::ask_in(&self.eyes(game, d.player), d, refusal);
        ask["board"]["log_len"] = self.log_len().into();
        ask
    }

    pub fn target(&self, game: &Game, t: rf_engine::state::Target) -> Value {
        self.eyes(game, self.me).target(t)
    }

    pub fn trying(&self, game: &Game, picked: &rf_engine::decide::Choice, aims: &[rf_engine::decide::Choice]) -> Value {
        super::trying_in(&self.eyes(game, self.me), picked, aims)
    }

    pub fn preview(&self, game: &Game, copy: &Game, picked: &rf_engine::decide::Choice) -> Value {
        super::preview_in(&self.eyes(game, self.me), &self.eyes(copy, self.me), picked)
    }
}
