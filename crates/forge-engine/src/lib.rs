//! Magic rules engine that runs Forge card scripts.

pub mod agents;
mod cast;
mod chars;
mod combat;
mod cost;
pub mod decide;
pub mod effects;
mod events;
pub mod library;
pub mod lower;
pub mod mana;
mod pay;
pub mod rng;
pub mod rules;
pub mod state;
mod turn;

pub use decide::{Agent, Choice, Decision, Payment, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
