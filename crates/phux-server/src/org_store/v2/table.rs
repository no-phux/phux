//! Every table as this build knows it, and the one way a row is written.
//!
//! Each row carries a checksum over its table's name and all of its columns,
//! so damage that still reads as something is found. It covers bytes and not
//! meaning: a field or a column a newer build wrote is as whole as any other.

use std::collections::BTreeMap;

use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OptionalExtension as _, Row, Transaction, params_from_iter};
use sha2::{Digest as _, Sha256};

use super::error::Error;

/// A table.
#[derive(Debug)]
pub(super) struct Def {
    pub(super) name: &'static str,
    /// Every column but the checksum, those that name a row first.
    pub(super) columns: &'static [&'static str],
    pub(super) keys: usize,
}

macro_rules! tables {
    ($($id:ident = $name:literal, $keys:literal of [$($column:literal),*];)*) => {
        $(pub(super) const $id: &Def =
            &Def { name: $name, columns: &[$($column),*], keys: $keys };)*
        pub(super) const ALL: &[&Def] = &[$($id),*];
    };
}

tables! {
    META = "meta", 1 of ["k", "v"];
    SESSIONS = "sessions", 1 of ["key", "name", "revision", "record"];
    TABS = "tabs", 1 of ["key", "session", "revision", "record"];
    BLOCKS = "blocks", 1 of
        ["key", "alias", "session", "creator", "flavor", "run_state", "revision", "record"];
    PAYLOADS = "payloads", 1 of
        ["block", "options_format", "options", "saved_format", "saved"];
    RUNS = "runs", 2 of ["block", "run", "at", "record"];
    CLOSES = "closes", 1 of ["close", "asked", "until", "record"];
    OWED = "owed", 2 of ["host", "block", "record"];
    STOPS = "stops", 2 of ["block", "run", "record"];
    HOSTS = "hosts", 1 of ["key", "label", "record"];
    EXTERNALS = "externals", 2 of ["creator", "external", "block", "closed", "record"];
    CALLERS = "callers", 1 of ["token_hash", "block", "record"];
    CREATORS = "creators", 1 of ["name", "generation", "seen_at", "declaration"];
    REGISTRATIONS = "registrations", 2 of ["creator", "generation", "proof_hash"];
    HOMES = "homes", 2 of ["block", "run", "began", "last"];
    RECEIPTS = "receipts", 1 of ["operation", "at", "receipt"];
    TOMBSTONES = "tombstones", 1 of ["key", "removed_at"];
    QUARANTINE = "quarantine", 1 of
        ["id", "source", "at", "reason", "record", "columns", "seen"];
    DATA = "data", 3 of ["at_kind", "at_key", "key", "value", "revision"];
}

impl Def {
    /// The condition that picks a row by its keys.
    fn named(&self) -> String {
        let keys: Vec<_> = self.columns[..self.keys]
            .iter()
            .map(|key| format!("{key} = ?"))
            .collect();
        keys.join(" AND ")
    }
}

/// Columns by name.
pub(super) type Cells<'s> = Vec<(&'s str, Value)>;

/// Bytes of a stored checksum.
const SUM_BYTES: usize = 8;

type Sum = [u8; SUM_BYTES];

/// What `cells` add up to. An empty column is left out, so a newer build can
/// add one without touching the rows that are there. Their order in the file
/// does not matter.
fn sum(def: &Def, cells: &Cells<'_>) -> Sum {
    let mut cells: Vec<_> = cells.iter().collect();
    cells.sort_by_key(|(name, _)| *name);
    let mut hash = Sha256::new();
    let mut add = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    };
    add(def.name.as_bytes());
    for (name, value) in cells {
        let (kind, bytes): (&[u8], &[u8]) = match value {
            Value::Null => continue,
            Value::Integer(number) => (b"integer", &number.to_be_bytes()),
            Value::Real(number) => (b"real", &number.to_be_bytes()),
            Value::Text(text) => (b"text", text.as_bytes()),
            Value::Blob(bytes) => (b"blob", bytes),
        };
        add(name.as_bytes());
        add(kind);
        add(bytes);
    }
    let mut sum = Sum::default();
    sum.copy_from_slice(&hash.finalize()[..SUM_BYTES]);
    sum
}

/// One row as it is stored.
#[derive(Debug, Clone)]
pub(super) struct Raw<'s> {
    pub(super) def: &'static Def,
    pub(super) rowid: i64,
    pub(super) cells: Cells<'s>,
    sum: Option<Sum>,
}

/// A whole row differs from its checksum in no bit. One whose checksum took
/// the damage differs in very few, which chance never does.
const FEW_BITS: u32 = 2;

