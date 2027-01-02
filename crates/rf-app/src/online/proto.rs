//! Every message between a host and the people who joined, one enum for each direction, as JSON.
//!
//! What a client may send is only this: its deck, and between the games of a match the same cards laid out anew, whether
//! it is ready, answers, its settings and stops, that it concedes or leaves, its number for the shuffle, that it wants to
//! watch a match or stop watching, and in a draft or sealed event its picks, deck and readiness there
//! (`event_msg.rs`). Whatever else arrives, or whatever does not read, is ignored and counted; a client that sends
//! too much of it is dropped (`MOST_BAD`). Raise `PROTOCOL` whenever a message changes: it goes into the version that
//! `rf-net` compares when somebody joins, so that two different programs refuse each other.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::deal::Proof;
use super::event_msg;
use super::tour_msg::{TourRoom, TourState};
use crate::seat::Reply;
use crate::setup::{Settings, StopSet};

/// The version of these messages.
pub const PROTOCOL: u32 = 13;

/// A client may send this many messages that are not understood or not allowed; the next one drops it.
pub const MOST_BAD: u32 = 36;
/// The longest text of a deck, in bytes.
pub const MOST_DECK: usize = 64 * 1024;
/// Most cards in a deck, with its sideboard and commanders.
pub const MOST_CARDS: usize = 500;
/// The longest name of a person, in characters.
pub const MOST_NAME: usize = 24;
/// The longest message the host reads at all, in bytes; a deck is the biggest.
pub const MOST_MESSAGE: usize = MOST_DECK + 1024;

/// From a person to the host.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToHost {
    /// The first message of everybody: who they are, if they were here before. With the token that the host gave them
    /// (`Welcome`) they get their seat back on the new connection; any other token is a new arrival.
    Hello {
        token: Option<String>,
        /// On a server's table: the token that who opened it was given. Whoever says it is the table's host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
        /// Sent by a program that comes back by itself after the host was restarted: if the token is not known, it is
        /// told so and not seated as somebody new.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
    },
    /// On a server's table, from its owner: what the host's window does at a table of its own. Answered with
    /// `Managed` and the same `seq`.
    Manage { seq: u32, what: Manage },
    /// On a server's table: take out somebody who has been away long enough (`SeatView::removable`), by the seat in
    /// the `RoomView` that the sender was last sent. They forfeit. Answered with `Managed`, `seq` 0.
    RemoveAway { seat: usize },
    /// The deck for the match, as the text of a `.dck` file. The host reads it, checks it against the game's kind and
    /// format, and answers with `Verdict`. A new one replaces the old and makes the person not ready. Only in the lobby:
    /// during a match it is ignored.
    Deck { text: String },
    /// The deck for the next game of the match, between two games: the cards of the deck that was brought, laid out anew
    /// between main deck and sideboard. If it is legal it is taken, the person is ready and is told `Yours`; else they
    /// are told `Verdict` and the deck stays. Not in a draft or sealed event (`event_msg::Act::Sideboard`).
    Sideboard { text: String },
    /// Whether the person is ready to start. Only a person with a deck that is fine can be.
    Ready { ready: bool },
    /// The answer to a question, with the number of the question (`q` of `Ask`). An answer to any other is dropped.
    Answer { q: u64, reply: Reply },
    /// The person's own settings for the game: how often they are asked, whether an action is tried first.
    Prefs(Prefs),
    /// Turns one stop on or off, for the turns of the player in seat `whose`: the person's own, for them only.
    Stop { whose: usize, step: usize, on: bool },
    /// Asks for the entries of the game's log from number `from` on. The host answers from what it kept for the
    /// person's own seat, a few at a time, and at most so often (`LOG_EVERY` of the room). With `of`, the log of the
    /// match of that number as an outsider reads it, for somebody who watches or watched it; the answer says `of` too.
    Log {
        from: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<u32>,
    },
    /// Asks for the deck of the player in seat `seat` of the game. Answered with `ToClient::List` only at a table whose
    /// decklists are public (`RoomView::open_lists`) while the person's match is played, and at most as often as `Log`.
    List { seat: usize },
    /// The hash of this person's number for the shuffle of deal `deal`, in hex: the answer to `ToClient::Deal`, by itself.
    Seal { deal: u32, seal: String },
    /// The number: the answer to `ToClient::Seals`, by itself.
    Share { deal: u32, share: String },
    /// Gives up the game that is played. The person's seat is lost; the game goes on without them.
    Concede,
    /// Whether somebody who asked may take an answer back (`Undo`).
    Vote { allow: bool },
    /// Leaves the room for good.
    Leave,
    /// Watch the match with this number (`Matches`). Only for somebody whose own match is not running. Answered with
    /// `Spectating`. While watching, `Answer`, `Concede`, `Vote` and `Stop` are ignored and counted.
    Spectate { id: u32 },
    /// Stop watching.
    StopSpectating,
    /// A pick, the deck or readiness in a draft or sealed event. `seq` counts the person's messages of this kind: the
    /// host's next `ToClient::Event` says that it was handled.
    Event { seq: u32, act: event_msg::Act },
}

