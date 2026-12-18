//! What a player may not know, taken out of a copy of the game before it plays ahead in it.
//!
//! Java: `HiddenInfoShuffler`. A copy holds every card where it really is, so a player who plays ahead in it would
//! see the order of the libraries and what is in the other hands. So, in the copy only:
//!
//! - the player's own library is shuffled: they know what is in it, not in which order;
//! - for every other player, hand and library are put together, shuffled, and dealt out again, the hand getting as
//!   many cards as it had. The player knows how many cards are in each, nothing more.
//!
//! The cards are put in order of their numbers before they are shuffled and the shuffle follows `seed` alone, so what
//! comes out is the same for every arrangement that the player cannot tell apart. That is the point of it: whatever
//! the copy shows can be worked out from what the player knows.
//!
//! What the player has seen stays where it is: their own cards that they looked at, and cards of the others that
//! were revealed to them or that they looked at, as `Game::known_to` and `Game::knows_card` tell (a shuffle in the
//! game has made those unknown again). Only the cards they do not know are shuffled, among the places that they
//! do not know either.

use forge_engine::rng::JavaRandom;
use forge_engine::rules::Zone;
use forge_engine::state::{CardId, Game, PlayerId};

pub fn hide(copy: &mut Game, me: PlayerId, seed: i64) {
    let rng = JavaRandom::new(seed);
    // cards that a static ability shows, such as "play with the top card revealed"
    let shown = copy.shown_to(me);
    for p in copy.player_ids().collect::<Vec<_>>() {
        let known = |g: &Game, id: &CardId| g.knows_card(me, *id) || shown.contains(id);
        if p == me {
            let library = copy.player(p).library.clone();
            let mut pool: Vec<CardId> = library.iter().copied().filter(|id| !known(copy, id)).collect();
            pool.sort_unstable();
            rng.shuffle(&mut pool);
            let mut pool = pool.into_iter();
            let library: Vec<CardId> =
                library.into_iter().map(|id| if known(copy, &id) { id } else { pool.next().unwrap_or(id) }).collect();
            copy.player_mut(p).library = library;
            continue;
        }
        let (hand, library) = (copy.player(p).hand.clone(), copy.player(p).library.clone());
        let unknown_hand = hand.iter().filter(|id| !known(copy, id)).count();
        let mut pool: Vec<CardId> = hand.iter().chain(&library).copied().filter(|id| !known(copy, id)).collect();
        pool.sort_unstable();
        rng.shuffle(&mut pool);
        let mut for_library = pool.split_off(unknown_hand.min(pool.len())).into_iter();
        let mut for_hand = pool.into_iter();
        let hand: Vec<CardId> =
            hand.into_iter().map(|id| if known(copy, &id) { id } else { for_hand.next().unwrap_or(id) }).collect();
        let library: Vec<CardId> = library
            .into_iter()
            .map(|id| if known(copy, &id) { id } else { for_library.next().unwrap_or(id) })
            .collect();
        for id in &hand {
            copy.card_mut(*id).zone = Zone::Hand;
        }
        for id in &library {
            copy.card_mut(*id).zone = Zone::Library;
        }
        let player = copy.player_mut(p);
        (player.hand, player.library) = (hand, library);
    }
}
