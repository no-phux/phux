//! Values kept for plugins. Not part of the model, and not a receipt.
//!
//! A row goes with its session, tab or block: the same transaction that
//! removes that place removes its rows. A fixed cost on each row keeps an
//! empty value from being free.

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::error::Error;
use super::rows::integer;
use super::table::{self, Shape};
use crate::org_store::v2::Store;

/// Most bytes in a key.
pub(super) const MAX_KEY: usize = 256;
/// Most bytes in a value.
pub(super) const MAX_VALUE: usize = 64 * 1024;
/// Most bytes, key + value + [`ROW_COST`], under one place.
pub(super) const MAX_PLACE: usize = 1024 * 1024;
/// Most bytes under the whole host.
pub(super) const MAX_HOST: usize = 16 * 1024 * 1024;
/// Counted for each row, so an empty value is not free.
pub(super) const ROW_COST: usize = 64;

/// What the store calls the last revision that it gave.
const REVISION: &str = "data_revision";
/// What the keys of the server's own values begin with. Nobody else reads or
/// writes them.
pub(super) const RESERVED: &str = "phux.";

/// A value and the revision it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The bytes.
    pub value: Vec<u8>,
    /// Its revision. A later one is greater, and none ever comes back, not
    /// even for a key that was removed.
    pub revision: u64,
}

/// Why a write was not stored. The store is unchanged.
#[derive(Debug, thiserror::Error)]
pub enum Refuse {
    /// The key or the value is over its limit, or the place or the host is.
    #[error("{0}")]
    Bound(&'static str),
    /// The key begins with `phux.`.
    #[error("a key beginning with phux. is the server's")]
    Reserved,
    /// `expected` is not the revision it has now. `0` means it is not there.
    #[error("it is at revision {current}")]
    Stale {
        /// The revision it has now. `0` means it is not there.
        current: u64,
    },
    /// The store could not be read or written. Nothing was changed.
    #[error(transparent)]
    Store(Error),
}

impl From<Error> for Refuse {
    fn from(error: Error) -> Self {
        Self::Store(error)
    }
}

impl From<rusqlite::Error> for Refuse {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.into())
    }
}

/// Remove every value that belongs to this place. In the transaction that
/// removes the place.
pub(super) fn drop_at(tx: &Transaction<'_>, kind: &str, at: &[u8]) -> Result<(), Error> {
    tx.prepare_cached("DELETE FROM data WHERE at_kind = ?1 AND at_key = ?2")?
        .execute(params![kind, at])?;
    Ok(())
}

impl Store {
    /// The value at `key`, or nothing if it is not there. One of the server's
    /// own is not there for whoever asks this way.
    pub fn data_get(&self, kind: &str, at: &[u8], key: &str) -> Result<Option<Kept>, Error> {
        if key.starts_with(RESERVED) {
            return Ok(None);
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT value, revision FROM data
             WHERE at_kind = ?1 AND at_key = ?2 AND key = ?3",
        )?;
        let row = statement
            .query_row(params![kind, at, key], |row| {
                Ok(Kept {
                    value: row.get(0)?,
                    revision: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                })
            })
            .optional()?;
        Ok(row)
    }

    /// Every value whose key starts with `prefix`, in key order. The match is
    /// the bytes of the key, not a case-folded pattern. The server's own values
    /// are left out.
    pub fn data_prefix(
        &self,
        kind: &str,
        at: &[u8],
        prefix: &str,
    ) -> Result<Vec<(String, Kept)>, Error> {
        let mut statement = self.conn.prepare_cached(
            "SELECT key, value, revision FROM data
             WHERE at_kind = ?1 AND at_key = ?2 AND key >= ?3
             ORDER BY key",
        )?;
        let rows = statement.query_map(params![kind, at, prefix], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Kept {
                    value: row.get(1)?,
                    revision: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                },
            ))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (key, kept) = row?;
            if !key.starts_with(prefix) {
                break;
            }
            if key.starts_with(RESERVED) {
                continue;
            }
            found.push((key, kept));
        }
        Ok(found)
    }

    /// Write `value`, or remove the key when `value` is absent.
    ///
    /// `expected` of `Some(0)` is a key that is not there. `None` does not
    /// check. A miss returns the revision it has now.
    pub fn data_put(
        &mut self,
        kind: &str,
        at: &[u8],
        key: &str,
        value: Option<&[u8]>,
        expected: Option<u64>,
    ) -> Result<u64, Refuse> {
        if key.starts_with(RESERVED) {
            return Err(Refuse::Reserved);
        }
        if key.len() > MAX_KEY {
            return Err(Refuse::Bound("a key is at most 256 bytes"));
        }
        if value.is_some_and(|value| value.len() > MAX_VALUE) {
            return Err(Refuse::Bound("a value is at most 64 KiB"));
        }
        let (shape, tx) = self.begin()?;
        let current = one(&tx, kind, at, key)?;
        let now = current.as_ref().map_or(0, |kept| kept.revision);
        if let Some(expected) = expected
            && expected != now
        {
            return Err(Refuse::Stale { current: now });
        }
        let old = current.as_ref().map_or(0, |kept| cost(key, &kept.value));
        let new = value.map_or(0, |value| cost(key, value));
        fit(&tx, kind, at, old, new)?;
        let revision = match value {
            None => {
                if current.is_some() {
                    drop_key(&tx, kind, at, key)?;
                }
                0
            }
            Some(value) => {
                let revision = next_revision(shape, &tx)?;
                put(shape, &tx, kind, at, key, value, revision)?;
                revision
            }
        };
        tx.commit()?;
        Ok(revision)
    }
}

