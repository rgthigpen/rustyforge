//! Magic rules engine that runs Forge card scripts.

pub mod agents;
mod attack_costs;
mod cast;
mod chars;
mod combat;
pub mod decide;
pub mod designations;
pub mod effects;
mod events;
pub mod library;
pub mod lower;
pub mod mechanics;
mod pay;
mod poison;
pub mod rng;
pub mod rules;
pub mod state;
mod turn;

pub use decide::{Agent, Choice, Decision, ManaSource, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
