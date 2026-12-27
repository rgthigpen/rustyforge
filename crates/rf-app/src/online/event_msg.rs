//! What the host and a person say to each other about a draft or sealed event with friends (`event.rs`), inside
//! `ToHost::Event` and `ToClient::Event`. Cards travel as printings: the app that receives them makes what its own
//! screen wants of them (`event_client.rs`).
//!
//! A person is sent only what is theirs or public: the pack in front of them, their picks or pool and their deck, how
//! many packs wait at each seat, who is ready, away, left or a computer, the results, and in a Commander draft the
//! commanders from the first round on. No seed is ever sent.

use serde::{Deserialize, Serialize};

use crate::limited::commander::Lead;
use crate::limited::packs::Card;
use crate::limited::pods::PodRound;
use crate::limited::rounds::Round;

/// The most cards of one deck that a message may name, and the longest name of a card or a deck.
pub const MOST_STACK: usize = 250;
pub const MOST_CARD_NAME: usize = 141;
pub const MOST_DECK_NAME: usize = 60;

/// The same printing, so many times.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    pub n: u16,
    pub name: String,
    pub set: Option<String>,
    pub number: Option<String>,
}

/// A deck as its builder sends it: what is left of the pool is its sideboard.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckSent {
    pub name: String,
    pub main: Vec<Stack>,
    pub commanders: Vec<Stack>,
}

/// From a person to the host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "a", rename_all = "snake_case")]
pub enum Act {
    /// Takes the card at `index` of the pack in front. `pick` is how many cards the person had when they saw it: a
    /// pick that comes after the time ran out, or comes twice, is not taken from the next pack.
    Pick {
        pick: u32,
        index: u32,
    },
    /// The crown of a card is clicked while the draft goes on.
    Lead {
        pick: u32,
        name: String,
    },
    /// The deck as it is now. With `ready`, the person says that they are ready with it.
    Deck {
        deck: DeckSent,
        ready: bool,
    },
    /// Ready with the deck that the host has.
    Ready,
    NotReady,
    /// The deck is opened to be changed: the person is not ready until they say so again.
    Open,
    /// The deck for the next game of the person's own match, between two of its games. It is for that match only: the
    /// event's own deck stays. The person is ready for the next game.
    Sideboard {
        deck: DeckSent,
    },
}

/// Where the event is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[default]
    Draft,
    /// Decks are built before the first round.
    Build,
    /// A round is played, or the next one waits for everybody.
    Rounds,
    Over,
}

/// A seat of the event's table, as everybody may know it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    pub computer: bool,
    pub ready: bool,
    pub away: bool,
    pub left: bool,
    /// Packs that wait in front of them (while the draft goes on).
    pub packs: u32,
}

/// The draft as the person it is sent to sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drafting {
    pub round: u32,
    pub rounds: u32,
    /// Packs go to the seat with the next higher number.
    pub upward: bool,
    pub pick_number: u32,
    pub total: u32,
    pub keeps_pack: bool,
    /// The pack in front of them; empty while they wait.
    pub pack: Vec<Card>,
    pub waiting_for: Option<u32>,
}

/// A match or a table that is played now, and can be watched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Live {
    /// The match's number in the room (`ToHost::Spectate`).
    pub id: u32,
    /// The seats of the event that play it.
    pub seats: Vec<u32>,
    /// Games won, in the order of `seats`.
    pub wins: Vec<u32>,
}

/// The rounds as far as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rounds {
    pub rounds: Vec<Round>,
    pub pods: Vec<PodRound>,
    /// The commander or two of every seat (Commander drafts, from the first round on).
    pub commanders: Vec<Vec<Card>>,
    pub live: Vec<Live>,
}

/// The event as one person may see it. Sent whole whenever something of it changes for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Which event of the room this is.
    pub serial: u32,
    /// The number of the last message of this person that the host has handled, and why it was refused if it was.
    pub ack: u32,
    pub refused: Option<String>,
    pub stage: Stage,
    /// A draft, or a sealed pool.
    pub draft: bool,
    /// A Commander draft.
    pub commander: bool,
    pub name: String,
    pub land_set: Option<String>,
    pub you: u32,
    /// Whether the person sent to is the host.
    pub host: bool,
    pub people: Vec<Member>,
    /// Seconds left for the pick in front of them, if there is a limit.
    pub time_left: Option<u64>,
    pub drafting: Option<Drafting>,
    /// Their picks, or their sealed pool.
    pub pool: Vec<Card>,
    pub lead: Lead,
    /// Their deck as the host has it: main and commanders.
    pub deck: Vec<Card>,
    pub deck_commanders: Vec<Card>,
    pub deck_name: String,
    /// The main deck as it is played now, if it was changed between games of the match; else empty.
    pub swapped: Vec<Card>,
    pub table: Rounds,
}
