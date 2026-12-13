//! Magic rules engine that runs Forge card scripts.

pub mod agents;
mod cast;
mod chars;
mod combat;
pub mod damage;
pub mod decide;
pub mod effects;
mod events;
pub mod lasting;
pub mod library;
pub mod lower;
mod pay;
pub mod replace;
pub mod rng;
pub mod rules;
pub mod state;
pub mod statics;
pub mod triggers;
mod turn;

pub use decide::{Agent, Choice, Decision, ManaSource, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
