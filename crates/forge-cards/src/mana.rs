//! Mana symbols, mana costs and colors.

use std::fmt;

/// A set of the five colors. Colorless is the empty set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Colors(pub u8);

impl Colors {
    pub const NONE: Self = Self(0);
    pub const WHITE: Self = Self(1);
    pub const BLUE: Self = Self(2);
    pub const BLACK: Self = Self(4);
    pub const RED: Self = Self(8);
    pub const GREEN: Self = Self(16);
    pub const ALL: Self = Self(31);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }

    /// One color as scripts name it: `white`, `W`, `WU` or `all`.
    pub fn from_name(name: &str) -> Option<Self> {
        let letter = |c: char| match c.to_ascii_lowercase() {
            'w' => Some(Self::WHITE),
            'u' => Some(Self::BLUE),
            'b' => Some(Self::BLACK),
            'r' => Some(Self::RED),
            'g' => Some(Self::GREEN),
            'c' => Some(Self::NONE),
            _ => None,
        };
        if name.chars().count() <= 2 {
            return name.chars().map(letter).reduce(|a, b| Some(a?.union(b?))).flatten();
        }
        Some(match name.to_ascii_lowercase().as_str() {
            "white" => Self::WHITE,
            "blue" => Self::BLUE,
            "black" => Self::BLACK,
            "red" => Self::RED,
            "green" => Self::GREEN,
            "colorless" => Self::NONE,
            "all" => Self::ALL,
            _ => return None,
        })
    }
}

/// One non-generic mana symbol, as a set of the ways it can be paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ManaSymbol(u16);

const W: u16 = 1;
const U: u16 = 2;
const B: u16 = 4;
const R: u16 = 8;
const G: u16 = 16;
const COLORLESS: u16 = 1 << 5;
const GENERIC: u16 = 1 << 6;
const IS_X: u16 = 1 << 8;
const OR_2: u16 = 1 << 9;
const PHYREXIAN: u16 = 1 << 10;
const SNOW: u16 = 1 << 11;
const COLORS: u16 = W | U | B | R | G;

/// Every symbol that exists, with its printed form.
const SYMBOLS: &[(u16, &str)] = &[
    (W, "W"),
    (U, "U"),
    (B, "B"),
    (R, "R"),
    (G, "G"),
    (COLORLESS, "C"),
    (W | U, "W/U"),
    (W | B, "W/B"),
    (U | B, "U/B"),
    (U | R, "U/R"),
    (B | R, "B/R"),
    (B | G, "B/G"),
    (R | W, "R/W"),
    (R | G, "R/G"),
    (G | W, "G/W"),
    (G | U, "G/U"),
    (W | OR_2, "2/W"),
    (U | OR_2, "2/U"),
    (B | OR_2, "2/B"),
    (R | OR_2, "2/R"),
    (G | OR_2, "2/G"),
    (W | COLORLESS, "C/W"),
    (U | COLORLESS, "C/U"),
    (B | COLORLESS, "C/B"),
    (R | COLORLESS, "C/R"),
    (G | COLORLESS, "C/G"),
    (SNOW, "S"),
    (W | PHYREXIAN, "W/P"),
    (U | PHYREXIAN, "U/P"),
    (B | PHYREXIAN, "B/P"),
    (R | PHYREXIAN, "R/P"),
    (G | PHYREXIAN, "G/P"),
    (B | G | PHYREXIAN, "B/G/P"),
    (B | R | PHYREXIAN, "B/R/P"),
    (G | U | PHYREXIAN, "G/U/P"),
    (G | W | PHYREXIAN, "G/W/P"),
    (R | G | PHYREXIAN, "R/G/P"),
    (R | W | PHYREXIAN, "R/W/P"),
    (U | B | PHYREXIAN, "U/B/P"),
    (U | R | PHYREXIAN, "U/R/P"),
    (W | B | PHYREXIAN, "W/B/P"),
    (W | U | PHYREXIAN, "W/U/P"),
    (IS_X, "X"),
    (COLORS | IS_X, "1"),
];

impl ManaSymbol {
    pub const X: Self = Self(IS_X);

