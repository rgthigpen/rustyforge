//! Typed loader for Forge card scripts.
//!
//! Loading has two steps. [`script`] splits a `.txt` file into faces and raw lines, as
//! Forge's `CardRules.Reader` does. [`compile`] turns those lines into typed abilities,
//! triggers, statics and replacement effects, and reports everything it does not recognise.

mod macros;

pub mod ability;
pub mod compile;
mod corrections;
pub mod cost;
pub mod db;
pub mod editions;
pub mod expr;
pub mod filter;
mod generated;
pub mod keyword;
pub mod mana;
pub mod params;
pub mod script;
pub mod text;
pub mod types;

pub use generated::{ApiType, CoreType, Keyword, ReplacementType, StaticMode, Supertype, TriggerType};
