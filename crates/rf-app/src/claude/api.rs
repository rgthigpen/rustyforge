//! One request to the Messages API, and what can go wrong with it.

use std::time::Duration;

use serde_json::Value;

/// Sends a request to Claude. The real one goes to Anthropic; the tests have a stand-in.
pub trait Talk: Send + Sync {
    /// `body` is that of `POST /v1/messages`. Returns the message that came back, whatever its `stop_reason` is. Takes no
    /// longer than `most`, and tries once: trying again is up to who asks.
    fn send(&self, body: &Value, most: Duration) -> Result<Value, Trouble>;
}

/// Why no answer came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The key is not taken (401, 403).
    Key,
    /// There is no credit, or a limit of the account is reached (402, and the spend limits among 400 and 429). Trying
    /// again does not help.
    Credit,
    /// Too many requests, or too much going on there (429, 5xx), and how long to wait if it said so.
    Busy(Option<Duration>),
    /// There is no connection.
    Offline,
    /// No answer in time.
    Late,
    /// The request is not as it has to be (400 and the like), in the words of the API. Never has the key in it.
    Bad(String),
}

impl Trouble {
    /// Whether the same request may work a little later.
    pub fn passes(&self) -> bool {
        matches!(self, Self::Busy(_) | Self::Offline | Self::Late)
    }

    /// For the player at the table, in a few words.
    pub fn text(&self) -> &'static str {
        match self {
            Self::Key => "The key for Claude was refused.",
            Self::Credit => "There is no credit left for Claude.",
            Self::Busy(_) => "Claude is busy.",
            Self::Offline => "Claude can't be reached.",
            Self::Late => "Claude took too long.",
            Self::Bad(_) => "Claude didn't understand the question.",
        }
    }
}
