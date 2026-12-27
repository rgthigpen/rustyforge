//! Which printing each card of a game has: a deck may hold copies of one card with different printings, and each copy
//! keeps its own. The list stays on the computer that plays the game. Nobody is sent it; a player is only sent the
//! printing with the picture of a card that they may see.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use rf_engine::Game;
use rf_engine::state::CardId;

use crate::decks::Deck;

/// The printing of one card: the name it is a printing of, the edition, and the art or collector number.
#[derive(Debug)]
pub struct Art {
    name: String,
    set: String,
    art: String,
}

/// The edition and art of one deck line, if it names one.
type Named<'a> = Option<(&'a str, &'a str)>;

/// By the engine's number of the card, which it keeps for the whole game.
pub type Arts = Arc<Vec<Option<Art>>>;

/// For a game as it was just made of these decks, by seat: of each player's cards of one name, the first gets the
/// first printing that their deck has of it, and so on. Cards made later, and lines that name no printing, have none.
pub fn arts<'a>(game: &Game, decks: impl IntoIterator<Item = &'a Deck>) -> Arts {
    // by player and lower-case name, in the order the engine makes the cards: main deck, sideboard, commanders
    let mut left: HashMap<(usize, String), VecDeque<Named<'_>>> = HashMap::new();
    for (seat, deck) in decks.into_iter().enumerate() {
        for l in deck.main.iter().chain(&deck.extra).chain(&deck.sideboard).chain(&deck.commander) {
            let printing = l.set.as_deref().map(|set| (set, l.art.as_deref().unwrap_or_default()));
            let queue = left.entry((seat, l.name.to_lowercase())).or_default();
            queue.extend(std::iter::repeat_n(printing, l.count));
        }
    }
    let art = |i: usize| {
        let c = game.card(CardId(i as u32));
        if c.token {
            return None;
        }
        let name = &c.whole.name;
        let (set, art) = left.get_mut(&(usize::from(c.owner.0), name.to_lowercase()))?.pop_front()??;
        Some(Art { name: name.clone(), set: set.to_owned(), art: art.to_owned() })
    };
    Arc::new((0..game.cards.len()).map(art).collect())
}

/// The same for cards that are not of decks: each with the edition and art given for it, as a puzzle's file does.
pub fn printed(game: &Game, printings: &[(CardId, String, String)]) -> Arts {
    let mut arts: Vec<Option<Art>> = game.cards.iter().map(|_| None).collect();
    for (id, set, art) in printings {
        let name = game.card(*id).whole.name.clone();
        if let Some(slot) = arts.get_mut(id.0 as usize) {
            *slot = Some(Art { name, set: set.clone(), art: art.clone() });
        }
    }
    Arc::new(arts)
}

/// The picture key `key` of the card with this number, with its printing if it has one. A card that has become a card
/// of another name has none.
pub(super) fn with_printing(arts: &[Option<Art>], id: CardId, name: &str, key: String) -> String {
    match arts.get(id.0 as usize).and_then(Option::as_ref).filter(|a| a.name == name) {
        Some(a) => format!("{key}|{}|{}", a.set, a.art),
        None => key,
    }
}
