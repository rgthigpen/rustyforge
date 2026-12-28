//! What is said at a server's desk, where who has the password opens a table. One question, one answer, as JSON.

use serde::{Deserialize, Serialize};

use super::tour_msg::OpenTour;

/// The longest message that the server reads at its desk.
pub const MOST_ASK: usize = 4 * 1024;

/// The table that is wanted.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenTable {
    /// `duel`, `commander`, ... (`formats::Kind::key`); of no matter for a draft or sealed event.
    pub kind: String,
    /// `Any` or one of Forge's formats.
    pub format: String,
    /// One, three or five.
    pub games: u32,
    #[serde(default)]
    pub planechase: bool,
    #[serde(default)]
    pub communal: bool,
    /// For a draft or sealed event.
    #[serde(default)]
    pub event: Option<OpenEvent>,
    /// For a tournament; not together with `event`.
    #[serde(default)]
    pub tournament: Option<OpenTour>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenEvent {
    /// A draft; else sealed.
    pub draft: bool,
    /// As `Limited::product` knows it, such as `set:KHM`. A cube must be one that comes with the cards.
    pub product: String,
    /// A mix instead: a set's code for each pack, or none for one picked by chance.
    #[serde(default)]
    pub packs: Option<Vec<Option<String>>>,
    /// Seats of the table.
    pub pod: usize,
    #[serde(default)]
    pub pick_seconds: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Ask {
    Open(OpenTable),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Says {
    /// The table's code, and the secret that makes whoever says it the table's host (`ToHost::Hello`).
    Opened {
        code: String,
        owner: String,
    },
    No {
        why: String,
    },
}
