//! Permanent keys, counters and times. As text a key is 26 lowercase base32
//! characters; in a binary field it is 16 bytes.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::{parse_base32, write_base32};

/// Text that is not 26 base32 characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a key is 26 base32 characters")]
pub struct KeyError;

macro_rules! key16 {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, JsonSchema)]
        #[schemars(with = "String", extend("pattern" = "^[a-z2-7]{26}$"))]
        pub struct $name([u8; 16]);

        impl $name {
            /// Wrap raw bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Borrow the raw bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_base32(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = KeyError;

            fn from_str(text: &str) -> Result<Self, KeyError> {
                parse_base32(text).map(Self).ok_or(KeyError)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let text = std::borrow::Cow::<'de, str>::deserialize(d)?;
                text.parse().map_err(serde::de::Error::custom)
            }
        }
    )*};
}

key16! {
    /// One host's permanent id. It belongs to a store, not a machine, and is
    /// a claim until whatever authenticated the link agrees with it.
    HostKey;
    /// Names a session forever.
    SessionKey;
    /// Names a tab forever.
    TabKey;
    /// Names a block forever, on every host that knows it.
    BlockKey;
    /// Chosen by the caller to name one request, so that asking again does
    /// not do it twice.
    OperationId;
    /// One server process.
    InstanceId;
    /// One log as it is held: the server process that began it. One that took
    /// it over in an upgrade keeps the id. A block whose log was lost has
    /// another one afterwards.
    LogId;
}

macro_rules! numbers {
    ($($(#[$doc:meta])* $name:ident($raw:ty);)*) => {$(
        $(#[$doc])*
        #[derive(
            Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize,
            Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(pub $raw);
    )*};
}

numbers! {
    /// Rises with every committed change to a record.
    Revision(u64);
    /// One run of a block, numbered from 1 per block.
    RunId(u64);
    /// Rises each time a creator registers.
    CreatorGeneration(u64);
    /// Milliseconds since the Unix epoch.
    Stamp(u64);
    /// `@N`, for typing. Unique on its host and never reused.
    Alias(u32);
}

/// A block from anywhere: the only form ever stored as a reference.
///
/// Closed: an unknown field is an error, because dropping it could name
/// another block.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct BlockRef {
    /// The host it runs on.
    pub host: HostKey,
    /// The block.
    pub block: BlockKey,
}
