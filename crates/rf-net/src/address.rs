//! What a server is found by, as one piece of text to copy and paste: its public key, and a table's code if a table
//! is meant. A check at the end refuses a paste that was cut off or mistyped.

use std::fmt;
use std::str::FromStr;

use iroh::PublicKey;

use crate::code::{ALPHABET, CODE_LEN, Code};
use crate::types::Error;

/// What every address begins with; no table code is this long, so the two are never mistaken for each other.
const PREFIX: &str = "RFS1";
/// Characters of the public key: 256 bits, 5 to a character.
const KEY_LEN: usize = 52;
/// Characters of the check: 30 bits.
const CHECK_LEN: usize = 6;
/// The longest text that is read at all.
const MOST_TEXT: usize = 200;

/// The public key of a server. Not a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ServerId(pub [u8; 32]);

/// A server, or one table of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub server: ServerId,
    pub code: Option<Code>,
}

impl Address {
    pub fn server(server: ServerId) -> Address {
        Address { server, code: None }
    }

    /// The address of a table of this server.
    pub fn table(&self, code: Code) -> Address {
        Address { server: self.server, code: Some(code) }
    }

    /// Whether the text is meant as a server's address, whole or not: if not, it may be a table code of a friend's.
    pub fn looks_like(text: &str) -> bool {
        let start: String = text.chars().filter(|c| c.is_ascii_alphanumeric()).take(PREFIX.len()).collect();
        start.eq_ignore_ascii_case(PREFIX)
    }
}

/// CRC-32 (IEEE) of the text before the check: it catches a mistake, it keeps nothing secret.
fn check(body: &str) -> String {
    let mut crc = !0u32;
    for b in body.bytes() {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    let crc = !crc;
    (0..CHECK_LEN).map(|i| ALPHABET[(crc >> (i * 5)) as usize & 31] as char).collect()
}

fn key_text(key: &[u8; 32]) -> String {
    (0..KEY_LEN)
        .map(|i| {
            let v = (0..5).fold(0usize, |v, k| {
                let bit = i * 5 + k;
                let set = bit < 256 && key[bit / 8] & (0x80 >> (bit % 8)) != 0;
                v << 1 | usize::from(set)
            });
            ALPHABET[v] as char
        })
        .collect()
}

fn key_of(text: &str) -> Option<[u8; 32]> {
    let mut key = [0u8; 32];
    for (i, c) in text.bytes().enumerate() {
        let v = ALPHABET.iter().position(|a| *a == c)?;
        for k in 0..5 {
            if v & (16 >> k) != 0 {
                let bit = i * 5 + k;
                // the bits past the key are zero
                *key.get_mut(bit / 8)? |= 0x80 >> (bit % 8);
            }
        }
    }
    Some(key)
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = key_text(&self.server.0);
        let code = self.code.as_ref().map(|c| c.to_string().replace('-', "")).unwrap_or_default();
        let check = check(&format!("{PREFIX}{key}{code}"));
        write!(f, "{PREFIX}-{key}-")?;
        if !code.is_empty() {
            write!(f, "{code}-")?;
        }
        f.write_str(&check)
    }
}

impl FromStr for Address {
    type Err = Error;

    /// Case, spaces, dashes and line breaks do not matter; O reads as 0, I and L as 1.
    fn from_str(text: &str) -> Result<Address, Error> {
        if text.len() > MOST_TEXT {
            return Err(Error::BadAddress);
        }
        let clean: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            })
            .collect();
        if !clean.is_ascii() || !clean.starts_with(PREFIX) {
            return Err(Error::BadAddress);
        }
        let with_code = match clean.len().checked_sub(PREFIX.len() + KEY_LEN + CHECK_LEN) {
            Some(0) => false,
            Some(CODE_LEN) => true,
            _ => return Err(Error::BadAddress),
        };
        let (body, sum) = clean.split_at(clean.len() - CHECK_LEN);
        if check(body) != sum {
            return Err(Error::BadAddress);
        }
        let (key, code) = body[PREFIX.len()..].split_at(KEY_LEN);
        let key = key_of(key).ok_or(Error::BadAddress)?;
        PublicKey::from_bytes(&key).map_err(|_| Error::BadAddress)?;
        let code = if with_code { Some(Code::parse(code).map_err(|_| Error::BadAddress)?) } else { None };
        Ok(Address { server: ServerId(key), code })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some_server() -> Address {
        let key = iroh::SecretKey::from_bytes(&[7; 32]).public();
        Address::server(ServerId(*key.as_bytes()))
    }

    #[test]
    fn printed_and_read_back() {
        let server = some_server();
        let table = server.table(Code::parse("K7MQ2-XRD4B").unwrap());
        for a in [server, table] {
            let text = a.to_string();
            assert_eq!(text.parse::<Address>().unwrap(), a);
            assert!(Address::looks_like(&text));
            let pasted = format!("  {}\n", text.to_lowercase().replace('-', " "));
            assert_eq!(pasted.parse::<Address>().unwrap(), a);
            assert!(Address::looks_like(&pasted));
        }
        for n in 0..20u8 {
            let key = iroh::SecretKey::from_bytes(&[n; 32]).public();
            let a = Address::server(ServerId(*key.as_bytes())).table(Code::generate());
            assert_eq!(a.to_string().parse::<Address>().unwrap(), a);
        }
    }

    #[test]
    fn a_cut_or_changed_paste_is_refused() {
        let table = some_server().table(Code::parse("K7MQ2-XRD4B").unwrap());
        let text = table.to_string();
        for n in 0..text.len() {
            assert!(text[..n].parse::<Address>().is_err(), "cut at {n}");
            assert!(text[n + 1..].parse::<Address>().is_err(), "cut from the front at {n}");
        }
        for (i, c) in text.char_indices().skip(5).filter(|(_, c)| *c != '-') {
            let other = if c == '2' { '3' } else { '2' };
            let mut wrong = text.clone();
            wrong.replace_range(i..=i, &other.to_string());
            assert!(wrong.parse::<Address>().is_err(), "changed at {i}");
        }
        assert!("K7MQ2-XRD4B".parse::<Address>().is_err());
        assert!(!Address::looks_like("K7MQ2-XRD4B"));
        assert!("é".repeat(100).parse::<Address>().is_err());
        assert!("A".repeat(10_000).parse::<Address>().is_err());
    }
}
