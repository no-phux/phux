//! Opaque ids.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::Error;

/// A 16-byte opaque id. Zero is not a valid id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OpaqueId([u8; 16]);

impl OpaqueId {
    /// Lowercase hex, 32 characters.
    #[must_use]
    pub fn to_hex(self) -> String {
        encode_hex(&self.0)
    }

    /// A stable id from `material`. The same bytes always yield the same id.
    /// The all-zero digest, which cannot be stored, becomes a one in the last byte.
    #[must_use]
    pub fn derive_bytes(material: &[u8]) -> Self {
        Self(mix_bytes(material))
    }
}

#[cfg(feature = "store")]
impl OpaqueId {
    pub(crate) fn generate() -> Result<Self, Error> {
        Ok(Self(mint()?))
    }

    pub(crate) fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        let Ok(bytes) = <[u8; 16]>::try_from(bytes) else {
            return Err(Error::Corrupt("id is not 16 bytes".to_owned()));
        };
        if bytes == [0; 16] {
            return Err(Error::Corrupt("id is all zeros".to_owned()));
        }
        Ok(Self(bytes))
    }

    pub(crate) const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl Serialize for OpaqueId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for OpaqueId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        decode_hex_16(&text)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("id must be 32 hex digits and not all zeros"))
    }
}

/// Client operation id. Replaying the same id is a no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OperationId([u8; 16]);

impl OperationId {
    /// Mint a fresh id.
    ///
    /// # Errors
    ///
    /// [`Error::Random`] when the system generator fails.
    pub fn generate() -> Result<Self, Error> {
        Ok(Self(mint()?))
    }

    /// Parse 32 hex digits. All-zero ids are refused.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidOperationId`] when `text` is not a usable id.
    pub fn parse(text: &str) -> Result<Self, Error> {
        decode_hex_16(text)
            .map(Self)
            .ok_or_else(|| Error::InvalidOperationId(text.to_owned()))
    }

    /// Lowercase hex, 32 characters.
    #[must_use]
    pub fn to_hex(self) -> String {
        encode_hex(&self.0)
    }

    #[cfg(feature = "store")]
    pub(crate) const fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// A stable id from `material`. The same bytes always yield the same id.
    /// The all-zero digest, which [`Self::parse`] refuses, becomes a one in
    /// the last byte.
    #[must_use]
    pub fn derive_bytes(material: &[u8]) -> Self {
        Self(mix_bytes(material))
    }

    /// A child id for a follow-up write of the same operation.
    ///
    /// `tag` is mixed into the first byte. The all-zero result, which
    /// [`Self::parse`] refuses, becomes a one in the last byte.
    #[must_use]
    pub fn derive(self, tag: u8) -> Self {
        let mut bytes = self.0;
        bytes[0] ^= tag;
        if bytes == [0; 16] {
            bytes[15] = 1;
        }
        Self(bytes)
    }
}

impl Serialize for OperationId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for OperationId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

fn mix_bytes(material: &[u8]) -> [u8; 16] {
    let hi = fnv64(0xcbf2_9ce4_8422_2325, material);
    let lo = fnv64(0x8422_2325_cbf2_9ce4, material);
    let mut bytes = [0_u8; 16];
    bytes[..8].copy_from_slice(&hi.to_le_bytes());
    bytes[8..].copy_from_slice(&lo.to_le_bytes());
    if bytes == [0; 16] {
        bytes[15] = 1;
    }
    bytes
}

fn fnv64(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn mint() -> Result<[u8; 16], Error> {
    let mut bytes = [0_u8; 16];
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

fn decode_hex_16(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut out = [0_u8; 16];
    for (index, chunk) in bytes.chunks(2).enumerate() {
        let hi = hex_value(chunk[0])?;
        let lo = hex_value(chunk[1])?;
        out[index] = (hi << 4) | lo;
    }
    if out == [0; 16] {
        return None;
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
    use super::OperationId;

    #[test]
    fn derive_bytes_is_stable_and_not_zero() {
        let id = OperationId::derive_bytes(b"objective:run:working");
        assert_eq!(id, OperationId::derive_bytes(b"objective:run:working"));
        assert_ne!(id, OperationId::derive_bytes(b"objective:run:blocked"));
        assert_ne!(id.to_hex(), "0".repeat(32));
    }

    #[test]
    fn operation_id_rejects_zero_and_short_hex() {
        assert!(OperationId::parse("00".repeat(16).as_str()).is_err());
        assert!(OperationId::parse("abcd").is_err());
        let id = OperationId::parse("ab".repeat(16).as_str()).expect("id");
        assert_eq!(id.to_hex(), "ab".repeat(16));
    }
}
