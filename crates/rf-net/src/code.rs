//! The join code and the key made from it.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};

/// Characters of a code (Crockford base32: no I, L, O, U).
pub(crate) const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Characters in a code: 10 x 5 bits = 50 bits.
pub const CODE_LEN: usize = 10;

/// Fixed salt: the code is the only secret, the salt only keeps the key apart from other uses.
pub const KDF_SALT: &[u8] = b"rustyforge-net-1";
/// Argon2id memory in KiB.
pub const KDF_MEMORY_KIB: u32 = 64 * 1024;
/// Argon2id passes.
pub const KDF_PASSES: u32 = 3;
/// Argon2id lanes.
pub const KDF_LANES: u32 = 1;

/// Why a typed code was not accepted. Never contains the code itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeError {
    /// Wrong number of characters.
    Length { found: usize },
    /// A character that cannot be part of a code, at this position (counting from 1).
    Character { position: usize },
}

impl fmt::Display for CodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodeError::Length { found } => {
                write!(f, "A code has {CODE_LEN} letters and digits, like K7MQ2-XRD4B. What you typed has {found}.")
            }
            CodeError::Character { position } => {
                write!(f, "Character {position} of the code is not a letter or digit that codes use.")
            }
        }
    }
}

impl std::error::Error for CodeError {}

/// A join code: 50 random bits, shown as `K7MQ2-XRD4B`.
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; CODE_LEN]);

// Debug must not show the code: it would end up in logs.
impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, v) in self.0.iter().enumerate() {
            if i == 5 {
                f.write_str("-")?;
            }
            write!(f, "{}", ALPHABET[*v as usize] as char)?;
        }
        Ok(())
    }
}

impl Code {
    /// A new code from the system's secure random source.
    pub fn generate() -> Code {
        let mut raw = [0u8; CODE_LEN];
        getrandom::fill(&mut raw).expect("the system has no secure random source");
        Code(raw.map(|b| b & 31))
    }

    /// Reads a typed code: case, spaces and dashes do not matter; O reads as 0, I and L as 1.
    pub fn parse(text: &str) -> Result<Code, CodeError> {
        let mut out = Vec::with_capacity(CODE_LEN);
        let mut found = 0;
        for (i, c) in text.chars().enumerate() {
            let position = i + 1;
            if c == ' ' || c == '-' {
                continue;
            }
            found += 1;
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            match ALPHABET.iter().position(|a| *a as char == c) {
                Some(v) => out.push(v as u8),
                None => return Err(CodeError::Character { position }),
            }
        }
        match <[u8; CODE_LEN]>::try_from(out) {
            Ok(a) => Ok(Code(a)),
            Err(_) => Err(CodeError::Length { found }),
        }
    }

    /// The 32 byte key both sides derive from the code (it is the host's iroh secret key).
    pub fn key(&self) -> [u8; 32] {
        derive(&self.canonical(), KDF_SALT)
    }

    /// The characters of the code without the dash, as they are derived from.
    pub(crate) fn canonical(&self) -> Vec<u8> {
        self.0.iter().map(|v| ALPHABET[*v as usize]).collect()
    }
}

/// Argon2id of a secret that a person types or copies.
pub(crate) fn derive(secret: &[u8], salt: &[u8]) -> [u8; 32] {
    let params =
        Params::new(KDF_MEMORY_KIB, KDF_PASSES, KDF_LANES, Some(32)).expect("the key derivation constants are valid");
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret, salt, &mut key)
        .expect("the key derivation constants are valid");
    key
}

impl std::str::FromStr for Code {
    type Err = CodeError;
    fn from_str(s: &str) -> Result<Code, CodeError> {
        Code::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for _ in 0..50 {
            let c = Code::generate();
            let shown = c.to_string();
            assert_eq!(shown.len(), 11);
            assert_eq!(Code::parse(&shown).unwrap(), c);
            assert_eq!(Code::parse(&shown.to_lowercase()).unwrap(), c);
            assert_eq!(Code::parse(&shown.replace('-', " ")).unwrap(), c);
        }
    }

    #[test]
    fn misreadings() {
        let a = Code::parse("0O1IL-2ABCD").unwrap();
        let b = Code::parse("00111-2abcd").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "00111-2ABCD");
        assert_eq!(Code::parse("  k7mq2 xrd4b ").unwrap().to_string(), "K7MQ2-XRD4B");
    }

    #[test]
    fn bad_codes() {
        assert_eq!(Code::parse("").unwrap_err(), CodeError::Length { found: 0 });
        assert_eq!(Code::parse("K7MQ2-XRD4").unwrap_err(), CodeError::Length { found: 9 });
        assert_eq!(Code::parse("K7MQ2-XRD4BB").unwrap_err(), CodeError::Length { found: 11 });
        // U is not in the alphabet
        assert_eq!(Code::parse("K7MQ2-XRD4U").unwrap_err(), CodeError::Character { position: 11 });
        assert!(matches!(Code::parse("K7MQ2-XRD4é"), Err(CodeError::Character { .. })));
        let shown = CodeError::Character { position: 3 }.to_string();
        assert!(!shown.contains("K7MQ2"));
    }

    #[test]
    fn debug_hides_the_code() {
        let c = Code::parse("K7MQ2-XRD4B").unwrap();
        assert!(!format!("{c:?}").contains("K7MQ2"));
    }

    #[test]
    fn keys() {
        let a = Code::parse("K7MQ2-XRD4B").unwrap();
        let b = Code::parse("K7MQ2-XRD4C").unwrap();
        assert_eq!(a.key(), a.key());
        assert_ne!(a.key(), b.key());
    }

    #[test]
    fn known_key() {
        // Fixed so that the derivation (and so every address ever shown) never changes by accident.
        let key = Code::parse("K7MQ2-XRD4B").unwrap().key();
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "97a735f4d37d2643835a0e5b5b995a4713576ae21e6110e71d5ff39230a67123");
    }

    #[test]
    fn derivation_cost() {
        let t = std::time::Instant::now();
        Code::generate().key();
        eprintln!("kdf took {:?}", t.elapsed());
    }
}
