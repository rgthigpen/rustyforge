//! The player that asks Claude.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rf_engine::{Agent, Decision, Game, PlayerId};

use super::Access;
use crate::decks::Deck;
use crate::online::table::Table;
use crate::undo::Undo;
use crate::view::Arts;

/// What the seat is connected to.
pub struct Wiring {
    pub access: Arc<Access>,
    pub me: PlayerId,
    /// The decks of the game by seat. Of the others' only what [`Wiring::open`] allows may ever be told.
    pub decks: Vec<(String, Deck)>,
    /// The decklists are public.
    pub open: bool,
    pub table: Arc<Table>,
    pub undo: Arc<Undo>,
    /// The game is to end at once.
    pub stop: Arc<AtomicBool>,
    pub arts: Arts,
    /// The built-in AI, for what Claude is not asked and can't answer.
    pub helper: Box<dyn Agent>,
}

pub struct ClaudeSeat {
    w: Wiring,
}

impl ClaudeSeat {
    pub fn new(w: Wiring) -> Self {
        Self { w }
    }
}

impl Agent for ClaudeSeat {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        self.w.table.observe(game);
        self.w.table.watch(game, Some(self.w.me));
        self.w.helper.decide(game, d)
    }
}
