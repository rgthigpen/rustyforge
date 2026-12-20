//! Chance from the system's secure source. Games over the internet draw all their chance here, so that nobody can work
//! out what the cards will be from what they have seen; Java's generator keeps 48 bits, which a few hands give away.

use forge_engine::rng::JavaRandom;

pub fn fill(buf: &mut [u8]) {
    getrandom::fill(buf).expect("the system has no secure random source");
}

/// A fresh key for the chance of one game.
pub fn key() -> [u8; 32] {
    let mut key = [0u8; 32];
    fill(&mut key);
    key
}

/// A seed for something that needs one, such as a computer player.
pub fn seed() -> i64 {
    let mut raw = [0u8; 8];
    fill(&mut raw);
    i64::from_le_bytes(raw)
}

/// A generator for one game, with its own fresh key.
pub fn rng() -> JavaRandom {
    JavaRandom::secure(key())
}

/// A number in `0..bound`, every one as likely as the others.
pub fn below(bound: usize) -> usize {
    assert!(bound > 0, "bound must be positive");
    let bound = bound as u64;
    // what is left over when 2^64 is cut into whole rounds of `bound` is thrown away
    let most = u64::MAX - (u64::MAX % bound);
    loop {
        let mut raw = [0u8; 8];
        fill(&mut raw);
        let n = u64::from_le_bytes(raw);
        if n < most {
            return (n % bound) as usize;
        }
    }
}

/// Puts a list in an order that nobody can know.
pub fn shuffle<T>(list: &mut [T]) {
    for i in (2..=list.len()).rev() {
        list.swap(i - 1, below(i));
    }
}