    /// Parses `W`, `WU`, `W/U`, `2W`, `GP`, ... Letter order does not matter.
    pub fn parse(text: &str) -> Option<Self> {
        let mut bits = 0;
        for c in text.chars() {
            bits |= match c {
                'W' => W,
                'U' => U,
                'B' => B,
                'R' => R,
                'G' => G,
                'P' => PHYREXIAN,
                'S' => SNOW,
                'X' => IS_X,
                'C' => COLORLESS,
                '2' => OR_2,
                '0'..='9' => GENERIC,
                '/' => 0,
                _ => return None,
            };
        }
        SYMBOLS.iter().any(|(b, _)| *b == bits).then_some(Self(bits))
    }

    pub const fn colors(self) -> Colors {
        Colors((self.0 & COLORS) as u8)
    }

    /// The kinds of mana that pay for it one for one: bits 0 to 4 in WUBRG order, 5 for colorless.
    pub const fn kinds(self) -> u8 {
        (self.0 & (COLORS | COLORLESS)) as u8
    }

    pub const fn mana_value(self) -> i32 {
        if self.0 & IS_X != 0 {
            0
        } else if self.0 & OR_2 != 0 {
            2
        } else {
            1
        }
    }

    /// Where Forge puts the symbol among the others, those that can be paid in the fewest ways first.
    pub fn rank(self) -> usize {
        SYMBOLS.iter().position(|(b, _)| *b == self.0).unwrap_or(SYMBOLS.len())
    }

    pub const fn is_phyrexian(self) -> bool {
        self.0 & PHYREXIAN != 0
    }

    pub const fn is_snow(self) -> bool {
        self.0 & SNOW != 0
    }
}

impl fmt::Display for ManaSymbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = SYMBOLS.iter().find(|(b, _)| *b == self.0).map_or("?", |(_, n)| n);
        write!(f, "{{{name}}}")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ManaCost {
    /// Generic mana. Negative only in costs that reduce an X.
    pub generic: i32,
    /// Everything else, in script order.
    pub symbols: Vec<ManaSymbol>,
}

impl ManaCost {
    /// Parses space-separated symbols such as `2 W W`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cost = Self::default();
        for part in text.split(' ').filter(|p| !p.is_empty()) {
            if let Ok(n) = part.parse::<i32>() {
                cost.generic += n;
            } else {
                cost.symbols.push(ManaSymbol::parse(part).ok_or_else(|| part.to_owned())?);
            }
        }
        Ok(cost)
    }

    pub fn mana_value(&self) -> i32 {
        self.generic + self.symbols.iter().map(|s| s.mana_value()).sum::<i32>()
    }

    pub fn colors(&self) -> Colors {
        self.symbols.iter().fold(Colors::NONE, |c, s| c.union(s.colors()))
    }
}

impl fmt::Display for ManaCost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.symbols.is_empty() {
            return write!(f, "{{{}}}", self.generic);
        }
        let xs = self.symbols.iter().filter(|s| **s == ManaSymbol::X);
        xs.into_iter().try_for_each(|s| write!(f, "{s}"))?;
        if self.generic > 0 {
            write!(f, "{{{}}}", self.generic)?;
        }
        let rest = self.symbols.iter().filter(|s| **s != ManaSymbol::X);
        rest.into_iter().try_for_each(|s| write!(f, "{s}"))?;
        if self.generic < 0 {
            write!(f, " {}", self.generic)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(s: &str) -> ManaCost {
        ManaCost::parse(s).unwrap()
    }

    #[test]
    fn mana_value_counts_hybrid_and_ignores_x() {
        assert_eq!(cost("X 2 W W").mana_value(), 4);
        assert_eq!(cost("2W 2W").mana_value(), 4);
        assert_eq!(cost("GP").mana_value(), 1);
    }

    #[test]
    fn symbol_letter_order_is_irrelevant() {
        assert_eq!(cost("UW").symbols, cost("W/U").symbols);
        assert_eq!(cost("UW").to_string(), "{W/U}");
    }

    #[test]
    fn colorless_is_no_color() {
        assert_eq!(Colors::from_name("colorless"), Some(Colors::NONE));
        assert_eq!(Colors::from_name("purple"), None);
    }

    #[test]
    fn unknown_symbols_are_errors() {
        assert_eq!(ManaCost::parse("1 Q"), Err("Q".to_owned()));
    }
}
