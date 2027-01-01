//! A store as phux 1.x writes it, for the tests of what reads one.

use std::error::Error;
use std::path::Path;

use phux_core::{Arrangement, Org, Receipt, Resource, Session};
use rusqlite::{Connection, Transaction, params};

use super::v1::{self, SCHEMA_VERSION, Stored as _};

type Written<T = ()> = Result<T, Box<dyn Error>>;

const SCHEMA: &str = r"
CREATE TABLE meta (
    k TEXT PRIMARY KEY,
    v BLOB NOT NULL
);
CREATE TABLE sessions (
    key BLOB PRIMARY KEY,
    name TEXT NOT NULL,
    lifetime TEXT NOT NULL,
    awaiting INTEGER NOT NULL,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX sessions_awaiting ON sessions(awaiting) WHERE awaiting = 1;
CREATE TABLE resources (
    key BLOB PRIMARY KEY,
    session BLOB NOT NULL,
    kind TEXT NOT NULL,
    exec_state TEXT,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX resources_session ON resources(session);
CREATE INDEX resources_exec_state ON resources(exec_state);
CREATE TABLE arrangements (
    key BLOB PRIMARY KEY,
    owner BLOB NOT NULL,
    revision INTEGER NOT NULL,
    record TEXT NOT NULL
);
CREATE INDEX arrangements_owner ON arrangements(owner);
CREATE TABLE receipts (
    operation BLOB PRIMARY KEY,
    at INTEGER NOT NULL,
    receipt TEXT NOT NULL
);
CREATE INDEX receipts_at ON receipts(at);
CREATE TABLE tombstones (
    key BLOB PRIMARY KEY,
    removed_at INTEGER NOT NULL
);
CREATE INDEX tombstones_removed_at ON tombstones(removed_at);
CREATE TABLE migrations (
    name TEXT PRIMARY KEY,
    at INTEGER NOT NULL
);
";

/// One that a server has open: what it wrote last is beside the file.
#[derive(Debug)]
pub(crate) struct OneStore(Connection);

impl OneStore {
    /// The one at `path`, which is made if there is none.
    pub(crate) fn open(path: &Path) -> Written<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let made: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if made == 0 {
            conn.execute_batch(SCHEMA)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self(conn))
    }

    /// Write `org` into one that is empty, as the change `journal_seq`.
    pub(crate) fn import(&mut self, org: &Org, journal_seq: u64) -> Written {
        let tx = self.0.transaction()?;
        let authority = org.authority();
        meta(&tx, "authority", authority.id.as_bytes())?;
        meta(&tx, "inbox_session", authority.intake_session().as_bytes())?;
        for one in org.sessions() {
            session(&tx, one)?;
        }
        for one in org.resources() {
            resource(&tx, one)?;
        }
        for one in org.arrangements() {
            arrangement(&tx, one)?;
        }
        for one in org.receipts() {
            receipt(&tx, one)?;
        }
        tx.commit()?;
        self.goes_on(journal_seq)
    }

    /// Commit a change that touches no record.
    pub(crate) fn goes_on(&mut self, journal_seq: u64) -> Written {
        let tx = self.0.transaction()?;
        meta(&tx, "journal_seq", &journal_seq.to_be_bytes())?;
        Ok(tx.commit()?)
    }
}

fn meta(tx: &Transaction<'_>, key: &str, value: &[u8]) -> Written {
    let sql = "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v";
    tx.execute(sql, params![key, value])?;
    Ok(())
}

fn session(tx: &Transaction<'_>, one: &Session) -> Written {
    let row = one.to_row();
    tx.execute(
        "INSERT INTO sessions (key, name, lifetime, awaiting, revision, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            row.key.0.as_slice(),
            row.name,
            row.lifetime.column(),
            row.awaiting_organization,
            i64::try_from(row.revision)?,
            serde_json::to_string(&row)?,
        ],
    )?;
    Ok(())
}

fn resource(tx: &Transaction<'_>, one: &Resource) -> Written {
    let row = one.to_row();
    tx.execute(
        "INSERT INTO resources (key, session, kind, exec_state, revision, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            row.key.0.as_slice(),
            row.session.0.as_slice(),
            row.kind.column(),
            row.activation.as_ref().map(|a| a.state.column()),
            i64::try_from(row.revision)?,
            serde_json::to_string(&row)?,
        ],
    )?;
    Ok(())
}

fn arrangement(tx: &Transaction<'_>, one: &Arrangement) -> Written {
    let row = one.to_row();
    let (v1::ArrangementOwner::Session(owner) | v1::ArrangementOwner::Workspace(owner)) =
        &row.owner;
    tx.execute(
        "INSERT INTO arrangements (key, owner, revision, record) VALUES (?1, ?2, ?3, ?4)",
        params![
            row.key.0.as_slice(),
            owner.0.as_slice(),
            i64::try_from(row.revision)?,
            serde_json::to_string(&row)?,
        ],
    )?;
    Ok(())
}

fn receipt(tx: &Transaction<'_>, one: &Receipt) -> Written {
    let row = one.to_row();
    tx.execute(
        "INSERT INTO receipts (operation, at, receipt) VALUES (?1, ?2, ?3)",
        params![
            row.operation.0.as_slice(),
            i64::try_from(row.at)?,
            serde_json::to_string(&row)?,
        ],
    )?;
    Ok(())
}
