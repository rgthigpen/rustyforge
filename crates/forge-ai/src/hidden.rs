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
//! Not done: cards that were revealed to the player stay hidden here as well (the engine does not note who has seen
//! what), which only makes the player less sure than they should be.

use forge_engine::rng::JavaRandom;
use forge_engine::rules::Zone;
use forge_engine::state::{CardId, Game, PlayerId};

pub fn hide(copy: &mut Game, me: PlayerId, seed: i64) {
    let rng = JavaRandom::new(seed);
    for p in copy.player_ids().collect::<Vec<_>>() {
        if p == me {
            let mut library = copy.player(p).library.clone();
            library.sort_unstable();
            rng.shuffle(&mut library);
            copy.player_mut(p).library = library;
            continue;
        }
        let hand = copy.player(p).hand.len();
        let mut pool: Vec<CardId> = copy.player(p).hand.iter().chain(&copy.player(p).library).copied().collect();
        pool.sort_unstable();
        rng.shuffle(&mut pool);
        let library = pool.split_off(hand.min(pool.len()));
        for id in &pool {
            copy.card_mut(*id).zone = Zone::Hand;
        }
        for id in &library {
            copy.card_mut(*id).zone = Zone::Library;
        }
        let player = copy.player_mut(p);
        (player.hand, player.library) = (pool, library);
    }
}