/// From the host to a person.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToClient {
    /// The first message: the name the host gave the person (made unique, never "You"), the version, the token that
    /// brings them back to their seat (secret between the two), and the name of the host's own player, for the table's
    /// name.
    Welcome { name: String, protocol: u32, token: String, table: String },
    /// How the room is: sent to everybody whenever it changes. Never a deck's name or contents.
    Room(RoomView),
    /// A question, as the window shows it. Its number `q` goes back with the answer.
    Ask { ask: Value },
    /// How the table is while somebody else is asked: the person's own view of the board, who is waited for
    /// (`waiting`), and who is away (`away`, seats). Nothing about the question.
    Watch { watch: Value },
    /// Entries of the game's log, as the person reads them: `from`, `total` and `entries`.
    Log { log: Value },
    /// The deck of the player in seat `seat` of the game, asked for with `ToHost::List` (`builder::list`).
    List { seat: usize, list: Value },
    /// Who is away now, by seat in the game, for somebody who is asked and so is not sent a `Watch`.
    Absent { away: Vec<usize> },
    /// Somebody asks to take an answer back, by name; `None` when the asking is over. Answered with `Vote`.
    Undo { by: Option<String> },
    /// The game is over: `text`, `won`, the final board (`view`) and the score of the match (`match`).
    Over { over: Value },
    /// What the host found of the deck that was sent: fine, or why not, in a few words and then all of them.
    Verdict { ok: bool, short: Option<String>, long: Option<String> },
    /// The person's own decks, as texts of `.dck` files: the one brought to the match and the one of the next game. Sent
    /// to who may sideboard when a game is over and the match goes on, when their `Sideboard` is taken, and when they
    /// come back between two games.
    Yours { brought: String, now: String },
    /// The person is out of the room, and why: one of the `why` words below, or a sentence.
    Gone { why: String },
    /// The matches of a room that plays several: sent with `Room`, whenever it changes.
    Matches { matches: Vec<MatchView> },
    /// The person watches the match `id` (`on`), or does not or no longer (`why`: `over`, `playing` for somebody who
    /// has a match of their own to play, or `stopped`).
    Spectating { id: u32, on: bool, why: Option<String> },
    /// The watched match as an outsider sees it: `id`, `board` (its `me` is null, nothing hidden from anybody is in it),
    /// `waiting`, `away`, and `result` when the game is over. Seats in it are the game's.
    Spectated { spectated: Value },
    /// How many watch the person's match: to its players, when it changes.
    Audience { n: u32 },
    /// A game is about to be dealt: the hash of the host's secret and of all that the game is made from (`deal.rs`), in
    /// hex. Answered with `Seal`.
    Deal { deal: u32, commit: String },
    /// The hashes of everybody's numbers, by seat in the game: nothing for a computer or somebody who left. Answered with
    /// `Share`; the game begins when everybody's is there.
    Seals { deal: u32, seals: Vec<Option<String>> },
    /// The match is over, or the event it was part of: the record of one of its games. `last` after the last one.
    Proof { proof: Box<Proof>, last: bool },
    /// The draft or sealed event, as this person may see it.
    Event { event: Box<event_msg::State> },
    /// The tournament that this table is, once it has begun.
    Tour { tour: Box<TourState> },
    /// What became of a `Manage` or `RemoveAway`: done, or why not in a sentence.
    Managed { seq: u32, error: Option<String> },
}

