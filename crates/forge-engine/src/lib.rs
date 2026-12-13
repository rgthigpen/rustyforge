//! Magic rules engine that runs Forge card scripts.

pub mod agents;
pub mod at_end;
mod attach;
mod cast;
mod chars;
mod combat;
mod continuous;
pub mod damage;
pub mod decide;
pub mod effects;
mod events;
mod keywords;
pub mod lasting;
pub mod layers;
pub mod library;
pub mod lower;
mod pay;
pub mod protection;
pub mod replace;
pub mod rng;
pub mod rules;
pub mod state;
pub mod statics;
pub mod triggers;
mod turn;
mod ward;

pub use decide::{Agent, Choice, Decision, ManaSource, Question};
pub use library::Library;
pub use state::{Game, PlayerId};
pub use turn::{Outcome, Stop};
