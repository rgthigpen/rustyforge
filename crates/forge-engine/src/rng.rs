//! `java.util.Random`, so that a seed gives the same shuffles here and in Forge.

#[derive(Clone, Debug)]
pub struct JavaRandom(u64);

const MASK: u64 = (1 << 48) - 1;

impl JavaRandom {
    pub fn new(seed: i64) -> Self {
        Self((seed.cast_unsigned() ^ 0x5DEE_CE66D) & MASK)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = self.0.wrapping_mul(0x5DEE_CE66D).wrapping_add(0xB) & MASK;
        // the top `bits` of 48, as a signed 32-bit number
        ((self.0 >> (48 - bits)) as u32).cast_signed()
    }

    /// `nextInt(bound)`: uniform in `0..bound`.
    pub fn below(&mut self, bound: usize) -> usize {
        let bound = i32::try_from(bound).expect("bound fits in an int");
        assert!(bound > 0, "bound must be positive");
        let mut r = self.next(31);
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
            u = self.next(31);
        }
    }

    /// `Collections.shuffle(list, random)`.
    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in (2..=list.len()).rev() {
            list.swap(i - 1, self.below(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_java() {
        // new java.util.Random(42): nextInt(10) five times, then nextInt(16)
        let mut r = JavaRandom::new(42);
        let got: Vec<_> = (0..5).map(|_| r.below(10)).collect();
        assert_eq!(got, [0, 3, 8, 4, 0]);
        // Collections.shuffle([0..10), new Random(42))
        let mut list: Vec<_> = (0..10).collect();
        JavaRandom::new(42).shuffle(&mut list);
        assert_eq!(list, [4, 6, 2, 1, 7, 9, 8, 5, 3, 0]);
    }
}
