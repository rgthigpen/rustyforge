//! `java.util.Random`, so that a seed gives the same shuffles here and in Forge.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};

use chacha20::ChaCha12Rng;
use rand_core::{Rng, SeedableRng};

use crate::state::Game;

/// Java's generator, or (see [`JavaRandom::secure`]) a ChaCha one with the same methods.
#[derive(Clone)]
pub struct JavaRandom {
    seed: Cell<u64>,
    /// Only there for a secure generator, so that the Java kind stays small and cheap to clone.
    secure: Option<Box<RefCell<Chacha>>>,
}

/// The cipher does not clone, so a copy is made from the key and goes to the same word.
struct Chacha {
    key: [u8; 32],
    rng: ChaCha12Rng,
}

impl Clone for Chacha {
    fn clone(&self) -> Self {
        let mut rng = ChaCha12Rng::from_seed(self.key);
        rng.set_word_pos(self.rng.get_word_pos());
        Self { key: self.key, rng }
    }
}

/// Never shows the key or where it is at.
impl fmt::Debug for JavaRandom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.secure {
            Some(_) => f.write_str("JavaRandom::Secure(..)"),
            None => write!(f, "JavaRandom({})", self.seed.get()),
        }
    }
}

const MASK: u64 = (1 << 48) - 1;

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self { seed: Cell::new((seed.cast_unsigned() ^ 0x5DEE_CE66D) & MASK), secure: None }
    }

    /// A generator that nobody can work out from a part of what it gave: ChaCha with 12 rounds, keyed with `key`
    /// (which must come from the system, and be kept secret). Same methods as the Java kind; a clone goes on from
    /// the same place, on its own.
    pub fn secure(key: [u8; 32]) -> Self {
        Self {
            seed: Cell::new(0),
            secure: Some(Box::new(RefCell::new(Chacha { key, rng: ChaCha12Rng::from_seed(key) }))),
        }
    }

    /// Where the generator is at, which changes whenever it gives something: to tell whether anything was left to chance
    /// in between. Nothing to go on from: not the 48 bits, nor the key.
    pub fn place(&self) -> u128 {
        match &self.secure {
            Some(c) => c.borrow().rng.get_word_pos(),
            None => u128::from(self.seed.get()),
        }
    }

    pub fn is_secure(&self) -> bool {
        self.secure.is_some()
    }

    /// The 48 bits it is at, to go on from the same place later with [`JavaRandom::from_state`]. A secure generator
    /// has none (48 bits would be a weak one, and the key must not be written down by accident): `None`.
    pub fn try_state(&self) -> Option<u64> {
        self.secure.is_none().then(|| self.seed.get())
    }

    /// [`JavaRandom::try_state`] for the Java kind. Panics for a secure generator rather than hand out weak numbers.
    pub fn state(&self) -> u64 {
        self.try_state().expect("a secure generator has no 48-bit state to save")
    }

    pub fn from_state(state: u64) -> Self {
        Self { seed: Cell::new(state & MASK), secure: None }
    }

    fn next(&self, bits: u32) -> i32 {
        if let Some(chacha) = &self.secure {
            // the top `bits` of 32 fresh ones
            return (chacha.borrow_mut().rng.next_u32() >> (32 - bits)).cast_signed();
        }
        let seed = self.seed.get().wrapping_mul(0x5DEE_CE66D).wrapping_add(0xB) & MASK;
        self.seed.set(seed);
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

    fn secure(n: u8) -> JavaRandom {
        JavaRandom::secure([n; 32])
    }

    #[test]
    fn a_secure_one_repeats_with_its_key_and_differs_with_another() {
        let draw = |r: &JavaRandom| (0..32).map(|_| r.below(1000)).collect::<Vec<_>>();
        assert_eq!(draw(&secure(1)), draw(&secure(1)));
        assert_ne!(draw(&secure(1)), draw(&secure(2)));
        assert_ne!(draw(&secure(1)), draw(&JavaRandom::new(1)));
    }

    #[test]
    fn a_clone_of_a_secure_one_goes_on_on_its_own() {
        let a = secure(3);
        a.below(10);
        let b = a.clone();
        let x: Vec<_> = (0..20).map(|_| a.below(1 << 20)).collect();
        let y: Vec<_> = (0..20).map(|_| b.below(1 << 20)).collect();
        assert_eq!(x, y);
        // using one does not move the other
        let c = a.clone();
        let d = c.clone();
        for _ in 0..50 {
            a.next(31);
        }
        assert_eq!(c.below(1 << 30), d.below(1 << 30));
    }

    #[test]
    fn a_secure_one_has_no_state_and_shows_no_key() {
        let r = secure(7);
        assert!(r.is_secure());
        assert_eq!(r.try_state(), None);
        assert_eq!(JavaRandom::new(5).try_state(), Some(JavaRandom::new(5).state()));
        let shown = format!("{r:?}");
        assert!(!shown.contains('7') && shown.contains("Secure"), "{shown}");
    }

    #[test]
    #[should_panic(expected = "no 48-bit state")]
    fn saving_a_secure_one_as_48_bits_panics() {
        secure(1).state();
    }

    #[test]
    fn a_secure_one_is_uniform_for_several_bounds() {
        let r = secure(9);
        for bound in [2usize, 3, 6, 7, 10, 20, 60, 100] {
            let n = 20_000 * bound;
            let mut seen = vec![0usize; bound];
            for _ in 0..n {
                seen[r.below(bound)] += 1;
            }
            let expect = n as f64 / bound as f64;
            for (i, c) in seen.iter().enumerate() {
                let off = (*c as f64 - expect).abs() / expect;
                assert!(off < 0.05, "bound {bound}: {i} came {c} times, not near {expect}");
            }
        }
    }

    #[test]
    fn a_secure_shuffle_gives_every_card_every_place() {
        let r = secure(11);
        let mut at = [[0u32; 5]; 5];
        for _ in 0..10_000 {
            let mut list: [usize; 5] = [0, 1, 2, 3, 4];
            r.shuffle(&mut list);
            for (place, card) in list.iter().enumerate() {
                at[*card][place] += 1;
            }
        }
        for row in at {
            for c in row {
                assert!((1700..2300).contains(&c), "{at:?}");
            }
        }
    }

    #[test]
    fn a_secure_one_gives_floats_and_flips() {
        let r = secure(13);
        let mut heads = 0;
        for _ in 0..10_000 {
            let (f, d) = (r.float(), r.double());
            assert!((0.0..1.0).contains(&f) && (0.0..1.0).contains(&d));
            heads += usize::from(r.flip());
        }
        assert!((4500..5500).contains(&heads));
    }
}
