//! Opaque nonzero identities, checked counters, and the authority guard.
//!
//! Every nominal id is exactly 16 nonzero bytes minted from the operating
//! system CSPRNG. Consumers compare bytes only; no id encodes a time, type,
//! host, route, PID, or row number. Counters are distinct nonzero checked
//! `u64` types; [`EventCut`] is the one zero-legitimate cursor.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::Error;

/// A 16-byte opaque id. Zero is not a valid id.
macro_rules! opaque_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Mint a fresh nonzero id from the operating system generator.
            ///
            /// # Errors
            ///
            /// [`Error::Random`] when the system generator fails.
            pub fn generate() -> Result<Self, Error> {
                Ok(Self(mint_16()?))
            }

            /// Parse exactly 32 hex digits. All-zero ids are refused.
            ///
            /// # Errors
            ///
            /// [`Error::InvalidId`] when `text` is not 32 hex digits or is all zeros.
            pub fn parse(text: &str) -> Result<Self, Error> {
                decode_hex::<16>(text)
                    .filter(|bytes| bytes.iter().any(|byte| *byte != 0))
                    .map(Self)
                    .ok_or_else(|| Error::InvalidId {
                        kind: stringify!($name),
                        text: text.to_owned(),
                    })
            }

            /// Rebuild an id from the 16 bytes stored in a row.
            ///
            /// # Errors
            ///
            /// [`Error::Corrupt`] when the bytes are the wrong width or all zeros.
            pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
                let Ok(raw) = <[u8; 16]>::try_from(bytes) else {
                    return Err(Error::Corrupt(format!(
                        "{} is not 16 bytes",
                        stringify!($name)
                    )));
                };
                if raw == [0; 16] {
                    return Err(Error::Corrupt(format!("{} is all zeros", stringify!($name))));
                }
                Ok(Self(raw))
            }

            /// The 16 raw bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }

            /// Lowercase hex, 32 characters.
            #[must_use]
            pub fn to_hex(self) -> String {
                encode_hex(&self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}", stringify!($name))?;
                write!(formatter, "({})", self.to_hex())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.to_hex())
            }
        }

        impl Serialize for $name {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                serializer.serialize_str(&self.to_hex())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let text = String::deserialize(deserializer)?;
                Self::parse(&text).map_err(serde::de::Error::custom)
            }
        }
    };
}

opaque_id!(
    /// Identity of the coordinator lineage. Survives restart and restore.
    CoordinatorId
);
opaque_id!(
    /// Identity of one process start. Changes every activation.
    IncarnationId
);
opaque_id!(
    /// Durable objective identity.
    ObjectiveId
);
opaque_id!(
    /// Durable run identity.
    RunId
);
opaque_id!(
    /// Durable work session identity.
    WorkSessionId
);
opaque_id!(
    /// Immutable binding identity from a terminal owner to a resource.
    BindingId
);
opaque_id!(
    /// Artifact identity. Bulk content never enters this store.
    ArtifactId
);
opaque_id!(
    /// Signal identity.
    SignalId
);
opaque_id!(
    /// Event identity, distinct from its dense sequence number.
    EventId
);
opaque_id!(
    /// Client operation identity, scoped by the coordinator lineage.
    OperationId
);
opaque_id!(
    /// Identity of one delegated terminal effect attempt.
    EffectAttemptId
);

/// A 32-byte authenticated principal public key id.
///
/// The principal is the authenticated workload identity bound to a
/// connection. This slice records it on operations and events; it does not
/// authenticate anything itself.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Principal([u8; 32]);

impl Principal {
    /// Mint a fresh nonzero principal key id.
    ///
    /// # Errors
    ///
    /// [`Error::Random`] when the system generator fails.
    pub fn generate() -> Result<Self, Error> {
        Ok(Self(mint_32()?))
    }

    /// Rebuild a principal key id from its 32 bytes.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] when the bytes are the wrong width or all zeros.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        let Ok(raw) = <[u8; 32]>::try_from(bytes) else {
            return Err(Error::Corrupt("principal is not 32 bytes".to_owned()));
        };
        if raw == [0; 32] {
            return Err(Error::Corrupt("principal is all zeros".to_owned()));
        }
        Ok(Self(raw))
    }

    /// Parse 64 hex digits. All-zero keys are refused.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidId`] when `text` is not 64 hex digits or is all zeros.
    pub fn parse(text: &str) -> Result<Self, Error> {
        decode_hex::<32>(text)
            .filter(|bytes| bytes.iter().any(|byte| *byte != 0))
            .map(Self)
            .ok_or_else(|| Error::InvalidId {
                kind: "Principal",
                text: text.to_owned(),
            })
    }

    /// The 32 raw bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hex, 64 characters.
    #[must_use]
    pub fn to_hex(self) -> String {
        encode_hex(&self.0)
    }
}

impl fmt::Debug for Principal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Principal({})", self.to_hex())
    }
}

impl Serialize for Principal {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Principal {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// A distinct nonzero checked `u64` counter that fences on wrap.
macro_rules! counter {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "u64", into = "u64")]
        pub struct $name(u64);

        impl $name {
            /// The first legal value, one.
            pub const ONE: Self = Self(1);

            /// Wrap a stored value, refusing zero.
            ///
            /// # Errors
            ///
            /// [`Error::InvalidCounter`] when `value` is zero.
            pub const fn new(value: u64) -> Result<Self, Error> {
                if value == 0 {
                    return Err(Error::InvalidCounter {
                        counter: stringify!($name),
                    });
                }
                Ok(Self(value))
            }

            /// The raw `u64`.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }

