//! Magic rules engine that runs Forge card scripts.

pub mod agents;
pub mod amounts;
mod cast;
mod chars;
mod combat;
mod counters;
pub mod decide;
pub mod effects;
mod events;
pub mod filters;
pub mod library;
pub mod lower;
mod pay;
pub mod rng;
pub mod rules;
pub mod state;
pub mod triggers;
mod turn;

pub use decide::{Agent, Choice, Decision, ManaSource, Question, Wanted};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
