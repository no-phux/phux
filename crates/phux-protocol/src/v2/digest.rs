//! A SHA-256 digest inside a record: text, as keys are, of 52 characters.
//!
//! For `#[serde(with)]` on a digest, and on one that may be absent. That one
//! needs `#[serde(default)]` too.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{parse_base32, write_base32};

pub(super) trait Digest: Sized {
    fn write<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error>;
    fn read<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error>;
}

impl Digest for [u8; 32] {
    fn write<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        text(self).serialize(s)
    }

    fn read<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        parse(&Cow::<'de, str>::deserialize(d)?)
    }
}

impl Digest for Option<[u8; 32]> {
    fn write<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.as_ref().map(text).serialize(s)
    }

    fn read<'de, D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let digest = Option::<Cow<'de, str>>::deserialize(d)?;
        digest.map(|digest| parse(&digest)).transpose()
    }
}

struct Text<'a>(&'a [u8; 32]);

impl std::fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write_base32(self.0, f)
    }
}

fn text(digest: &[u8; 32]) -> String {
    Text(digest).to_string()
}

fn parse<E: serde::de::Error>(text: &str) -> Result<[u8; 32], E> {
    parse_base32(text).ok_or_else(|| E::custom("a digest is 52 base32 characters"))
}

pub(super) fn serialize<T: Digest, S: Serializer>(digest: &T, s: S) -> Result<S::Ok, S::Error> {
    digest.write(s)
}

pub(super) fn deserialize<'de, T: Digest, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
    T::read(d)
}
