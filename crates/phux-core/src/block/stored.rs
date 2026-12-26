//! How a row becomes text and comes back.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

use serde::de::{DeserializeOwned, DeserializeSeed, Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Error;

/// Most levels of JSON nesting in a stored row.
///
/// The deepest tab takes 130; the rest is room for a request that holds one
/// and for unknown fields. It bounds the stack every recursive read of a row
/// needs, whoever wrote the file.
pub const MAX_ROW_NESTING: usize = 256;

/// A row as text that [`read_row`] accepts.
///
/// # Errors
///
/// When it nests past [`MAX_ROW_NESTING`]. An unknown field can take a row
/// close to that by itself, so refuse the edit whose row this refuses, before
/// committing any of it.
pub fn write_row<T: Serialize>(row: &T) -> Result<String, Error> {
    let text = serde_json::to_string(row)?;
    scan(&text)?;
    Ok(text)
}

/// Read a row [`write_row`] wrote.
///
/// Rows that hold a layout must be read here and not with
/// [`serde_json::from_str`], whose own nesting limit refuses tabs of about
/// 60 levels.
///
/// # Errors
///
/// When the text is not a `T`, nests past [`MAX_ROW_NESTING`], or repeats a
/// key inside one object, at any depth: which of the two was meant is
/// anyone's guess.
pub fn read_row<T: DeserializeOwned>(text: &str) -> Result<T, Error> {
    scan(text)?;
    let mut reader = unbounded(text);
    T::deserialize(&mut reader)
}

/// Check a whole document's nesting and keys before anything trusts it.
fn scan(text: &str) -> Result<(), Error> {
    let mut reader = unbounded(text);
    Scan(MAX_ROW_NESTING).deserialize(&mut reader)?;
    reader.end()
}

/// A reader without `serde_json`'s nesting limit. Only for [`scan`], which
/// has its own, and for text it has passed.
fn unbounded(text: &str) -> serde_json::Deserializer<serde_json::de::StrRead<'_>> {
    let mut reader = serde_json::Deserializer::from_str(text);
    reader.disable_recursion_limit();
    reader
}

/// A key, copied only when it is written with escapes.
#[derive(Deserialize)]
struct Name<'a>(#[serde(borrow)] Cow<'a, str>);

/// Reads one value and keeps nothing. Holds how many levels may still open.
#[derive(Clone, Copy)]
struct Scan(usize);

impl Scan {
    fn inside<E: serde::de::Error>(self) -> Result<Self, E> {
        let left = self.0.checked_sub(1);
        left.map(Self)
            .ok_or_else(|| E::custom(format_args!("nests past {MAX_ROW_NESTING} levels")))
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
        while let Some(Name(name)) = fields.next_key()? {
            if seen.contains(&name) {
                return Err(A::Error::custom(format_args!("repeats {name:?}")));
            }
            seen.insert(name);
            fields.next_value_seed(inside)?;
        }
        Ok(())
    }
}