            /// The next value.
            ///
            /// # Errors
            ///
            /// [`Error::CounterOverflow`] when the counter would wrap.
            pub fn next(self) -> Result<Self, Error> {
                self.0.checked_add(1).map(Self).ok_or(Error::CounterOverflow {
                    counter: stringify!($name),
                })
            }
        }

        impl TryFrom<u64> for $name {
            type Error = Error;

            fn try_from(value: u64) -> Result<Self, Error> {
                Self::new(value)
            }
        }

        impl From<$name> for u64 {
            fn from(value: $name) -> u64 {
                value.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}({})", stringify!($name), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}", self.0)
            }
        }
    };
}

counter!(
    /// Epoch of authority granted by the external witness. Strictly advances
    /// on every activation.
    AuthorityEpoch
);
counter!(
    /// Activation ordinal within one coordinator lineage.
    ActivationSequence
);
counter!(
    /// Object revision. Strictly advances with every change to the object.
    ObjectRevision
);
counter!(
    /// Position in the append-only event log. Starts at one.
    EventSequence
);
counter!(
    /// Delivery position on one subscription. Not yet used by this slice.
    DeliverySequence
);

/// Prefix of the ordered event log that a reader has seen.
///
/// Zero means no event yet; otherwise it holds the [`EventSequence`] of the
/// last event included.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct EventCut(u64);

impl EventCut {
    /// No event has been observed.
    pub const ZERO: Self = Self(0);

    /// The cut immediately after `sequence`.
    #[must_use]
    pub const fn after(sequence: EventSequence) -> Self {
        Self(sequence.get())
    }

    /// The raw position; `0` means empty.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Whether the cut names no event.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Wrap a stored value. Zero is legal for a cut.
    #[must_use]
    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }
}

impl From<EventSequence> for EventCut {
    fn from(sequence: EventSequence) -> Self {
        Self::after(sequence)
    }
}

/// The authority a request carries and the store checks before acting.
///
/// Matches the unexpired activation certificate the witness granted. It
/// excludes request correlation and the operation id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthorityGuard {
    /// The coordinator lineage the caller believes it is talking to.
    pub coordinator_id: CoordinatorId,
    /// The authority epoch the certificate grants.
    pub authority_epoch: AuthorityEpoch,
    /// The activation ordinal within the lineage.
    pub activation_sequence: ActivationSequence,
    /// `SHA-256` of the certificate's fencing token.
    pub fencing_token_sha256: [u8; 32],
}

fn mint_16() -> Result<[u8; 16], Error> {
    let mut bytes = [0_u8; 16];
    loop {
        getrandom::fill(&mut bytes).map_err(|err| Error::Random(err.to_string()))?;
        if bytes.iter().any(|byte| *byte != 0) {
            return Ok(bytes);
        }
    }
}

fn mint_32() -> Result<[u8; 32], Error> {
    let mut bytes = [0_u8; 32];
    loop {
        getrandom::fill(&mut bytes).map_err(|err| Error::Random(err.to_string()))?;
        if bytes.iter().any(|byte| *byte != 0) {
            return Ok(bytes);
        }
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = [0_u8; N];
    for (index, slot) in out.iter_mut().enumerate() {
        let hi = hex_value(bytes[index * 2])?;
        let lo = hex_value(bytes[index * 2 + 1])?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AuthorityEpoch, CoordinatorId, EventCut, EventSequence, ObjectiveId, OperationId, Principal,
    };

    #[test]
    fn ids_are_nonzero_16_bytes_and_round_trip_hex() {
        let id = ObjectiveId::generate().expect("id");
        assert!(id.as_bytes().iter().any(|byte| *byte != 0));
        assert_eq!(id.to_hex().len(), 32);
        assert_eq!(
            ObjectiveId::parse(&id.to_hex()).expect("parse"),
            id,
            "hex round trip"
        );
        assert!(ObjectiveId::parse(&"0".repeat(32)).is_err());
        assert!(ObjectiveId::parse("abcd").is_err());
        assert!(ObjectiveId::parse(&"g".repeat(32)).is_err());
        let raw = ObjectiveId::from_slice(id.as_bytes()).expect("from bytes");
        assert_eq!(raw, id);
        assert!(ObjectiveId::from_slice(&[0; 16]).is_err());
        assert_ne!(
            CoordinatorId::generate().expect("id"),
            CoordinatorId::generate().expect("id")
        );
        assert_ne!(
            OperationId::generate().expect("id"),
            OperationId::generate().expect("id")
        );
    }

    #[test]
    fn principals_are_nonzero_32_bytes() {
        let principal = Principal::generate().expect("principal");
        assert_eq!(principal.to_hex().len(), 64);
        assert_eq!(
            Principal::parse(&principal.to_hex()).expect("parse"),
            principal
        );
        assert!(Principal::parse(&"0".repeat(64)).is_err());
        assert!(Principal::from_slice(&[1; 16]).is_err());
    }

    #[test]
    fn counters_refuse_zero_and_wrap_at_the_top() {
        assert!(AuthorityEpoch::new(0).is_err());
        let epoch = AuthorityEpoch::new(2).expect("epoch");
        assert_eq!(epoch.get(), 2);
        assert_eq!(epoch.next().expect("next").get(), 3);
        let max = AuthorityEpoch::new(u64::MAX).expect("max");
        assert!(max.next().is_err());
        assert!(EventSequence::new(0).is_err());
        let sequence = EventSequence::new(7).expect("sequence");
        assert_eq!(EventCut::after(sequence).get(), 7);
        assert!(EventCut::ZERO.is_empty());
        assert_eq!(EventCut::from_raw(9).get(), 9);
    }
}
