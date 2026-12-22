//! Stored keys: 16 bytes as 26 lowercase base32 characters (RFC 4648, no
//! padding). Reading takes either case.

use std::fmt;

use serde::de::Visitor;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const TEXT_LEN: usize = 26;
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// A persistent key of any record, or an operation or instance id.
#[derive(Clone, Copy)]
pub(crate) struct Key(pub(crate) [u8; 16]);

/// Why stored text names no key.
#[derive(Debug, thiserror::Error)]
pub(crate) enum KeyError {
    #[error("key text must be {TEXT_LEN} characters, got {0}")]
    Length(usize),
    #[error("invalid base32 character {0:?}")]
    Character(char),
    /// The last character carries bits no 16-byte key has.
    #[error("non-canonical key text")]
    NonCanonical,
}

impl Key {
    /// The key `text` spells.
    pub(crate) fn parse(text: &str) -> Result<Self, KeyError> {
        let length = text.chars().count();
        if length != TEXT_LEN {
            return Err(KeyError::Length(length));
        }
        // 26 digits carry 130 bits: the key, then two that must be zero.
        let (mut key, mut spare) = (0_u128, 0_u8);
        for (at, c) in text.chars().enumerate() {
            let digit = digit(c).ok_or(KeyError::Character(c))?;
            if at + 1 < TEXT_LEN {
                key = (key << 5) | u128::from(digit);
            } else {
                key = (key << 3) | u128::from(digit >> 2);
                spare = digit & 0b11;
            }
        }
        if spare != 0 {
            return Err(KeyError::NonCanonical);
        }
        Ok(Self(key.to_be_bytes()))
    }

    fn text(self) -> [u8; TEXT_LEN] {
        let key = u128::from_be_bytes(self.0);
        std::array::from_fn(|at| {
            let digits_after = TEXT_LEN - 1 - at;
            let digit = if digits_after == 0 {
                key << 2
            } else {
                key >> (5 * digits_after - 2)
            };
            ALPHABET[usize::from(digit.to_le_bytes()[0] & 0b1_1111)]
        })
    }
}

fn digit(c: char) -> Option<u8> {
    match u8::try_from(c).ok()? {
        c @ b'a'..=b'z' => Some(c - b'a'),
        c @ b'A'..=b'Z' => Some(c - b'A'),
        c @ b'2'..=b'7' => Some(c - b'2' + 26),
        _ => None,
    }
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = self.text();
        let text = std::str::from_utf8(&text).map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(text)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        read_text(deserializer, Self::parse)
    }
}

/// Read text with `parse`, without copying the text first: a large store holds
/// tens of thousands of keys.
pub(crate) fn read_text<'de, T, E: fmt::Display, D: Deserializer<'de>>(
    deserializer: D,
    parse: impl FnOnce(&str) -> Result<T, E>,
) -> Result<T, D::Error> {
    struct Text<F>(F);

    impl<T, F: FnOnce(&str) -> T> Visitor<'_> for Text<F> {
        type Value = T;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string")
        }

        fn visit_str<R>(self, text: &str) -> Result<T, R> {
            Ok((self.0)(text))
        }
    }

    // Refused only after the text is read: an error raised inside the visitor
    // would name another column.
    deserializer
        .deserialize_str(Text(parse))?
        .map_err(serde::de::Error::custom)
}