/// What the owner of a server's table may do to it. Seats are those of the `RoomView`, but where it says otherwise.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Manage {
    /// `duel`, `commander`, ... (`formats::Kind::key`).
    Kind {
        kind: String,
    },
    Format {
        format: String,
    },
    Planechase {
        on: bool,
    },
    Communal {
        on: bool,
    },
    Games {
        games: u32,
    },
    /// The seat waits for somebody.
    Open {
        seat: usize,
    },
    /// The seat stays empty.
    Nobody {
        seat: usize,
    },
    /// A computer sits there, with this AI (`setup::AIS`) and this deck (the text of a `.dck` file) or one made when
    /// the game begins.
    Computer {
        seat: usize,
        ai: String,
        deck: Option<String>,
    },
    /// Takes the person in this seat out, in the lobby only.
    Remove {
        seat: usize,
    },
    Start,
    /// Seconds for a pick of the draft that is about to start (`event::PICK_TIMES`).
    PickTime {
        seconds: u64,
    },
    /// Takes somebody who has been away long enough out of the event, by their seat of the event's table.
    /// (In a tournament: by their number in `TourState::people`.)
    RemoveFromEvent {
        seat: usize,
    },
    /// Starts the next round of a tournament, when every match of this one is over.
    NextRound,
    /// Closes the table for everybody: in the lobby, or a tournament whose host does not play in it.
    Close,
}

/// The words of `Gone`.
pub mod why {
    /// The host closed the table.
    pub const CLOSED: &str = "closed";
    /// The host removed the person from the game.
    pub const REMOVED: &str = "removed";
    /// The person left.
    pub const LEFT: &str = "left";
    /// There is no seat.
    pub const FULL: &str = "full";
    /// The game has begun.
    pub const BEGUN: &str = "begun";
    /// The same person came from another place.
    pub const ELSEWHERE: &str = "elsewhere";
}

/// What a person sets for themselves; the rest of their settings stay on their own computer.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Prefs {
    /// Stops for the person's own turns and for the others', at the start of each game.
    pub stops_yours: StopSet,
    pub stops_theirs: StopSet,
    /// Priority is asked for even when the only thing to do is to tap lands for mana.
    pub mana_stop: bool,
    /// Passing with a spell that could still be cast asks first.
    pub ask_pass: bool,
    /// What an opponent puts on the stack is shown, even when nothing can be done about it.
    pub stack_stop: bool,
    /// Mana is paid by tapping what to pay with, or found by the engine.
    pub pay_by_hand: bool,
    /// What is chosen is tried on a copy of the game, and shown before it is done.
    pub try_first: bool,
    /// The name of the card whose art is the person's picture; each window gets the picture itself.
    pub avatar: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self::of(&Settings::default())
    }
}

impl Prefs {
    pub fn of(s: &Settings) -> Self {
        Self {
            stops_yours: s.stops_yours,
            stops_theirs: s.stops_theirs,
            mana_stop: s.mana_stop,
            ask_pass: s.ask_pass,
            stack_stop: s.stack_stop,
            pay_by_hand: s.pay_by_hand,
            try_first: s.try_first,
            avatar: s.avatar.clone(),
        }
    }

