//! Bits of Java that Forge's booster code leans on, so that the same seed gives the same packs: the order in which a
//! `ConcurrentHashMap` (Forge's `ItemPool`) and a `HashMap` go through their keys, `String.hashCode`, and
//! `TextUtil.splitWithParenthesis`.

use std::collections::HashMap;
use std::hash::Hash;

/// `String.hashCode`.
pub fn str_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

/// What `Objects.hash` makes of hashes that are already known.
pub fn combine(parts: &[i32]) -> i32 {
    parts.iter().fold(1i32, |h, p| h.wrapping_mul(31).wrapping_add(*p))
}

/// `Boolean.hashCode`.
pub const fn bool_hash(b: bool) -> i32 {
    if b { 1231 } else { 1237 }
}

/// `ConcurrentHashMap.spread`.
fn spread(h: i32) -> u32 {
    (h ^ (h.cast_unsigned() >> 16).cast_signed()).cast_unsigned() & 0x7fff_ffff
}

/// A `ConcurrentHashMap<K, Integer>` filled with `merge(key, n, sum)`, as far as the order of its entries goes: bucket
/// by bucket, and in a bucket from the first one in. Trees, which Java makes of buckets of 8 or more in tables of 64 or
/// more places, are not followed: they need a hash that is very unlucky.
pub struct Chm<K> {
    /// Entries as they were first added: hash, key, count.
    entries: Vec<(u32, K, u32)>,
    index: HashMap<K, usize>,
    /// For each place, the entries in it in the order Java's list has them.
    table: Vec<Vec<usize>>,
    size_ctl: usize,
}

impl<K: Clone + Eq + Hash> Chm<K> {
    pub fn new() -> Self {
        Self { entries: Vec::new(), index: HashMap::new(), table: Vec::new(), size_ctl: 0 }
    }

    /// `merge(key, amount, Integer::sum)`; `hash` is the key's `hashCode()`.
    pub fn add(&mut self, key: K, hash: i32, amount: u32) {
        if let Some(&i) = self.index.get(&key) {
            self.entries[i].2 += amount;
            return;
        }
        if self.table.is_empty() {
            self.table = vec![Vec::new(); 16];
            self.size_ctl = 12;
        }
        let h = spread(hash);
        let i = self.entries.len();
        self.entries.push((h, key.clone(), amount));
        self.index.insert(key, i);
        let n = self.table.len();
        let place = h as usize & (n - 1);
        self.table[place].push(i);
        // `treeifyBin` only makes the table bigger while it is small
        if self.table[place].len() >= 8 && n < 64 {
            self.presize(n << 1);
        }
        // `addCount`
        while self.entries.len() >= self.size_ctl && self.table.len() < (1 << 30) {
            self.transfer();
        }
    }

    /// `tryPresize`.
    fn presize(&mut self, size: usize) {
        let c = (size + (size >> 1) + 1).next_power_of_two();
        while c > self.size_ctl {
            self.transfer();
        }
    }

    /// `transfer`: twice as many places, each place split into the low one and the high one. A run of nodes at the end
    /// of the list that go the same way stays as it is; those before it are put in front in reverse.
    fn transfer(&mut self) {
        let n = self.table.len();
        let mut next = vec![Vec::new(); n * 2];
        for (place, bin) in self.table.iter().enumerate() {
            let goes_high = |e: usize| self.entries[e].0 as usize & n != 0;
            let mut last_run = 0;
            let mut run_bit = bin.first().is_some_and(|&e| goes_high(e));
            for (k, &e) in bin.iter().enumerate().skip(1) {
                if goes_high(e) != run_bit {
                    run_bit = goes_high(e);
                    last_run = k;
                }
            }
            let (mut lo, mut hi): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
            // the run, in order, then what came before it, each put in front of the rest
            let (before, run) = bin.split_at(last_run);
            if run_bit {
                hi.extend(run)
            } else {
                lo.extend(run)
            }
            for &e in before {
                if goes_high(e) { hi.insert(0, e) } else { lo.insert(0, e) }
            }
            next[place] = lo;
            next[place + n] = hi;
        }
        self.table = next;
        let n2 = self.table.len();
        self.size_ctl = n2 - (n2 >> 2);
    }

    /// Keys and counts in the order Java goes through them.
    pub fn iter(&self) -> impl Iterator<Item = (&K, u32)> {
        self.table.iter().flatten().map(|&i| (&self.entries[i].1, self.entries[i].2))
    }
}

