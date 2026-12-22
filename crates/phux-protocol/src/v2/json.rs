//! Records inside messages: JSON, in exactly the shape a store keeps.
//!
//! They come from peers, so they are read under the bounds a store reads its
//! own rows with. Nothing sent per key or per chunk is a record.

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::de::{DeserializeOwned, DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserializer, Serialize};
use serde_json::{Error, Value};

use super::fault::Fault;
use super::open::loses;

/// Most levels of JSON nesting in a record: what a store accepts in a row.
pub const MAX_NESTING: usize = 256;

/// A record that is a whole field of a message.
pub trait Record: Serialize + DeserializeOwned + JsonSchema {
    /// Its name in the schema.
    const NAME: &'static str;
    /// Whether it asks for something. A request is refused if any part of it
    /// is unknown here; anything else keeps the unknown part.
    const IS_REQUEST: bool;
}

/// Name each record and say whether it is a `request` or a `row`.
macro_rules! records {
    ($($kind:ident $name:ident;)*) => {$(
        impl $crate::v2::json::Record for $name {
            const NAME: &'static str = stringify!($name);
            const IS_REQUEST: bool = $crate::v2::json::records!(@$kind);
        }
    )*};
    (@request) => { true };
    (@row) => { false };
}
pub(super) use records;

/// `record` as text [`read`] accepts.
pub(super) fn write<T: Record>(record: &T) -> Result<Vec<u8>, Fault> {
    let bytes = serde_json::to_vec(record).map_err(|e| fault::<T>(&e))?;
    scan(&bytes).map_err(|e| fault::<T>(&e))?;
    Ok(bytes)
}

/// Check that `bytes` are JSON within the bounds of a record.
pub(super) fn check<T: Record>(bytes: &[u8]) -> Result<(), Fault> {
    scan(bytes).map_err(|e| fault::<T>(&e))
}

/// Read a record.
///
/// Text that nests past [`MAX_NESTING`] or repeats a key, at any depth, is
/// damage: which of two values was meant is anyone's guess.
pub(super) fn read<T: Record>(bytes: &[u8]) -> Result<T, Fault> {
    scan(bytes).map_err(|e| fault::<T>(&e))?;
    let record: T = parse(bytes).map_err(|e| fault::<T>(&e))?;
    if T::IS_REQUEST {
        let sent: Value = parse(bytes).map_err(|e| fault::<T>(&e))?;
        let known = serde_json::to_value(&record).map_err(|e| fault::<T>(&e))?;
        if loses(&sent, &known) {
            return Err(Fault::unknown("a field in", T::NAME));
        }
    }
    Ok(record)
}

/// `serde`'s own words for a choice or a field it was not told about.
fn fault<T: Record>(error: &Error) -> Fault {
    let why = error.to_string();
    if why.starts_with("unknown variant") || why.starts_with("unknown field") {
        return Fault::Unknown {
            what: T::NAME,
            value: why,
        };
    }
    Fault::damaged(T::NAME, why)
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    let mut reader = unbounded(bytes);
    let value = T::deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

/// Check nesting and keys before anything trusts the text.
fn scan(bytes: &[u8]) -> Result<(), Error> {
    let mut reader = unbounded(bytes);
    Scan(MAX_NESTING).deserialize(&mut reader)?;
    reader.end()
}

/// A reader without `serde_json`'s nesting limit, which refuses tabs of about
/// 60 levels. Only for [`scan`], which has its own, and what it has passed.
fn unbounded(bytes: &[u8]) -> serde_json::Deserializer<serde_json::de::SliceRead<'_>> {
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    reader.disable_recursion_limit();
    reader
}

/// Reads one value and keeps nothing. Holds how many levels may still open.
#[derive(Clone, Copy)]
struct Scan(usize);

impl Scan {
    fn inside<E: serde::de::Error>(self) -> Result<Self, E> {
        let left = self.0.checked_sub(1);
        left.map(Self)
            .ok_or_else(|| E::custom(format_args!("nests past {MAX_NESTING} levels")))
    }
}

impl<'de> DeserializeSeed<'de> for Scan {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Scan {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        let inside = self.inside()?;
        while items.next_element_seed(inside)?.is_some() {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> Result<(), A::Error> {
        let inside = self.inside()?;
        let mut seen = BTreeSet::new();
        while let Some(name) = fields.next_key::<String>()? {
            if !seen.insert(name.clone()) {
                return Err(A::Error::custom(format_args!("repeats {name:?}")));
            }
            fields.next_value_seed(inside)?;
        }
        Ok(())
    }
}
