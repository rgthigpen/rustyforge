//! `java.util.Random`, so that a seed gives the same shuffles here and in Forge.

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::state::Game;

#[derive(Clone, Debug)]
pub struct JavaRandom(Cell<u64>);

const MASK: u64 = (1 << 48) - 1;

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self(Cell::new((seed.cast_unsigned() ^ 0x5DEE_CE66D) & MASK))
    }

    /// The 48 bits it is at, to go on from the same place later with [`JavaRandom::from_state`].
    pub fn state(&self) -> u64 {
        self.0.get()
    }

    pub fn from_state(state: u64) -> Self {
        Self(Cell::new(state & MASK))
    }

    fn next(&self, bits: u32) -> i32 {
        let seed = self.0.get().wrapping_mul(0x5DEE_CE66D).wrapping_add(0xB) & MASK;
        self.0.set(seed);
        // the top `bits` of 48, as a signed 32-bit number
        ((seed >> (48 - bits)) as u32).cast_signed()
    }

    /// `nextInt(bound)`: uniform in `0..bound`.
    pub fn below(&self, bound: usize) -> usize {
        below(bound, || self.next(31))
    }

    /// `nextBoolean()`.
    pub fn flip(&self) -> bool {
        self.next(1) != 0
    }

    /// `nextFloat()`: `next(24)` divided by 2^24.
    pub fn float(&self) -> f32 {
        self.next(24) as f32 / (1u32 << 24) as f32
    }

    /// `nextDouble()`: 53 random bits.
    pub fn double(&self) -> f64 {
        let high = i64::from(self.next(26)) << 27;
        (high + i64::from(self.next(27))) as f64 / (1u64 << 53) as f64
    }

    /// `Collections.shuffle(list, random)`.
    pub fn shuffle<T>(&self, list: &mut [T]) {
        for i in (2..=list.len()).rev() {
            list.swap(i - 1, self.below(i));
        }
    }
}

fn below(bound: usize, mut next: impl FnMut() -> i32) -> usize {
    let bound = i32::try_from(bound).expect("bound fits in an int");
    assert!(bound > 0, "bound must be positive");
    let mut r = next();
    let m = bound - 1;
    if bound & m == 0 {
        return ((i64::from(bound) * i64::from(r)) >> 31) as usize;
    }
    let mut u = r;
    loop {
        r = u % bound;
        if u.wrapping_sub(r).wrapping_add(m) >= 0 {
            return r as usize;
        }
        u = next();
    }
}

/// Random numbers that a recorded game had, each with the class of Forge that asked for it. They are
/// used up before the game's own.
#[derive(Clone, Debug, Default)]
pub struct Given(Arc<Mutex<VecDeque<(String, i32)>>>);

impl Given {
    /// Replaces what is left with these 32-bit numbers.
    pub fn set(&self, numbers: impl IntoIterator<Item = (String, i32)>) {
        *self.0.lock().expect("nothing panics while it is locked") = numbers.into_iter().collect();
    }

    fn take(&self, by: &str) -> Option<i32> {
        let mut left = self.0.lock().expect("nothing panics while it is locked");
        let at = left.iter().position(|(class, _)| class == by)?;
        left.remove(at).map(|(_, n)| n)
    }
}

/// The order in which a Java `HashSet<String>` goes through these, which were added in this order.
pub(crate) fn hash_set_order(names: &mut [String]) {
    let mut places = 16;
    while names.len() * 4 > places * 3 {
        places *= 2;
    }
    names.sort_by_cached_key(|name| {
        let hash = name.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
        (hash ^ hash >> 16) as usize & (places - 1)
    });
}

/// What Java's effects do at random, in the way they do it. `by` is the class that does.
impl Game {
    /// `MyRandom.getRandom().nextInt(bound)`.
    pub(crate) fn roll(&self, by: &str, bound: usize) -> usize {
        // `next(31)` is the upper part of 32 bits
        below(bound, || self.drawn.take(by).map_or_else(|| self.rng.next(31), |n| (n.cast_unsigned() >> 1) as i32))
    }

    /// `MyRandom.getRandom().nextFloat()`, which is `next(24)` divided by 2^24.
    pub(crate) fn roll_float(&self, by: &str) -> f32 {
        let bits = self.drawn.take(by).map_or_else(|| self.rng.next(24), |n| (n.cast_unsigned() >> 8) as i32);
        bits as f32 / (1u32 << 24) as f32
    }

    /// `Aggregates.random(list)`.
    pub(crate) fn random_one<T: Copy>(&self, by: &str, from: &[T]) -> Option<T> {
        match from {
            [] => None,
            [one] => Some(*one),
            _ => Some(from[self.roll(by, from.len())]),
        }
    }

    /// `Aggregates.random(source, count)`.
    pub(crate) fn random_some<T: Copy>(&self, by: &str, from: &[T], n: usize) -> Vec<T> {
        let mut out: Vec<T> = from.iter().copied().take(n).collect();
        for (i, item) in from.iter().enumerate().skip(n) {
            if let Some(place) = out.get_mut(self.roll(by, i + 1)) {
                *place = *item;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_set_has_its_own_order() {
        let mut lands = ["Plains", "Island", "Swamp", "Mountain", "Forest"].map(str::to_owned);
        hash_set_order(&mut lands);
        // printed by Java
        assert_eq!(lands, ["Mountain", "Swamp", "Forest", "Plains", "Island"]);
    }

    #[test]
    fn matches_java() {
        // new java.util.Random(42): nextInt(10) five times, then nextInt(16)
        let r = JavaRandom::new(42);
        let got: Vec<_> = (0..5).map(|_| r.below(10)).collect();
        assert_eq!(got, [0, 3, 8, 4, 0]);
        // Collections.shuffle([0..10), new Random(42))
        let mut list: Vec<_> = (0..10).collect();
        JavaRandom::new(42).shuffle(&mut list);
        assert_eq!(list, [4, 6, 2, 1, 7, 9, 8, 5, 3, 0]);
    }
}
