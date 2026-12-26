//! What is converted: 1.x records that fit together, and what is beside them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use phux_core::{
    Arrangement, Authority, AuthorityId, InstanceId, OperationId, Org, Resource, ResourceKey,
    Session, SessionKey, Stamp,
};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde_json::Value;

use super::Error;
use super::report::Note;
use crate::org_store::v1::{self, Stored};
use crate::org_store::v2::Claimed;
use crate::org_store::{SCHEMA_VERSION, decode_row};

/// 1.x records to convert.
#[derive(Debug, Clone)]
pub struct Old {
    pub(super) org: Org,
    /// Resources a later 1.x wrote and this build only knows in part. In
    /// `org` they are plain terminals that can't be started.
    pub(super) strange: BTreeMap<ResourceKey, Strange>,
    pub(super) live: Live,
    /// Rows a store has under a wrong key.
    pub(super) misfiled: Vec<Note>,
    pub(super) claimed: Vec<Claimed>,
    pub(super) journal_seq: u64,
    pub(super) from: Source,
}

/// Where records came from, for the report.
#[derive(Debug, Clone)]
pub struct Source {
    /// Which server, and when.
    pub what: String,
    /// Where its 1.x files are.
    pub files: PathBuf,
}

/// What only the server that runs knows.
#[derive(Debug, Clone, Default)]
pub struct Live {
    /// The number of everything that has one.
    pub numbers: BTreeMap<ResourceKey, u32>,
    /// The number the next pane would have got. None when the server was not
    /// asked: then some are skipped.
    pub next: Option<u32>,
    /// What was closed and can still be brought back.
    pub closing: BTreeSet<ResourceKey>,
    /// Tags of panes, by the number they have. The value is the JSON array
    /// 1.x stores under `phux.tags/v1`. A cold store has none: tags are not
    /// written in it.
    pub tags: BTreeMap<u32, Vec<u8>>,
}

/// What a later 1.x said about a resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Strange {
    /// It is of this kind, and its whole row is this.
    Kind { kind: String, row: String },
    /// It starts like this.
    Launch(String),
}

impl Old {
    /// The records of a live 1.x server.
    #[must_use]
    pub fn of(org: &Org, journal_seq: u64, live: Live, from: Source) -> Self {
        let claimed = org.receipts().map(|receipt| Claimed {
            operation: receipt.operation,
            at: receipt.at,
        });
        let mut claimed: Vec<_> = claimed.collect();
        // As a store has them.
        claimed.sort_unstable_by_key(|claimed| (claimed.at, claimed.operation));
        Self {
            claimed,
            org: org.clone(),
            strange: BTreeMap::new(),
            live,
            misfiled: Vec::new(),
            journal_seq,
            from,
        }
    }

