//! Permanents that are the same for a decision: see [`forge_engine::kinds`].

use std::hash::Hash;

use forge_engine::state::{CardId, Game};

/// See [`forge_engine::kinds::kinds`].
pub fn kinds<X: Eq + Hash + Clone>(g: &Game, ids: &[CardId], extra: impl Fn(CardId) -> X) -> Vec<Vec<CardId>> {
    let _t = crate::prof::span("  group::kinds");
    forge_engine::kinds::kinds(g, ids, extra)
}
