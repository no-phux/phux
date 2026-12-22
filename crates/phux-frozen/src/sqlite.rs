//! Frozen SQLite stores: a fixture is the SQL that rebuilds one.
//!
//! `tests/fixtures/frozen/<name>/0001.sql` holds the schema, then every row
//! in the order it was written, one `INSERT` a line, so it reads and diffs
//! like text and `execute_batch` rebuilds it. A test rebuilds each fixture
//! ([`Fixture::restore`]), opens it with the real store, and holds what that
//! store then has to the fixture ([`Store::keeps`]). The newest fixture must
//! also be exactly what this image writes ([`Store::is_newest`]).

use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value, json};

use super::{
    BLESS_ENV, Fields, blessed, blessing, crate_dir, fixture_paths, lost_values, unexercised,
    unfilled,
};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// One persisted SQLite store.
#[derive(Debug)]
pub struct Store<'a> {
    name: &'a str,
    dir: PathBuf,
}

/// One fixture: its file name and its SQL.
#[derive(Debug)]
pub struct Fixture {
    /// Such as `0001.sql`.
    pub name: String,
    /// The statements that rebuild it.
    pub sql: String,
}

impl<'a> Store<'a> {
    /// The store whose fixtures are in `tests/fixtures/frozen/<name>/`.
    #[must_use]
    pub fn new(name: &'a str) -> Self {
        let dir = crate_dir().join("tests/fixtures/frozen").join(name);
        Self { name, dir }
    }

    /// Every fixture, oldest first.
    ///
    /// # Errors
    /// A fixture that cannot be read.
    pub fn fixtures(&self) -> Outcome<Vec<Fixture>> {
        let paths = fixture_paths(&self.dir);
        assert!(!paths.is_empty(), "{}: no frozen fixtures", self.name);
        paths
            .into_iter()
            .map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                Ok(Fixture {
                    name: name.into_owned(),
                    sql: std::fs::read_to_string(&path)?,
                })
            })
            .collect()
    }

    /// Require every value of `fixture` in the store `sql` describes.
    /// Added columns, tables and JSON fields are allowed.
    ///
    /// # Errors
    /// SQL that does not run.
    pub fn keeps(&self, fixture: &Fixture, sql: &str) -> Outcome<()> {
        let mut lost = Vec::new();
        lost_values(&rows(&fixture.sql)?, &rows(sql)?, "", &mut lost);
        assert!(
            lost.is_empty(),
            "{}/{}: a released image's values are lost: {lost:?}",
            self.name,
            fixture.name
        );
        Ok(())
    }

    /// Require the newest fixture to be `sql`, byte for byte, and to give
    /// every table a row and every field it holds a value, except
    /// `unwritten`: paths such as `table.column` that no released image
    /// writes. With `PHUX_BLESS_FROZEN=<name>`, write `sql` as the next
    /// fixture instead, and fail.
    ///
    /// # Errors
    /// A fixture that cannot be read or written, or SQL that does not run.
    pub fn is_newest(&self, sql: &str, unwritten: &[&str]) -> Outcome<()> {
        if blessing(self.name) {
            let next = fixture_paths(&self.dir).len() + 1;
            std::fs::create_dir_all(&self.dir)?;
            let next = self.dir.join(format!("{next:04}.sql"));
            std::fs::write(&next, sql)?;
            blessed(&next);
        }
        let newest = self.fixtures()?.pop().ok_or("no fixture")?;
        let differs = newest.sql.lines().zip(sql.lines()).find(|(a, b)| a != b);
        assert!(
            newest.sql == sql,
            "{}/{} is no longer what this image writes; freeze the change in a new fixture \
             ({BLESS_ENV}={}). First difference (frozen, written): {differs:#?}",
            self.name,
            newest.name,
            self.name,
        );
        let mut empty = unexercised(&rows(sql)?);
        empty.retain(|path| !unwritten.contains(&path.as_str()));
        assert!(
            empty.is_empty(),
            "{}/{} leaves these unexercised: {empty:?}",
            self.name,
            newest.name
        );
        Ok(())
    }

    /// Require the newest fixture to fill every field of `types`, except
    /// `unwritten`.
    ///
    /// # Errors
    /// A fixture that cannot be read, or SQL that does not run.
    pub fn fills(&self, types: &[Fields], unwritten: &[&str]) -> Outcome<()> {
        let newest = self.fixtures()?.pop().ok_or("no fixture")?;
        let empty = unfilled(&rows(&newest.sql)?, types, unwritten);
        assert!(
            empty.is_empty(),
            "{}/{} does not fill these stored fields: {empty:?}",
            self.name,
            newest.name
        );
        Ok(())
    }
}