    /// The records in `copy`, a snapshot of a 1.x store. It is only read.
    ///
    /// Never the store itself, which is refused: SQLite makes files beside
    /// it, the server that has it may be writing, and what it wrote last is
    /// not in the file.
    ///
    /// # Errors
    ///
    /// [`Error`] when a 1.x server would refuse the store too. A resource
    /// only a later 1.x knows is no error.
    pub fn read(copy: &Path, from: Source) -> Result<Self, Error> {
        if is_in_use(copy)? {
            return Err(Error::NotACopy);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(copy, flags)?;
        let schema = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if schema != SCHEMA_VERSION {
            return Err(Error::Schema(schema));
        }
        let (Some(authority), Some(intake)) =
            (meta(&conn, "authority")?, meta(&conn, "inbox_session")?)
        else {
            return Err(Error::Empty);
        };
        let journal_seq = meta(&conn, "journal_seq")?.map(u64::from_be_bytes);
        let mut strange = BTreeMap::new();
        let mut misfiled = Vec::new();
        let mut resources = Vec::new();
        for (key, text) in texts(&conn, "resources")? {
            let (resource, odd) = resource(&text).map_err(|why| Error::Record {
                table: "resource",
                key: shown(&key),
                why,
            })?;
            let own = *resource.key.as_bytes();
            // Of two records with one key the last counts, whatever it is.
            strange.remove(&resource.key);
            strange.extend(odd.map(|odd| (resource.key, odd)));
            resources.push((key, own, resource));
        }
        let resources = filed("resource", resources, &mut misfiled);
        let sessions = records(&conn, "sessions", |row: &Session| *row.key.as_bytes())?;
        let sessions = filed("session", sessions, &mut misfiled);
        let layouts = records(&conn, "arrangements", |row: &Arrangement| {
            *row.key.as_bytes()
        })?;
        let layouts = filed("arrangement", layouts, &mut misfiled);
        let org = Org::restore(
            Authority {
                id: AuthorityId::from_bytes(authority),
                inbox_session: SessionKey::from_bytes(intake),
            },
            // The run that reads them. Nothing converted names it.
            InstanceId::from_bytes([0; 16]),
            sessions,
            resources,
            layouts,
            [],
        );
        Ok(Self {
            org: org.map_err(|broken| Error::Broken(broken.to_string()))?,
            strange,
            live: Live::default(),
            misfiled,
            claimed: claimed(&conn)?,
            journal_seq: journal_seq.unwrap_or(0),
            from,
        })
    }
}

fn meta<const N: usize>(conn: &Connection, name: &str) -> Result<Option<[u8; N]>, Error> {
    let found: Option<Vec<u8>> = conn
        .query_row("SELECT v FROM meta WHERE k = ?1", [name], |row| row.get(0))
        .optional()?;
    let fixed = found.map(|bytes| {
        bytes.try_into().map_err(|_| Error::Record {
            table: "meta",
            key: name.to_owned(),
            why: format!("it is not {N} bytes"),
        })
    });
    fixed.transpose()
}

/// Whether SQLite writes ahead of this file. A snapshot is never like that.
/// <https://www.sqlite.org/fileformat2.html#file_format_version_numbers>
fn is_in_use(copy: &Path) -> Result<bool, Error> {
    let mut header = Vec::new();
    let mut file = std::fs::File::open(copy)?;
    file.by_ref().take(20).read_to_end(&mut header)?;
    Ok(header
        .get(18..20)
        .is_some_and(|versions| versions.contains(&2)))
}

/// Every record of a table with the key of its row, in the order 1.x reads
/// them: of two records with one key it keeps the last.
fn texts(conn: &Connection, table: &str) -> Result<Vec<(Vec<u8>, String)>, Error> {
    let mut rows = conn.prepare(&format!("SELECT key, record FROM {table} ORDER BY rowid"))?;
    let rows = rows.query_map([], |row| {
        // 1.x never looks at it, so it may be anything.
        let key = match row.get_ref(0)? {
            ValueRef::Blob(key) | ValueRef::Text(key) => key.to_vec(),
            _ => Vec::new(),
        };
        Ok((key, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A record, the key of its row and its own.
type Filed<T> = (Vec<u8>, [u8; 16], T);

fn records<T: Stored<Row: v1::Row>>(
    conn: &Connection,
    table: &'static str,
    key_of: impl Fn(&T) -> [u8; 16],
) -> Result<Vec<Filed<T>>, Error> {
    let rows = texts(conn, table)?.into_iter();
    rows.map(|(key, text)| {
        let row = decode_row(&text).map_err(|error| Error::Record {
            table: table.trim_end_matches('s'),
            key: shown(&key),
            why: error.to_string(),
        })?;
        let row = T::from_row(row);
        Ok((key, key_of(&row), row))
    })
    .collect()
}

/// The records, and a word about each that is filed under a wrong key.
fn filed<T>(table: &'static str, rows: Vec<Filed<T>>, misfiled: &mut Vec<Note>) -> Vec<T> {
    let mut times: BTreeMap<[u8; 16], usize> = BTreeMap::new();
    for (_, own, _) in &rows {
        *times.entry(*own).or_default() += 1;
    }
    let wrong = rows.iter().filter(|(row, own, _)| row[..] != own[..]);
    misfiled.extend(wrong.map(|(row, own, _)| Note::Misfiled {
        table,
        row: shown(row),
        record: shown(own),
        is_double: times[own] > 1,
    }));
    rows.into_iter().map(|(.., record)| record).collect()
}

/// A key as phux writes it.
fn shown(key: &[u8]) -> String {
    let key16 = <[u8; 16]>::try_from(key);
    key16.map_or_else(
        |_| hex::encode(key),
        |key| ResourceKey::from_bytes(key).to_string(),
    )
}

/// The ids of every request 1.x still remembers. Their answers name things as
/// 1.x did and are left behind.
fn claimed(conn: &Connection) -> Result<Vec<Claimed>, Error> {
    let mut rows = conn.prepare("SELECT operation, at FROM receipts ORDER BY at, operation")?;
    let rows = rows.query_map([], |row| {
        let id = row.get_ref(0)?.as_blob().unwrap_or_default().to_vec();
        Ok((id, row.get_ref(1)?.as_i64().unwrap_or(0)))
    })?;
    let mut claimed = Vec::new();
    for row in rows {
        let (id, at) = row?;
        // No request can carry an id of another length.
        if let Ok(id) = id.try_into() {
            claimed.push(Claimed {
                operation: OperationId::from_bytes(id),
                at: Stamp(u64::try_from(at).unwrap_or(0)),
            });
        }
    }
    Ok(claimed)
}

/// A resource, and what only a later 1.x knows about it.
fn resource(text: &str) -> Result<(Resource, Option<Strange>), String> {
    let why = match decode_row::<v1::Resource>(text) {
        Ok(row) => return Ok((Resource::from_row(row), None)),
        Err(error) => error.to_string(),
    };
    // Whatever is not one of the two below is damage.
    let mut row: Value = serde_json::from_str(text).map_err(|_| why.clone())?;
    let kind = row.get("kind").and_then(Value::as_str).ok_or(&why)?;
    let known = serde_json::from_value::<v1::ResourceKind>(kind.into()).is_ok();
    let odd = if known {
        let launch = row.get("launch").filter(|launch| is_newer(launch));
        Strange::Launch(launch.ok_or(&why)?.to_string())
    } else {
        Strange::Kind {
            kind: kind.to_owned(),
            row: text.to_owned(),
        }
    };
    row["launch"] = Value::Null;
    if matches!(odd, Strange::Kind { .. }) {
        row["kind"] = "terminal".into();
    }
    let row = decode_row::<v1::Resource>(&row.to_string()).map_err(|_| why)?;
    Ok((Resource::from_row(row), Some(odd)))
}

/// Whether a launch has a name this build does not know.
fn is_newer(launch: &Value) -> bool {
    let name = launch.as_object().and_then(|fields| fields.keys().next());
    let known = [
        "terminal", "agent", "tree", "surface", "document", "process",
    ];
    name.is_some_and(|name| !known.contains(&name.as_str()))
}
