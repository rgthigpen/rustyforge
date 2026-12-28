//! What a server's table says of a tournament: constructed decks that people bring, rounds of matches, standings.
//! Decks, sideboarding and watching go by the messages of an ordinary room (`proto.rs`); what the organiser does goes
//! by `Manage`. Everything here is public to everybody in the room, but for `you`, `host`, `can_go_on` and `more_turns`.

use serde::{Deserialize, Serialize};

/// Most players of a tournament.
pub const MOST_PLAYERS: usize = 32;
/// The rounds that can be chosen; 0 is by the number of players (`tour::rounds_for`).
pub const ROUNDS: [u32; 6] = [0, 3, 4, 5, 6, 7];
/// The minutes a round can have; 0 is no limit.
pub const MINUTES: [u32; 3] = [0, 50, 60];
/// When a round's time is over, a game goes on for this many turns after the one that is played.
pub const MORE_TURNS: u32 = 5;

/// The tournament that is wanted (`desk::OpenTable::tournament`): `kind`, `format` and `games` are the table's.
/// `duel` in any format, best of one, three or five; or `commander`, one game a round at tables of three and four.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTour {
    /// One of `ROUNDS`.
    pub rounds: u32,
    /// One of `MINUTES`.
    pub minutes: u32,
    /// Whether who opens it plays; else they only organise, and have no seat.
    pub plays: bool,
}

/// What the room's view says of it, from the lobby on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourRoom {
    /// As it was chosen; 0 is by the number of players.
    pub rounds: u32,
    /// How many it will be with the players who sit now, or is.
    pub rounds_now: u32,
    pub minutes: u32,
    pub started: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TourStage {
    #[default]
    Rounds,
    Over,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub away: bool,
    /// For how many seconds they had been away when this was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away_for: Option<u64>,
    /// Whether the person this is sent to may take them out now (`Manage::RemoveFromEvent` for the host,
    /// `ToHost::RemoveAway` at the same match).
    pub removable: bool,
    /// Out of the tournament for good: left or removed. They stay in the standings.
    pub left: bool,
    /// Commander: the names of their one or two commanders, public from the first round on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commanders: Vec<String>,
}

/// One table of a round, or a bye (one seat, `done`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourTable {
    /// The match's number in the room (`ToHost::Spectate`), while it is played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
    /// Players, by their number in `people`.
    pub seats: Vec<u32>,
    /// Games won, in the order of `seats`.
    pub wins: Vec<u32>,
    /// Commander: the points of this table, once it is done.
    pub points: Vec<u32>,
    pub done: bool,
}

/// A line of the standings, the best first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub player: u32,
    pub points: u32,
    pub won: u32,
    pub lost: u32,
    pub drawn: u32,
}

/// The tournament once it has begun. Sent whole whenever something of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourState {
    /// Which tournament of the room this is.
    pub serial: u32,
    pub stage: TourStage,
    /// `duel` or `commander`.
    pub kind: String,
    pub format: String,
    pub games: u32,
    /// How many rounds there are.
    pub total: u32,
    /// The number in `people` of the person this is sent to; none for an organiser who does not play.
    pub you: Option<u32>,
    /// Whether they are the host, who starts the rounds.
    pub host: bool,
    pub people: Vec<Player>,
    /// The rounds so far, each with its tables in order (table 1 first, a bye last).
    pub rounds: Vec<Vec<TourTable>>,
    pub standings: Vec<Place>,
    /// Seconds left of the round when this was sent; none without a limit or when no round is played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_left: Option<u64>,
    /// The round's time is over, and some of its games still go on.
    pub time_over: bool,
    /// The turns that the game of this person has left after the one that is played, once the time is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_turns: Option<u32>,
    /// Every match of the round is over and there is another round: the host can start it (`Manage::NextRound`).
    pub can_go_on: bool,
}
