//! Data core carries but does not understand, and gives back unchanged.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::{Deref, DerefMut};

use bytes::Bytes;
use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Fields a newer build added, written back equal in value.
///
/// The one exception is an integer past 64 bits, which `serde_json` rounds.
/// A row must write one as text.
pub type Extra = BTreeMap<String, Value>;

/// Bytes owned by a creator. Core stores, hashes and forwards them.
#[derive(Clone, PartialEq, Eq)]
pub struct Opaque {
    /// The creator's own format name and version, such as
    /// `terminal.launch/1`.
    pub format: Box<str>,
    /// The bytes.
    pub bytes: Bytes,
}

/// Prints the size only: options hold environment values, so the bytes must
/// not reach a log.
impl fmt::Debug for Opaque {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Opaque({}, {} bytes)", self.format, self.bytes.len())
    }
}

/// A stored choice from a list that may grow.
///
/// `T` is an enum in serde's default (externally tagged) form. A tag this
/// build knows must decode, so a damaged value is an error and never
/// quietly "unknown". A tag it does not know is kept as it was. So is a
/// known tag that decodes but carries a field this build would drop: it came
/// from a newer build, and half of it is not what was said.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Open<T> {
    /// A choice this build understands completely.
    Known(T),
    /// One it does not, exactly as it was read.
    Unknown(Value),
}

impl<T> Open<T> {
    /// The choice, if this build understands it.
    pub const fn known(&self) -> Option<&T> {
        match self {
            Self::Known(choice) => Some(choice),
            Self::Unknown(_) => None,
        }
    }
}

impl<T> From<T> for Open<T> {
    fn from(choice: T) -> Self {
        Self::Known(choice)
    }
}

impl<T: Serialize> Serialize for Open<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(choice) => choice.serialize(s),
            Self::Unknown(value) => value.serialize(s),
        }
    }
}

impl<'de, T: DeserializeOwned + Serialize> Deserialize<'de> for Open<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        let tag = tag(&value).ok_or_else(|| D::Error::custom("not a tagged choice"))?;
        if !tags::of::<T>().contains(&tag) {
            return Ok(Self::Unknown(value));
        }
        let (choice, is_whole) = read(&value).map_err(D::Error::custom)?;
        if is_whole {
            return Ok(Self::Known(choice));
        }
        let known = serde_json::to_value(&choice).map_err(D::Error::custom)?;
        if loses(&value, &known) {
            return Ok(Self::Unknown(value));
        }
        Ok(Self::Known(choice))
    }
}

/// The tag of an externally tagged choice.
fn tag(value: &Value) -> Option<&str> {
    match value {
        Value::String(tag) => Some(tag),
        Value::Object(fields) if fields.len() == 1 => fields.keys().next().map(String::as_str),
        _ => None,
    }
}

/// A value inside a row, with the fields a newer build added to it.
///
/// Every struct a stored row holds is wrapped in this, so rewriting the row
/// can't drop part of it. Replacing the value replaces its unknown fields
/// too: they described the old one.
///
/// A struct inside `T` that can be replaced by itself needs its own `Kept`.
/// Without one its unknown fields are kept here, and stay for whatever takes
/// its place.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Kept<T> {
    /// What this build understands.
    pub known: T,
    /// The rest, at the depth it was found.
    pub extra: Extra,
}

impl<T> From<T> for Kept<T> {
    fn from(known: T) -> Self {
        Self {
            known,
            extra: Extra::new(),
        }
    }
}

impl<T> Deref for Kept<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.known
    }
}

impl<T> DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.known
    }
}

impl<T: Serialize> Serialize for Kept<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.extra.is_empty() {
            return self.known.serialize(s);
        }
        let mut value = serde_json::to_value(&self.known).map_err(S::Error::custom)?;
        merge(&mut value, &self.extra);
        value.serialize(s)
    }
}