impl Fixture {
    /// Rebuild the store at `path`, which must not exist.
    ///
    /// # Errors
    /// SQL that does not run.
    pub fn restore(&self, path: &Path) -> Outcome<()> {
        load(&Connection::open(path)?, &self.sql)
    }
}

/// Run a dump's statements. Rows come in table order, not in the order
/// foreign keys need, so those are checked at the end.
fn load(conn: &Connection, sql: &str) -> Outcome<()> {
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    conn.execute_batch(sql)?;
    let dangling = conn
        .prepare("PRAGMA foreign_key_check")?
        .query([])?
        .next()?
        .is_some();
    assert!(!dangling, "a row names a missing parent");
    Ok(())
}

/// The SQL that rebuilds the store at `path`: its version, its schema, and
/// its rows in the order they were first written.
///
/// # Errors
/// A store that cannot be read.
pub fn dump(path: &Path) -> Outcome<String> {
    let conn = Connection::open(path)?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let mut out = format!("PRAGMA user_version = {version};\n");
    let mut statement = conn.prepare(
        "SELECT sql FROM sqlite_master
         WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' ORDER BY rowid",
    )?;
    for sql in statement.query_map([], |row| row.get::<_, String>(0))? {
        out.push_str(&sql?);
        out.push_str(";\n");
    }
    for table in tables(&conn)? {
        let values: Vec<String> = columns(&conn, &table)?
            .iter()
            .map(|column| format!("quote(\"{column}\")"))
            .collect();
        let select = format!(
            "SELECT {} FROM \"{table}\" ORDER BY rowid",
            values.join(" || ', ' || ")
        );
        for row in conn
            .prepare(&select)?
            .query_map([], |row| row.get::<_, String>(0))?
        {
            writeln!(out, "INSERT INTO {table} VALUES ({});", row?)?;
        }
    }
    Ok(out)
}

fn tables(conn: &Connection) -> Outcome<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY rowid",
    )?;
    let names = statement.query_map([], |row| row.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

fn columns(conn: &Connection, table: &str) -> Outcome<Vec<String>> {
    let mut statement = conn.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
    let names = statement.query_map([table], |row| row.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

/// Every table's rows as JSON, with JSON text parsed, for comparison.
fn rows(sql: &str) -> Outcome<Value> {
    let conn = Connection::open_in_memory()?;
    load(&conn, sql)?;
    let mut out = Map::new();
    for table in tables(&conn)? {
        let names = columns(&conn, &table)?;
        let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))?;
        let mut cursor = statement.query([])?;
        let mut rows = Vec::new();
        while let Some(row) = cursor.next()? {
            let mut fields = Map::new();
            for (index, name) in names.iter().enumerate() {
                fields.insert(name.clone(), field(row.get_ref(index)?)?);
            }
            rows.push(Value::Object(fields));
        }
        out.insert(table, Value::Array(rows));
    }
    Ok(Value::Object(out))
}

fn field(value: ValueRef<'_>) -> Outcome<Value> {
    Ok(match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => {
            let text = std::str::from_utf8(text)?;
            let parsed = if text.starts_with(['{', '[']) {
                serde_json::from_str(text).ok()
            } else {
                None
            };
            parsed.unwrap_or_else(|| json!(text))
        }
        ValueRef::Blob(bytes) => json!(format!("{bytes:02x?}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASED: &str = "PRAGMA user_version = 1;\n\
        CREATE TABLE pane (key BLOB PRIMARY KEY, record TEXT NOT NULL);\n\
        INSERT INTO pane VALUES (X'0A', '{\"name\":\"it''s\",\"size\":2}');\n";

    fn fixture() -> Fixture {
        Fixture {
            name: "0001.sql".to_owned(),
            sql: RELEASED.to_owned(),
        }
    }

    #[test]
    fn a_restored_fixture_dumps_as_itself() -> Outcome<()> {
        let dir = std::env::temp_dir().join(format!("phux-frozen-sqlite-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("store.sqlite3");
        fixture().restore(&path)?;
        assert_eq!(dump(&path)?, RELEASED);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn an_added_field_and_column_keep_every_released_value() -> Outcome<()> {
        let grown = "CREATE TABLE pane (key BLOB PRIMARY KEY, record TEXT NOT NULL, added TEXT);\n\
            INSERT INTO pane VALUES (X'0A', '{\"new\":1,\"name\":\"it''s\",\"size\":2}', NULL);\n";
        Store::new("pane").keeps(&fixture(), grown)
    }

    #[test]
    #[should_panic(expected = ".pane[0].record.size")]
    fn a_renamed_json_field_is_a_loss() {
        let renamed = RELEASED.replace("size", "cells");
        assert!(Store::new("pane").keeps(&fixture(), &renamed).is_ok());
    }
}