impl<'s> Raw<'s> {
    fn read(row: &Row<'_>, def: &'static Def, names: &[&'s str]) -> Result<Self, Error> {
        let mut cells = Vec::with_capacity(names.len());
        for (at, name) in names.iter().enumerate() {
            cells.push((*name, owned(row.get_ref(at + 2)?)));
        }
        let sum = row.get_ref(1)?.as_blob().ok();
        Ok(Self {
            def,
            rowid: row.get(0)?,
            cells,
            sum: sum.and_then(|sum| sum.try_into().ok()),
        })
    }

    pub(super) fn is_whole(&self) -> bool {
        self.sum == Some(sum(self.def, &self.cells))
    }

    /// Whether `cells` are what was stored here, beyond doubt.
    pub(super) fn was(&self, cells: &Cells<'_>) -> bool {
        let right = u64::from_be_bytes(sum(self.def, cells));
        self.sum
            .is_some_and(|sum| (u64::from_be_bytes(sum) ^ right).count_ones() <= FEW_BITS)
    }

    pub(super) fn get(&self, column: &str) -> &Value {
        let found = self.cells.iter().find(|(name, _)| *name == column);
        found.map_or(&Value::Null, |(_, value)| value)
    }

    /// The columns before the text.
    pub(super) fn beside_text(&self) -> Vec<Value> {
        let names = self
            .def
            .columns
            .split_last()
            .map_or(&[][..], |(_, rest)| rest);
        names.iter().map(|name| self.get(name).clone()).collect()
    }

    /// These columns, with `values` for the first ones.
    pub(super) fn with(&self, values: Vec<Value>) -> Cells<'s> {
        let mut cells = self.cells.clone();
        for (name, value) in self.def.columns.iter().zip(values) {
            if let Some(cell) = cells.iter_mut().find(|(known, _)| known == name) {
                cell.1 = value;
            }
        }
        cells
    }
}

/// Text that is not UTF-8 was written by nobody; its bytes are kept.
fn owned(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::Integer(number),
        ValueRef::Real(number) => Value::Real(number),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).map_or_else(
            |_| Value::Blob(bytes.to_vec()),
            |text| Value::Text(text.to_owned()),
        ),
        ValueRef::Blob(bytes) => Value::Blob(bytes.to_vec()),
    }
}

/// The columns of the file this build does not know, by table.
#[derive(Debug, Default)]
pub(super) struct Shape(BTreeMap<&'static str, Vec<String>>);

impl Shape {
    pub(super) fn read(conn: &Connection) -> Result<Self, Error> {
        Self::of(conn, ALL)
    }

    /// Of some tables only, for a file that may not have the others.
    pub(super) fn of(conn: &Connection, defs: &[&'static Def]) -> Result<Self, Error> {
        let mut unknown = BTreeMap::new();
        for def in defs {
            let mut statement = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
            let names = statement.query_map([def.name], |row| row.get(0))?;
            let names = names.collect::<Result<Vec<String>, _>>()?;
            let missing = def.columns.iter().chain(&["sum"]);
            if let Some(gone) = missing.into_iter().find(|c| !names.iter().any(|n| n == *c)) {
                return Err(Error::damaged(format!("{} has no {gone}", def.name)));
            }
            let is_known = |name: &String| def.columns.contains(&name.as_str()) || name == "sum";
            let names: Vec<_> = names.into_iter().filter(|name| !is_known(name)).collect();
            if !names.is_empty() {
                unknown.insert(def.name, names);
            }
        }
        Ok(Self(unknown))
    }

    fn unknown(&self, def: &Def) -> &[String] {
        self.0.get(def.name).map_or(&[], Vec::as_slice)
    }

    fn select(&self, def: &Def) -> (Vec<&str>, String) {
        let unknown = self.unknown(def).iter().map(String::as_str);
        let names: Vec<_> = def.columns.iter().copied().chain(unknown).collect();
        let list: Vec<_> = names.iter().map(|name| quoted(name)).collect();
        let sql = format!("SELECT rowid, sum, {} FROM {}", list.join(", "), def.name);
        (names, sql)
    }

    /// Every row of a table.
    pub(super) fn each<'s>(
        &'s self,
        conn: &Connection,
        def: &'static Def,
        mut take: impl FnMut(Raw<'s>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let (names, sql) = self.select(def);
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            take(Raw::read(row, def, &names)?)?;
        }
        Ok(())
    }

    /// The row with these keys.
    pub(super) fn one(
        &self,
        conn: &Connection,
        def: &'static Def,
        keys: &[Value],
    ) -> Result<Option<Raw<'_>>, Error> {
        let (names, sql) = self.select(def);
        let sql = format!("{sql} WHERE {}", def.named());
        let mut statement = conn.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(keys))?;
        let row = rows.next()?;
        row.map(|row| Raw::read(row, def, &names)).transpose()
    }

    /// A number that the store keeps of itself, if it is there.
    pub(super) fn number(&self, conn: &Connection, key: &str) -> Result<Option<u64>, Error> {
        let row = self.one(conn, META, &[Value::Text(key.to_owned())])?;
        Ok(row.and_then(|raw| match raw.get("v") {
            Value::Blob(bytes) => bytes.as_slice().try_into().ok().map(u64::from_be_bytes),
            _ => None,
        }))
    }

    /// Write a row in place of any with its keys: `values` for the columns
    /// this build knows, and for the rest what is there.
    pub(super) fn put(
        &self,
        tx: &Transaction<'_>,
        def: &'static Def,
        values: Vec<Value>,
    ) -> Result<(), Error> {
        let known = def.columns.iter().copied();
        let there = match self.unknown(def) {
            [] => None,
            _ => self.one(tx, def, &values[..def.keys])?,
        };
        let mut cells: Cells<'_> = known.zip(values).collect();
        if let Some(there) = there {
            let kept = there.cells.into_iter();
            cells.extend(kept.filter(|(name, _)| !def.columns.contains(name)));
        }
        let names: Vec<_> = cells.iter().map(|(name, _)| quoted(name)).collect();
        let changed: Vec<_> = names[def.keys..]
            .iter()
            .map(|name| format!("{name} = excluded.{name}, "))
            .collect();
        let sql = format!(
            "INSERT INTO {} ({}, sum) VALUES ({}?)
             ON CONFLICT({}) DO UPDATE SET {}sum = excluded.sum",
            def.name,
            names.join(", "),
            "?, ".repeat(names.len()),
            names[..def.keys].join(", "),
            changed.concat(),
        );
        execute(tx, &sql, def, cells, None)
    }
}

