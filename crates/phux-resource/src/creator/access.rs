//! Secrets core hands a creator. Neither one is ever printed.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// 32 bytes only two sides know.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Secret([u8; 32]);

impl Secret {
    /// Wrap bytes from the system's own source of randomness.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The bytes, to hash or to hand on.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Whether both are the same, in a time that says nothing about where
    /// they differ.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        let pairs = self.0.iter().zip(&other.0);
        std::hint::black_box(pairs.fold(0, |all, (a, b)| all | (a ^ b))) == 0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl Serialize for Secret {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        super::text::base64::serialize(&self.0.to_vec().into(), s)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bytes = super::text::base64::deserialize(d)?;
        let bytes = <[u8; 32]>::try_from(&bytes[..]);
        bytes
            .map(Self)
            .map_err(|_| serde::de::Error::custom("not 32 bytes"))
    }
}

/// A run's own way into phux, for the program it starts.
///
/// Whoever comes in by it is that block. A creator passes it to the one
/// program and keeps it out of everything else: options, saved state, output
/// and logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// The socket made for this run.
    pub socket: PathBuf,
    /// What proves the caller on a socket others use too.
    #[serde(default)]
    pub token: Option<Secret>,
}

impl fmt::Debug for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Access(..)")
    }
}
