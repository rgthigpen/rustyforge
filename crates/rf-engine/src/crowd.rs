//! A crowd of cards that move together, such as thousands of tokens made at once.
//!
//! Each card that moves is judged against every card that could replace or stop its move. Most cards can't: they have
//! no replacement effects, no counters and nothing else that minds a move. While a crowd moves, the cards that could
//! (or change what enters, see [`Game::rules_as_it_arrives`]) are found once and kept on a short list, and each card of the crowd is judged against that list only. Each is still
//! judged by itself, so what depends on how many have entered already comes out right for every one of them.
//!
//! Only cards that could change are looked at again: those made since the list was made, and those that have moved,
//! which [`Game::moved_in_crowd`] adds. Whatever can change other cards throws the list away, and it is made again when
//! it is next needed: the layers worked out again ([`Game::refresh`]), or an effect that replaced something.

use std::cell::RefCell;

use crate::state::{Card, CardId, Game};

#[derive(Default)]
pub(crate) struct Shortlist(RefCell<Option<Option<Short>>>);

struct Short {
    /// The cards that could have something to do with a move, in order.
    ids: Vec<CardId>,
    /// How many cards the game had then; those made since are all looked at.
    upto: usize,
}

impl Clone for Shortlist {
    /// The copy of a game is not in the middle of a move.
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Shortlist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shortlist")
    }
}

/// Whether a card has nothing that could replace, stop or mind a move or anything else, and no static ability that
/// could change what enters.
pub(crate) fn plain(c: &Card) -> bool {
    c.rules.replacements.is_empty()
        && c.rules.statics.is_empty()
        && c.counters.is_empty()
        && !c.unearthed
        && c.rules.madness.is_none()
        && !c.rules.shields()
}

/// What a crowd that started to move found before; given back by [`Game::crowd_starts`].
pub(crate) struct Outer(Option<Option<Short>>);

impl Game {
    /// A crowd starts to move: from now on the short list is used.
    pub(crate) fn crowd_starts(&self) -> Outer {
        Outer(self.shortlist.0.replace(Some(None)))
    }

    /// The crowd has moved. One that was moving around it makes its list again, as anything can have happened.
    pub(crate) fn crowd_ends(&self, outer: Outer) {
        *self.shortlist.0.borrow_mut() = outer.0.map(|_| None);
    }

    /// Something that can change other cards happened: the list is made again.
    pub(crate) fn shaken(&self) {
        if let Some(short) = &mut *self.shortlist.0.borrow_mut() {
            *short = None;
        }
    }

    /// A card of the crowd has moved: what it is now can matter to the others.
    pub(crate) fn moved_in_crowd(&self, id: CardId) {
        if let Some(Some(short)) = &mut *self.shortlist.0.borrow_mut()
            && !plain(self.card(id))
            && let Err(at) = short.ids.binary_search(&id)
        {
            short.ids.insert(at, id);
        }
    }

    /// The cards that could have something to do with a move, with these too, in order; `None` if no crowd moves and
    /// every card has to be looked at.
    pub(crate) fn could_matter(&self, also: &[CardId]) -> Option<Vec<CardId>> {
        let mut list = self.shortlist.0.borrow_mut();
        let short = list.as_mut()?.get_or_insert_with(|| {
            let ids = self.cards.iter().enumerate().filter(|(_, c)| !plain(c)).map(|(i, _)| CardId(i as u32));
            Short { ids: ids.collect(), upto: self.cards.len() }
        });
        let made = (short.upto..self.cards.len()).map(|i| CardId(i as u32));
        let mut out: Vec<CardId> = short.ids.iter().copied().chain(made).chain(also.iter().copied()).collect();
        out.sort_unstable();
        out.dedup();
        Some(out)
    }
}
