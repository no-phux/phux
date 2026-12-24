//! A SHA-256 digest inside a record: text, as keys are, of 52 characters.
//!
//! For `#[serde(with)]` on a digest, and on one that may be absent. That one
//! needs `#[serde(default)]` too.

use std::borrow::Cow;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::keys::{decode_base32, encode_base32};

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

fn text(digest: &[u8; 32]) -> String {
    encode_base32(digest)
}

fn parse<E: serde::de::Error>(text: &str) -> Result<[u8; 32], E> {
    decode_base32(text).map_err(|_| E::custom("a digest is 52 base32 characters"))
}

pub(super) fn serialize<T: Digest, S: Serializer>(digest: &T, s: S) -> Result<S::Ok, S::Error> {
    digest.write(s)
}

pub(super) fn deserialize<'de, T: Digest, D: Deserializer<'de>>(d: D) -> Result<T, D::Error> {
    T::read(d)
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Both {
        #[serde(with = "super")]
        one: [u8; 32],
        #[serde(default, with = "super")]
        maybe: Option<[u8; 32]>,
    }

    #[test]
    fn a_digest_is_text_and_nothing_else() {
        let ones = "aeaqcaib".repeat(6) + "aeaq";
        let both = |one, maybe| Both { one, maybe };
        let text = json!({ "one": ones, "maybe": ones });
        let ok = |value: &serde_json::Value| serde_json::from_value::<Both>(value.clone()).ok();
        assert_eq!(
            serde_json::to_value(both([1; 32], Some([1; 32]))).ok(),
            Some(text.clone())
        );
        assert_eq!(ok(&text), Some(both([1; 32], Some([1; 32]))));
        for none in [
            json!({ "one": ones }),
            json!({ "one": ones, "maybe": null }),
        ] {
            assert_eq!(ok(&none), Some(both([1; 32], None)));
        }
        let last_bit = "aeaqcaib".repeat(6) + "aear";
        for wrong in [
            json!(vec![1; 32]),
            json!(null),
            json!(ones[1..]),
            json!(last_bit),
        ] {
            assert_eq!(ok(&json!({ "one": wrong })), None, "{wrong}");
        }
    }
}
