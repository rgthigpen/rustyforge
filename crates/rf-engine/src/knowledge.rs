//! Which player knows which card in a hidden zone. It changes nothing about how a game is played: the AI uses it to
//! tell what it may act on (`rf-ai`'s `hidden.rs`), and the app to show cards that a player has seen.
//!
//! Each card has one bit for each player (`Card::known`):
//!
//! - everyone knows a card in a public zone, and whoever saw it keeps knowing it when it goes back to a hand or a library;
//! - the owner knows a card in their hand;
//! - a reveal tells everybody, a look tells the player who looked;
//! - shuffling a library makes all its cards unknown again, as nobody knows where they are.

use crate::log::Kind;
use crate::rules::Zone;
use crate::state::{CardId, Game, PlayerId};

/// Everyone.
pub const ALL: u32 = u32::MAX;

fn bit(p: PlayerId) -> u32 {
    1u32.checked_shl(u32::from(p.0)).unwrap_or(0)
}

/// What the players know of a card that goes from one zone to another.
pub(crate) fn after_move(known: u32, from: Zone, to: Zone, owner: PlayerId) -> u32 {
    // those who saw it in a public zone, everybody, keep knowing it
    let before = if matches!(from, Zone::Hand | Zone::Library | Zone::Exile) { known } else { ALL };
    match to {
        Zone::Hand => before | bit(owner),
        Zone::Library => before,
        Zone::AttractionDeck
        | Zone::ContraptionDeck
        | Zone::PlanarDeck
        | Zone::Sideboard
        | Zone::Nowhere
        | Zone::StickerSheets => 0,
        _ => ALL,
    }
}

impl Game {
    /// Whether `p` knows what this card is, wherever it lies.
    pub fn knows_card(&self, p: PlayerId, id: CardId) -> bool {
        let card = self.card(id);
        match card.zone {
            Zone::Hand | Zone::Library | Zone::Exile => {
                card.known & bit(p) != 0 || (card.zone == Zone::Hand && card.owner == p)
            }
            _ => true,
        }
    }

    /// Cards in the hands and libraries of others that `p` knows, hand cards and library cards that they know the
    /// place of. Those of their own hand are not in it.
    pub fn known_to(&self, p: PlayerId) -> Vec<CardId> {
        let mut out = Vec::new();
        for q in self.player_ids() {
            if q != p {
                let (hand, library) = (&self.player(q).hand, &self.player(q).library);
                out.extend(hand.iter().chain(library).copied().filter(|id| self.card(*id).known & bit(p) != 0));
            }
        }
        out
    }

    /// Everyone sees these cards.
    pub(crate) fn reveal_cards(&mut self, ids: &[CardId]) {
        for id in ids {
            self.card_mut(*id).known = ALL;
        }
    }

    /// Everyone is shown these cards of a hand or a library, which the log says. Java: `GameAction.reveal`.
    pub(crate) fn show_everyone(&mut self, p: PlayerId, ids: &[CardId]) {
        for id in ids {
            if matches!(self.card(*id).zone, Zone::Hand | Zone::Library) {
                self.reveal_cards(&[*id]);
                self.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").real(*id));
            }
        }
    }

    /// `p` looks at these cards.
    pub(crate) fn look_at(&mut self, p: PlayerId, ids: &[CardId]) {
        for id in ids {
            self.card_mut(*id).known |= bit(p);
        }
    }

    /// A library was shuffled.
    pub(crate) fn forget_order(&mut self, p: PlayerId) {
        for i in 0..self.player(p).library.len() {
            let id = self.player(p).library[i];
            self.card_mut(id).known = 0;
        }
    }

    /// Only this player knows the card, which lies face down in exile.
    pub(crate) fn only_known_to(&mut self, p: PlayerId, id: CardId) {
        self.card_mut(id).known = bit(p);
    }
}
