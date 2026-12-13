//! Magic rules engine that runs Forge card scripts.

pub mod agents;
pub mod at_end;
mod attach;
mod cast;
mod chars;
mod combat;
mod continuous;
mod cost;
pub mod decide;
pub mod effects;
mod events;
mod keywords;
pub mod layers;
pub mod library;
pub mod lower;
pub mod mana;
mod pay;
pub mod protection;
pub mod rng;
pub mod rules;
pub mod state;
mod turn;
mod ward;

pub use decide::{Agent, Choice, Decision, Payment, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
