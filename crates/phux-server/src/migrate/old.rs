//! What is converted: 1.x records that fit together, and what is beside them.

use std::collections::BTreeMap;
use std::path::Path;

use phux_core::{
    Arrangement, Authority, AuthorityId, InstanceId, OperationId, Org, Resource, ResourceKey,
    Session, SessionKey, Stamp,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde_json::Value;

use super::Error;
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
    /// Pane numbers a live server gave out.
    pub(super) numbers: BTreeMap<ResourceKey, u32>,
    pub(super) claimed: Vec<Claimed>,
    pub(super) journal_seq: u64,
    pub(super) from: String,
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
    /// The records of a live 1.x server: `numbers` are the pane numbers it
    /// has given out, for every resource that has one. `from` says for a
    /// person where they came from.
    #[must_use]
    pub fn of(
        org: &Org,
        journal_seq: u64,
        numbers: BTreeMap<ResourceKey, u32>,
        from: String,
    ) -> Self {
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
            numbers,
            journal_seq,
            from,
        }
    }

    /// The records in `copy`, a snapshot of a 1.x store. It is only read.
    ///
    /// Never the store itself: SQLite makes files beside what it reads, and
    /// the server that has it may be writing.
    ///
    /// # Errors
    ///
    /// [`Error`] when a 1.x server would refuse the store too. A resource
    /// only a later 1.x knows is no error.
    pub fn read(copy: &Path, from: String) -> Result<Self, Error> {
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
        let resources = texts(&conn, "resources")?
            .into_iter()
            .map(|(key, text)| {
                let (resource, odd) = resource(&text).map_err(|why| Error::Record {
                    table: "resource",
                    key,
                    why,
                })?;
                strange.extend(odd.map(|odd| (resource.key, odd)));
                Ok(resource)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let org = Org::restore(
            Authority {
                id: AuthorityId::from_bytes(authority),
                inbox_session: SessionKey::from_bytes(intake),
            },
            // The run that reads them. Nothing converted names it.
            InstanceId::from_bytes([0; 16]),
            records::<Session>(&conn, "sessions")?,
            resources,
            records::<Arrangement>(&conn, "arrangements")?,
            [],
        );
        Ok(Self {
            org: org.map_err(|broken| Error::Broken(broken.to_string()))?,
            strange,
            numbers: BTreeMap::new(),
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

/// Every record of a table with its key in hex, in the order of the keys.
fn texts(conn: &Connection, table: &str) -> Result<Vec<(String, String)>, Error> {
    let mut rows = conn.prepare(&format!(
        "SELECT hex(key), record FROM {table} ORDER BY key"
    ))?;
    let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn records<T: Stored<Row: v1::Row>>(
    conn: &Connection,
    table: &'static str,
) -> Result<Vec<T>, Error> {
    let rows = texts(conn, table)?.into_iter();
    rows.map(|(key, text)| {
        let row = decode_row(&text).map_err(|error| Error::Record {
            table: table.trim_end_matches('s'),
            key,
            why: error.to_string(),
        })?;
        Ok(T::from_row(row))
    })
    .collect()
}

/// The ids of every request 1.x still remembers. Their answers name things as
/// 1.x did and are left behind.
fn claimed(conn: &Connection) -> Result<Vec<Claimed>, Error> {
    let mut rows = conn.prepare("SELECT operation, at FROM receipts ORDER BY at, operation")?;
    let rows = rows.query_map([], |row| {
        Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?))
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