impl<'de, T: DeserializeOwned + Serialize> Deserialize<'de> for Kept<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(d)?;
        let (known, is_whole) = read::<T>(&value).map_err(D::Error::custom)?;
        if is_whole {
            return Ok(known.into());
        }
        let mut whole = serde_json::to_value(&known).map_err(D::Error::custom)?;
        let extra = leftover(&value, &whole);
        merge(&mut whole, &extra);
        if loses(&value, &whole) {
            return Err(D::Error::custom("holds a field that cannot be kept"));
        }
        Ok(Self { known, extra })
    }
}

/// `value` as a `T`, and whether `T` has a place for all of it. Nearly always
/// it has, and then nobody needs to write it back to find what is left over.
fn read<T: DeserializeOwned>(value: &Value) -> serde_json::Result<(T, bool)> {
    let mut is_whole = true;
    let known = serde_ignored::deserialize(value, |_| is_whole = false)?;
    Ok((known, is_whole))
}

/// The members of `value` that `known` has no place for, at their depth.
fn leftover(value: &Value, known: &Value) -> Extra {
    let (Value::Object(value), Value::Object(known)) = (value, known) else {
        return Extra::new();
    };
    let rest = |name: &String, member: &Value| {
        let Some(known) = known.get(name) else {
            return Some(member.clone());
        };
        let rest = leftover(member, known);
        (!rest.is_empty()).then(|| rest.into_iter().collect())
    };
    value
        .iter()
        .filter_map(|(name, member)| Some((name.clone(), rest(name, member)?)))
        .collect()
}

/// Add `extra` to `value`. What is already there wins.
fn merge(value: &mut Value, extra: &Extra) {
    let Value::Object(fields) = value else {
        return;
    };
    for (name, rest) in extra {
        match (fields.get_mut(name), rest) {
            (None, _) => {
                fields.insert(name.clone(), rest.clone());
            }
            (Some(known @ Value::Object(_)), Value::Object(rest)) => {
                let rest = rest.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                merge(known, &rest);
            }
            (Some(_), _) => {}
        }
    }
}

/// Whether `known`, written in place of `value`, would leave out something
/// `value` holds.
fn loses(value: &Value, known: &Value) -> bool {
    match (value, known) {
        (Value::Object(value), Value::Object(known)) => value.iter().any(|(name, member)| {
            known
                .get(name)
                .is_none_or(|known_member| loses(member, known_member))
        }),
        (Value::Array(value), Value::Array(known)) => {
            value.len() != known.len() || value.iter().zip(known).any(|(a, b)| loses(a, b))
        }
        _ => false,
    }
}

/// The tags an enum's derived `Deserialize` accepts, asked of the derive
/// itself so no hand-kept list can fall behind the enum.
mod tags {
    use std::fmt;

    use serde::de::{DeserializeOwned, Deserializer, Visitor};

    /// Every tag of `T`; none if `T` is not an externally tagged enum.
    pub(super) fn of<T: DeserializeOwned>() -> &'static [&'static str] {
        T::deserialize(Ask).err().map_or(&[], |Tags(tags)| tags)
    }

    /// Answers `deserialize_enum` with the tags it was given.
    struct Ask;

    #[derive(Debug)]
    struct Tags(&'static [&'static str]);

    impl fmt::Display for Tags {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "one of {:?}", self.0)
        }
    }

    impl std::error::Error for Tags {}

    impl serde::de::Error for Tags {
        fn custom<M: fmt::Display>(_: M) -> Self {
            Self(&[])
        }
    }

    impl<'de> Deserializer<'de> for Ask {
        type Error = Tags;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Tags> {
            Err(Tags(&[]))
        }

        fn deserialize_enum<V: Visitor<'de>>(
            self,
            _: &'static str,
            tags: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Tags> {
            Err(Tags(tags))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str
            string bytes byte_buf option unit unit_struct newtype_struct seq
            tuple tuple_struct map struct identifier ignored_any
        }
    }
}
