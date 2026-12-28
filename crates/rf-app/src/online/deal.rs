//! The shuffle that everybody at the table has a part in, and the record of a game that the host gives out after a match.
//!
//! The host plays the whole game, so without this it could choose the shuffle. Before each game it settles everything that
//! the game is made from ([`Terms`]: who sits where, every deck, the rules) and a secret of its own, and sends the hash of
//! both to everybody. Each person's computer picks a number of its own and sends the hash of it; when all of these are
//! there, everybody gets them, and only then says their number. The key of the game's chance (`chance::key`) is the hash
//! of the secret, the terms and all the numbers. So nobody picks their part when they know another's: not the host, and
//! not the host as a player at its own table, or a friend of the host's, who would say theirs last.
//!
//! When the match is over ([`Proof`]) the host gives out its secret, the others' numbers, the terms and the tape of the
//! game (`undo::write`), and each person's computer plays the game again (`witness`). In a draft or sealed event that
//! waits for the end of the event, as the terms have everybody's deck.
//!
//! What this can't show: the host's computer knows every hand while the game goes on. That can't be told from outside.

use rf_engine::Mulligan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::decks::Deck;
use crate::formats::Kind;
use crate::setup::Planechase;

/// What a game is made from, settled before anybody's number is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    pub kind: String,
    pub planechase: bool,
    pub communal: bool,
    pub mulligan: String,
    /// By seat in the game.
    pub seats: Vec<Place>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    /// A person, not a computer.
    pub person: bool,
    pub deck: Deck,
}

impl Terms {
    pub fn new(kind: Kind, planechase: Planechase, mulligan: Mulligan, seats: Vec<Place>) -> Self {
        Self {
            kind: kind.key().to_owned(),
            planechase: planechase.on(),
            communal: planechase == Planechase::Communal,
            mulligan: mulligan.name().to_owned(),
            seats,
        }
    }

    pub fn planes(&self) -> Planechase {
        Planechase::new(self.planechase, self.communal)
    }

    /// The text that is hashed and sent.
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// The record of one game, for one person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    /// The number of the deal (`ToClient::Deal`).
    pub deal: u32,
    /// The host's secret, and the number of each seat that sent one, in hex.
    pub secret: String,
    pub shares: Vec<Option<String>>,
    /// [`Terms::text`].
    pub terms: String,
    /// `undo::write`. `None` if the game broke off by a bug: then there is nothing to play again.
    pub tape: Option<String>,
    /// For each question and board that this person was sent, in order: how long the tape was then.
    pub marks: Vec<usize>,
    /// In a tournament: the game was ended after this many turns, because the round's time was over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<u32>,
}

fn hash<'a>(what: &str, parts: impl IntoIterator<Item = &'a [u8]>) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(what.as_bytes());
    for p in parts {
        h.update((p.len() as u64).to_le_bytes());
        h.update(p);
    }
    h.finalize().into()
}

/// What the host sends before it knows anybody's number.
pub fn commit(secret: &[u8; 32], terms: &str) -> [u8; 32] {
    hash("rustyforge deal", [&secret[..], terms.as_bytes()])
}

/// What a person says of their number before it is known.
pub fn seal(share: &[u8; 32]) -> [u8; 32] {
    hash("rustyforge share", [&share[..]])
}

/// The key of the game's chance. `shares` is by seat: nothing for a computer, and for a person who left before the game.
pub fn key(secret: &[u8; 32], terms: &str, shares: &[Option<[u8; 32]>]) -> [u8; 32] {
    let shares = shares.iter().map(|s| s.as_ref().map_or(&[][..], |s| &s[..]));
    hash("rustyforge key", [&secret[..], terms.as_bytes()].into_iter().chain(shares))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_changes_the_key() {
        let key_of = |secret: u8, terms: &str, shares: &[Option<u8>]| {
            key(&[secret; 32], terms, &shares.iter().map(|s| s.map(|b| [b; 32])).collect::<Vec<_>>())
        };
        let one = key_of(1, "terms", &[Some(2), None, Some(3)]);
        assert_eq!(one, key_of(1, "terms", &[Some(2), None, Some(3)]));
        for other in [
            key_of(2, "terms", &[Some(2), None, Some(3)]),
            key_of(1, "Terms", &[Some(2), None, Some(3)]),
            key_of(1, "terms", &[Some(2), None, Some(4)]),
            key_of(1, "terms", &[None, Some(2), Some(3)]),
            key_of(1, "terms", &[Some(2), Some(3)]),
        ] {
            assert_ne!(one, other);
        }
        assert_ne!(commit(&[1; 32], "terms"), commit(&[1; 32], "term"));
        assert_ne!(commit(&[1; 32], "terms"), key_of(1, "terms", &[]));
    }

    #[test]
    fn hex_is_read_back() {
        let bytes = std::array::from_fn(|i| (i * 9) as u8);
        assert_eq!(unhex(&hex(&bytes)), Some(bytes));
        assert_eq!(unhex("00"), None);
        assert_eq!(unhex(&"é".repeat(32)), None);
        assert_eq!(unhex(&"+1".repeat(32)), None);
    }
}
