//! Magic rules engine that runs Forge card scripts.

pub mod agents;
pub mod at_end;
mod attach;
mod attack_costs;
mod cast;
mod chars;
mod combat;
mod continuous;
pub mod damage;
pub mod decide;
pub mod designations;
pub mod effects;
mod events;
mod faces;
mod keywords;
pub mod lasting;
pub mod layers;
pub mod library;
pub mod lower;
pub mod mechanics;
mod pay;
mod poison;
pub mod protection;
pub mod replace;
pub mod rng;
pub mod rules;
pub mod state;
pub mod statics;
pub mod triggers;
mod turn;
mod ward;
mod ways;

pub use decide::{Agent, Choice, Decision, ManaSource, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