/// One counter for all of the store.
pub(super) fn next_revision(shape: &Shape, tx: &Transaction<'_>) -> Result<u64, Error> {
    let next = shape.number(tx, REVISION)?.unwrap_or(0).saturating_add(1);
    let value = rusqlite::types::Value::Blob(next.to_be_bytes().to_vec());
    let key = rusqlite::types::Value::Text(REVISION.to_owned());
    shape.put(tx, table::META, vec![key, value])?;
    Ok(next)
}

pub(super) fn one(
    tx: &Connection,
    kind: &str,
    at: &[u8],
    key: &str,
) -> Result<Option<Kept>, Refuse> {
    let mut statement = tx.prepare_cached(
        "SELECT value, revision FROM data
         WHERE at_kind = ?1 AND at_key = ?2 AND key = ?3",
    )?;
    let row = statement
        .query_row(params![kind, at, key], |row| {
            Ok(Kept {
                value: row.get(0)?,
                revision: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            })
        })
        .optional()?;
    Ok(row)
}

pub(super) fn put(
    shape: &Shape,
    tx: &Transaction<'_>,
    kind: &str,
    at: &[u8],
    key: &str,
    value: &[u8],
    revision: u64,
) -> Result<(), Refuse> {
    let values = vec![
        rusqlite::types::Value::Text(kind.to_owned()),
        rusqlite::types::Value::Blob(at.to_vec()),
        rusqlite::types::Value::Text(key.to_owned()),
        rusqlite::types::Value::Blob(value.to_vec()),
        integer(revision),
    ];
    shape.put(tx, table::DATA, values)?;
    Ok(())
}

pub(super) fn drop_key(
    tx: &Transaction<'_>,
    kind: &str,
    at: &[u8],
    key: &str,
) -> Result<(), Refuse> {
    tx.prepare_cached("DELETE FROM data WHERE at_kind = ?1 AND at_key = ?2 AND key = ?3")?
        .execute(params![kind, at, key])?;
    Ok(())
}

const fn cost(key: &str, value: &[u8]) -> usize {
    key.len()
        .saturating_add(value.len())
        .saturating_add(ROW_COST)
}

fn fit(tx: &Transaction<'_>, kind: &str, at: &[u8], old: usize, new: usize) -> Result<(), Refuse> {
    let place = sum(tx, Some((kind, at)))?
        .saturating_sub(old)
        .saturating_add(new);
    if place > MAX_PLACE {
        return Err(Refuse::Bound("a place holds at most 1 MiB"));
    }
    let host = sum(tx, None)?.saturating_sub(old).saturating_add(new);
    if host > MAX_HOST {
        return Err(Refuse::Bound("the host holds at most 16 MiB"));
    }
    Ok(())
}

fn sum(tx: &Transaction<'_>, place: Option<(&str, &[u8])>) -> Result<usize, Refuse> {
    let sql = match place {
        Some(_) => {
            "SELECT COALESCE(SUM(LENGTH(key) + LENGTH(value) + ?3), 0)
             FROM data WHERE at_kind = ?1 AND at_key = ?2"
        }
        None => "SELECT COALESCE(SUM(LENGTH(key) + LENGTH(value) + ?1), 0) FROM data",
    };
    let counted = i64::try_from(ROW_COST).unwrap_or(i64::MAX);
    let total: i64 = match place {
        Some((kind, at)) => tx.query_row(sql, params![kind, at, counted], |row| row.get(0)),
        None => tx.query_row(sql, params![counted], |row| row.get(0)),
    }
    .map_err(Error::from)?;
    Ok(usize::try_from(total).unwrap_or(usize::MAX))
}