    /// The settings of a person at the table: theirs, with the pause before passing left out.
    pub fn apply(&self, s: &mut Settings) {
        s.stops_yours = self.stops_yours;
        s.stops_theirs = self.stops_theirs;
        s.mana_stop = self.mana_stop;
        s.ask_pass = self.ask_pass;
        s.stack_stop = self.stack_stop;
        s.pay_by_hand = self.pay_by_hand;
        s.try_first = self.try_first;
        s.wait_ms = 0;
    }
}

/// How the room is, for everybody in it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomView {
    /// `duel`, `commander`, ... (`formats::Kind::key`).
    pub kind: String,
    pub format: String,
    /// A game of Planechase.
    #[serde(default)]
    pub planechase: bool,
    /// With Planechase: one planar deck for the table.
    #[serde(default)]
    pub communal: bool,
    /// Everybody may look up every deck: only ever true while Claude sits at the table.
    #[serde(default)]
    pub open_lists: bool,
    /// Games in the match, and how many are played; wins by seat.
    pub games: u32,
    pub played: u32,
    pub wins: Vec<u32>,
    /// `lobby`, `playing`, `between` (after a game, before the next) or `over`.
    pub phase: String,
    pub seats: Vec<SeatView>,
    /// The seat of the person this is sent to.
    pub you: Option<usize>,
    /// Whether that person may sideboard now: only in phase `between`.
    #[serde(default)]
    pub sideboard: bool,
    /// A room that drafts or plays sealed: what is opened, the time for a pick, and whether it has begun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<LimitedRoom>,
    /// A tournament on a server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tour: Option<TourRoom>,
    /// A table of a server: nobody at it can remove anybody during a match, but who has been away too long.
    #[serde(default)]
    pub server: bool,
    /// Whether the person this is sent to owns that table (`ToHost::Manage`).
    #[serde(default)]
    pub yours: bool,
}

/// What the room of a draft or sealed event says of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitedRoom {
    /// `draft` or `sealed`.
    pub kind: String,
    pub name: String,
    /// Packs a person opens.
    pub packs: u32,
    /// Seconds for a pick; 0 for none.
    pub pick_seconds: u64,
    /// The pack as the screen draws it: `id`, `code`, `name`, `art`, `kind`, `own`.
    pub pack: Value,
    pub started: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeatView {
    pub name: String,
    /// `person`, `computer`, `open` (waits for somebody) or `nobody` (stays empty).
    pub who: String,
    pub ready: bool,
    /// Whether the person's deck is fine; nothing of the deck itself.
    pub deck_ok: bool,
    /// They chose a deck that is not legal here (`deck_ok` is false too).
    #[serde(default)]
    pub deck_bad: bool,
    pub away: bool,
    /// The computer's AI (`Default`, `Simple`).
    pub ai: Option<String>,
    /// The card whose art is the seat's picture; empty for none.
    pub avatar: String,
    /// On a server's table: for how many seconds they had been away when this was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away_for: Option<u64>,
    /// On a server's table: whether the person this is sent to may take them out now (`ToHost::RemoveAway`). The
    /// room is sent again when this changes.
    #[serde(default)]
    pub removable: bool,
}

/// One match of a room that plays several, as everybody in the room may know it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct MatchView {
    pub id: u32,
    pub kind: String,
    pub games: u32,
    pub played: u32,
    /// `playing`, `between` or `over`.
    pub phase: String,
    /// The room's seats in the match, their names, and games won.
    pub seats: Vec<usize>,
    pub names: Vec<String>,
    pub wins: Vec<u32>,
}

/// A message from a client that is read, or `None` if it is not one of ours.
pub fn read(bytes: &[u8]) -> Option<ToHost> {
    if bytes.len() > MOST_MESSAGE {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

pub fn write<T: Serialize>(message: &T) -> Vec<u8> {
    serde_json::to_vec(message).unwrap_or_default()
}