/// Put these columns in the row that is there, whatever its keys were.
pub(super) fn rewrite(tx: &Transaction<'_>, raw: &Raw<'_>, cells: Cells<'_>) -> Result<(), Error> {
    let set: String = cells.iter().fold(String::new(), |all, (name, _)| {
        all + &quoted(name) + " = ?, "
    });
    let sql = format!("UPDATE {} SET {set}sum = ? WHERE rowid = ?", raw.def.name);
    execute(tx, &sql, raw.def, cells, Some(raw.rowid))
}

fn execute(
    tx: &Transaction<'_>,
    sql: &str,
    def: &Def,
    cells: Cells<'_>,
    rowid: Option<i64>,
) -> Result<(), Error> {
    let sum = Value::Blob(sum(def, &cells).to_vec());
    let values = cells.into_iter().map(|(_, value)| value);
    let values = values.chain([sum]).chain(rowid.map(Value::Integer));
    tx.prepare_cached(sql)?.execute(params_from_iter(values))?;
    Ok(())
}

/// Whether the indexes of a table can be built from its rows. They can't when
/// damage gave two rows the same key or number.
pub(super) fn build_indexes(tx: &Transaction<'_>, def: &Def) -> Result<bool, Error> {
    match tx.execute_batch(&format!("REINDEX {}", def.name)) {
        Err(error) if is_taken(&error) => Ok(false),
        built => Ok(built.map(|()| true)?),
    }
}

fn is_taken(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
}

/// Empty a table and its indexes, whatever state those are in.
pub(super) fn clear(tx: &Transaction<'_>, def: &Def) -> Result<(), Error> {
    tx.execute_batch(&format!("DELETE FROM {}", def.name))?;
    Ok(())
}

/// Put a row where it was, as `cells` or as it is. `false` when another row
/// has its key or number.
pub(super) fn put_back(
    tx: &Transaction<'_>,
    raw: &Raw<'_>,
    cells: Option<Cells<'_>>,
) -> Result<bool, Error> {
    let sum = cells
        .as_ref()
        .map_or(raw.sum, |cells| Some(sum(raw.def, cells)));
    let cells = cells.unwrap_or_else(|| raw.cells.clone());
    let names: String = cells.iter().map(|(name, _)| quoted(name) + ", ").collect();
    let sql = format!(
        "INSERT INTO {} ({names}sum, rowid) VALUES ({}?, ?)",
        raw.def.name,
        "?, ".repeat(cells.len()),
    );
    let values = cells.into_iter().map(|(_, value)| value);
    let sum = Value::Blob(sum.unwrap_or_default().to_vec());
    let values = values.chain([sum, Value::Integer(raw.rowid)]);
    match tx.prepare_cached(&sql)?.execute(params_from_iter(values)) {
        Err(error) if is_taken(&error) => Ok(false),
        put => Ok(put.map(|_| true)?),
    }
}

/// Remove the row with these keys.
pub(super) fn drop(tx: &Transaction<'_>, def: &Def, keys: &[Value]) -> Result<(), Error> {
    let sql = format!("DELETE FROM {} WHERE {}", def.name, def.named());
    tx.prepare_cached(&sql)?.execute(params_from_iter(keys))?;
    Ok(())
}

/// Remove this very row, whatever its keys.
pub(super) fn drop_raw(tx: &Transaction<'_>, raw: &Raw<'_>) -> Result<(), Error> {
    let sql = format!("DELETE FROM {} WHERE rowid = ?1", raw.def.name);
    tx.prepare_cached(&sql)?.execute([raw.rowid])?;
    Ok(())
}

pub(super) fn has(tx: &Connection, def: &Def, keys: &[Value]) -> Result<bool, Error> {
    let sql = format!("SELECT 1 FROM {} WHERE {}", def.name, def.named());
    let mut statement = tx.prepare_cached(&sql)?;
    let found = statement.query_row(params_from_iter(keys), |_| Ok(()));
    Ok(found.optional()?.is_some())
}

/// A name a newer build chose may be anything.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
