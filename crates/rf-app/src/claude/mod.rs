//! Claude as a computer player. Nothing of it shows without a key that works, and nothing in the app speaks of it
//! otherwise.
//!
//! [`key`] reads the key file and tries the key, [`api`] sends one request and says what went wrong, [`words`] writes what
//! Claude is told and reads what it answers, and [`seat`] is the player: it asks at the decisions that matter and has
//! the built-in AI make all others, and those that Claude can't. [`advice`] is apart from the games: it has Claude look
//! at a deck in the builder.

pub mod advice;
pub mod api;
pub mod key;
pub mod seat;
pub mod words;

use std::sync::Arc;

use api::Talk;

/// The name of this computer player, where `setup::AIS` has the others. It is not one of them, so that nothing takes it
/// that does not know of it: a table of a server refuses it, and a game without [`Access`] gives its seat to the
/// built-in AI.
pub const NAME: &str = "Claude";

/// Asked when the key file names no model.
pub const MODEL: &str = "claude-sonnet-5-6";

/// The way to Claude: what a game needs to have it play.
#[derive(Clone)]
pub struct Access {
    pub talk: Arc<dyn Talk>,
    pub model: String,
    /// The most that one game may cost, in dollars, if there is a limit: all of its seats together.
    pub dollars: Option<f64>,
}

impl std::fmt::Debug for Access {
    /// Without what it talks with, which has the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Access({}, {:?})", self.model, self.dollars)
    }
}