impl<K: Clone + Eq + Hash> Default for Chm<K> {
    fn default() -> Self {
        Self::new()
    }
}

/// The order a `HashMap` or `HashSet` goes through keys that were put in in this order, and have these hash codes: place
/// by place, in a place as they came. The number of places is 16 and doubles when it is three quarters full.
pub fn hash_order(hashes: &[i32]) -> Vec<usize> {
    let mut places = 16;
    while hashes.len() * 4 > places * 3 {
        places *= 2;
    }
    let mut order: Vec<usize> = (0..hashes.len()).collect();
    order.sort_by_key(|&i| {
        let h = hashes[i];
        (h ^ (h.cast_unsigned() >> 16).cast_signed()) as usize & (places - 1)
    });
    order
}

/// The same for strings.
pub fn hash_map_order(keys: &[String]) -> Vec<usize> {
    hash_order(&keys.iter().map(|k| str_hash(k)).collect::<Vec<_>>())
}

/// `TextUtil.splitWithParenthesis(input, delimiter, limit, open, close, true)`: `(` and `)` hide delimiters, empty
/// pieces are left out, and at most `limit` pieces come out, the last one being the rest.
pub fn split_paren(input: &str, delimiter: char, limit: usize) -> Vec<String> {
    split_with(input, delimiter, limit, Some(('(', ')')))
}

/// The same with a different pair, or none (`TextUtil.split`). A pair that is one character, like `"`, is also taken off
/// the ends of the pieces.
pub fn split_with(input: &str, delimiter: char, limit: usize, pair: Option<(char, char)>) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut idx) = (0usize, 0usize, 1usize);
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    for &(at, c) in &chars {
        if let Some((open, close)) = pair {
            if c == close && depth > 0 {
                depth -= 1;
            } else if c == open {
                depth += 1;
            }
        }
        if c == delimiter && depth == 0 && idx < limit {
            if at > start {
                out.push(input[start..at].to_owned());
                idx += 1;
            }
            start = at + c.len_utf8();
        }
    }
    if input.len() > start {
        out.push(input[start..].to_owned());
    }
    match pair {
        Some((open, close)) if open == close => out.iter().map(|s| s.trim_matches(open).to_owned()).collect(),
        _ => out,
    }
}

/// `CardEdition.getSortableCollectorNumber`: numbers as five digits, so that `10` comes after `9`.
pub fn sortable_number(number: &str) -> String {
    let n = if number.is_empty() { "50000" } else { number };
    if let Ok(v) = n.parse::<i32>() {
        return format!("{v:05}");
    }
    let letters: String = n.chars().filter(|c| !c.is_ascii_digit()).collect();
    let digits: String = n.chars().filter(char::is_ascii_digit).collect();
    let v: i64 = digits.parse().unwrap_or(0);
    if v > 0 && n.starts_with(&digits) { format!("{v:05}{letters}") } else { format!("{letters}{v:05}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes() {
        assert_eq!(str_hash("Hello"), 69_609_650);
        assert_eq!(str_hash("a"), 97);
        assert_eq!(str_hash("ab"), 97 * 31 + 98);
    }

    #[test]
    fn sorting_numbers() {
        assert_eq!(sortable_number("9"), "00009");
        assert_eq!(sortable_number("12a"), "00012a");
        assert_eq!(sortable_number("WS6"), "WS00006");
        assert_eq!(sortable_number(""), "50000");
    }

    #[test]
    fn splits_outside_parentheses() {
        assert_eq!(split_paren("10 Common:fromSheet(\"A B\"), 1 Rare", ',', usize::MAX).len(), 2);
        assert_eq!(split_paren("Common BLB", ' ', 2), ["Common", "BLB"]);
        assert_eq!(split_paren("fromSheet(\"A B\") BLB", ' ', 2), ["fromSheet(\"A B\")", "BLB"]);
    }

    #[test]
    fn small_tables_keep_the_order_of_places() {
        let mut m: Chm<u32> = Chm::new();
        for k in 0..40u32 {
            m.add(k, i32::try_from(k).unwrap(), 1);
        }
        // Integer keys hash to themselves: ascending
        let keys: Vec<u32> = m.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, (0..40).collect::<Vec<_>>());
    }
}
