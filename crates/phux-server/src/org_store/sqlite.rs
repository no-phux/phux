//! [`SqliteOrgStore`]: the durable [`OrgStore`], one SQLite file.

use std::path::{Path, PathBuf};

use phux_core::{
    Arrangement, Authority, AuthorityId, Delta, Key16 as _, OperationId, Org, Receipt, Resource,
    Session, SessionKey, Stamp, Transition,
};
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};

use super::v1::{self, Stored};
use super::{
    FirstFree, OrgStore, RECEIPT_CAP, RECEIPT_HORIZON_MS, StoreError, StoredOrg,
    TOMBSTONE_HORIZON_MS, UnreadableReceipt,
};

mod bootstrap;
pub use bootstrap::SCHEMA_VERSION;

/// The durable store: one SQLite file in WAL mode with
/// `synchronous=FULL`.
#[derive(Debug)]
pub struct SqliteOrgStore {
    conn: Connection,
    path: PathBuf,
    /// Rows in `receipts`, kept beside the table so the cap check is not a
    /// scan per commit.
    receipts: u64,
    /// SQLite changes this only for commits through another connection. Never
    /// refresh it: that connection's writes invalidate our owner's in-memory Org.
    data_version: i64,
    /// For the next commit to write; `None` when the file has it.
    first_free: Option<FirstFree>,
    stored_first_free: Option<FirstFree>,
}

impl SqliteOrgStore {
    /// Open (creating if needed) the store at `path`, migrating its schema
    /// forward. An existing store is copied under `backups/` beside it
    /// before a migration touches it, and is not migrated if that fails.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the file cannot be opened or migrated, or its
    /// schema is newer than [`SCHEMA_VERSION`].
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = bootstrap::open(path)?;
        let data_version = conn.pragma_query_value(None, "data_version", |row| row.get(0))?;
        let mut store = Self {
            conn,
            path: path.to_path_buf(),
            receipts: 0,
            data_version,
            first_free: None,
            stored_first_free: None,
        };
        store.receipts = store.count("receipts")?;
        Ok(store)
    }

    /// How many rows a table holds, for tests and diagnostics.
    ///
    /// # Errors
    ///
    /// [`StoreError`] on a read failure or an unknown table.
    pub fn count(&self, table: &str) -> Result<u64, StoreError> {
        let sql = match table {
            "sessions" => "SELECT COUNT(*) FROM sessions",
            "resources" => "SELECT COUNT(*) FROM resources",
            "arrangements" => "SELECT COUNT(*) FROM arrangements",
            "receipts" => "SELECT COUNT(*) FROM receipts",
            "tombstones" => "SELECT COUNT(*) FROM tombstones",
            "migrations" => "SELECT COUNT(*) FROM migrations",
            other => return Err(StoreError::Corrupt(format!("unknown table {other}"))),
        };
        let n: i64 = self.conn.query_row(sql, [], |row| row.get(0))?;
        Ok(u64::try_from(n).unwrap_or(0))
    }
}

/// Call inside the transaction that reads or writes the organization. An
/// IMMEDIATE write transaction excludes another writer between this check
/// and commit, including an older binary that knows nothing about this fence.
fn check_writer(conn: &Connection, expected: i64, path: &Path) -> Result<(), StoreError> {
    let actual: i64 = conn.pragma_query_value(None, "data_version", |row| row.get(0))?;
    if actual != expected {
        return Err(StoreError::StaleWriter(path.to_path_buf()));
    }
    Ok(())
}

/// Run one statement through the connection's statement cache, so a
/// commit does not re-parse its SQL.
fn exec(
    tx: &Transaction<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<usize, StoreError> {
    Ok(tx.prepare_cached(sql)?.execute(params)?)
}

fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn put_meta(tx: &Transaction<'_>, key: &str, value: &[u8]) -> Result<(), StoreError> {
    exec(
        tx,
        "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![key, value],
    )?;
    Ok(())
}

fn put_authority(tx: &Transaction<'_>, authority: &Authority) -> Result<(), StoreError> {
    put_meta(tx, "authority", &authority.id.to_bytes())?;
    // Retain the legacy storage key; renaming Intake does not migrate identities.
    put_meta(tx, "inbox_session", &authority.intake_session().to_bytes())
}

fn put_session(tx: &Transaction<'_>, s: &Session) -> Result<(), StoreError> {
    let row = s.to_row();
    exec(
        tx,
        "INSERT INTO sessions (key, name, lifetime, awaiting, revision, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(key) DO UPDATE SET name = excluded.name, lifetime = excluded.lifetime,
             awaiting = excluded.awaiting, revision = excluded.revision, record = excluded.record",
        params![
            row.key.0.as_slice(),
            row.name,
            row.lifetime.column(),
            row.awaiting_organization,
            to_i64(row.revision),
            // Fixed-depth fields: even a large member vector adds no JSON nesting.
            row_json(&row)?,
        ],
    )?;
    Ok(())
}

/// Encode a row's JSON. The bound is what keeps a `phux-core` type out.
fn row_json<R: v1::Row>(row: &R) -> Result<String, serde_json::Error> {
    serde_json::to_string(row)
}

/// Check potentially recursive row JSON with the exact `load()` decoder.
///
/// Fixed-depth session/resource records need no repeated key deserialization.
/// Keep this check for arrangements and receipt payloads that can contain trees.
fn checked_json<R: v1::Row>(row: &R) -> Result<String, StoreError> {
    let encoded = row_json(row)?;
    let _: R = decode_row(&encoded)?;
    Ok(encoded)
}

/// Decode a row's JSON with `serde_json`'s recursion limit off. Each split
/// costs two levels, and a receipt nests the tree deeper still, so the
/// default limit refused new panes in a window of about 60. The depth stays
/// bounded: every stored arrangement first passes the wire validation in
/// `state::org`, and this file is the server's own, never a peer's.
pub(crate) fn decode_row<R: v1::Row>(text: &str) -> Result<R, serde_json::Error> {
    let mut de = serde_json::Deserializer::from_str(text);
    de.disable_recursion_limit();
    let row = R::deserialize(&mut de)?;
    de.end()?;
    Ok(row)
}

fn put_resource(tx: &Transaction<'_>, r: &Resource) -> Result<(), StoreError> {
    let row = r.to_row();
    exec(
        tx,
        "INSERT INTO resources (key, session, kind, exec_state, revision, record)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(key) DO UPDATE SET session = excluded.session, kind = excluded.kind,
             exec_state = excluded.exec_state, revision = excluded.revision,
             record = excluded.record",
        params![
            row.key.0.as_slice(),
            row.session.0.as_slice(),
            row.kind.column(),
            row.activation.as_ref().map(|a| a.state.column()),
            to_i64(row.revision),
            // Launch restore data is opaque bytes, not a recursive JSON value.
            row_json(&row)?,
        ],
    )?;
    Ok(())
}

fn put_arrangement(tx: &Transaction<'_>, a: &Arrangement) -> Result<(), StoreError> {
    let row = a.to_row();
    let (v1::ArrangementOwner::Session(owner) | v1::ArrangementOwner::Workspace(owner)) =
        &row.owner;
    exec(
        tx,
        "INSERT INTO arrangements (key, owner, revision, record) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(key) DO UPDATE SET owner = excluded.owner, revision = excluded.revision,
             record = excluded.record",
        params![
            row.key.0.as_slice(),
            owner.0.as_slice(),
            to_i64(row.revision),
            checked_json(&row)?,
        ],
    )?;
    Ok(())
}

fn apply_delta(tx: &Transaction<'_>, delta: &Delta, now: Stamp) -> Result<(), StoreError> {
    match delta {
        Delta::PutSession(s) => put_session(tx, s)?,
        Delta::DeleteSession(k) => {
            exec(
                tx,
                "DELETE FROM sessions WHERE key = ?1",
                [k.as_bytes().as_slice()],
            )?;
        }
        Delta::PutResource(r) => put_resource(tx, r)?,
        Delta::RemoveResource(k) => {
            exec(
                tx,
                "DELETE FROM resources WHERE key = ?1",
                [k.as_bytes().as_slice()],
            )?;
            exec(
                tx,
                "INSERT INTO tombstones (key, removed_at) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET removed_at = excluded.removed_at",
                params![k.as_bytes().as_slice(), to_i64(now.as_millis())],
            )?;
        }
        Delta::PutArrangement(a) => put_arrangement(tx, a)?,
        Delta::DeleteArrangement(k) => {
            exec(
                tx,
                "DELETE FROM arrangements WHERE key = ?1",
                [k.as_bytes().as_slice()],
            )?;
        }
    }
    Ok(())
}

/// Membership payloads contain only keys/revisions, unless their inverse
/// restores a pruned layout. Other operation kinds keep the checked path.
fn receipt_json(receipt: &v1::Receipt) -> Result<String, StoreError> {
    let membership = matches!(
        &receipt.op,
        v1::Op::ResourceMove { .. } | v1::Op::ResourceMoveMany { .. }
    );
    let layout_undo = receipt.undo.as_ref().is_some_and(|undo| {
        undo.inverse
            .iter()
            .any(|edit| matches!(edit, v1::InverseEdit::Arrangement { .. }))
    });
    if membership && !layout_undo {
        Ok(row_json(receipt)?)
    } else {
        checked_json(receipt)
    }
}

/// Store `receipt`; returns whether it added a row rather than replacing
/// one.
fn put_receipt(tx: &Transaction<'_>, receipt: &Receipt) -> Result<bool, StoreError> {
    let row = receipt.to_row();
    let existed = tx
        .prepare_cached("SELECT 1 FROM receipts WHERE operation = ?1")?
        .query_row([row.operation.0.as_slice()], |_| Ok(()))
        .optional()?
        .is_some();
    exec(
        tx,
        "INSERT INTO receipts (operation, at, receipt) VALUES (?1, ?2, ?3)
         ON CONFLICT(operation) DO UPDATE SET at = excluded.at, receipt = excluded.receipt",
        params![
            row.operation.0.as_slice(),
            to_i64(row.at),
            receipt_json(&row)?,
        ],
    )?;
    Ok(!existed)
}

/// Drop receipts past the horizon, then the oldest beyond the cap, and
/// tombstones past their horizon. `receipts` is the row count before;
/// returns the count after. Each delete walks only the rows it drops.
fn prune(tx: &Transaction<'_>, now: Stamp, receipts: u64) -> Result<u64, StoreError> {
    let receipt_floor = now.as_millis().saturating_sub(RECEIPT_HORIZON_MS);
    let expired = exec(
        tx,
        "DELETE FROM receipts WHERE at < ?1",
        [to_i64(receipt_floor)],
    )?;
    let mut receipts = receipts.saturating_sub(u64::try_from(expired).unwrap_or(u64::MAX));
    let excess = receipts.saturating_sub(u64::try_from(RECEIPT_CAP).unwrap_or(u64::MAX));
    if excess > 0 {
        let dropped = exec(
            tx,
            // The bound on `at` keeps the walk on the `receipts_at` index:
            // only the oldest `excess` rows and their ties are sorted.
            "DELETE FROM receipts WHERE operation IN (
                 SELECT operation FROM receipts
                 WHERE at <= (SELECT at FROM receipts ORDER BY at LIMIT 1 OFFSET ?1 - 1)
                 ORDER BY at, operation LIMIT ?1)",
            [to_i64(excess)],
        )?;
        receipts = receipts.saturating_sub(u64::try_from(dropped).unwrap_or(u64::MAX));
    }
    let tombstone_floor = now.as_millis().saturating_sub(TOMBSTONE_HORIZON_MS);
    exec(
        tx,
        "DELETE FROM tombstones WHERE removed_at < ?1",
        [to_i64(tombstone_floor)],
    )?;
    Ok(receipts)
}

fn key16(bytes: &[u8], what: &str) -> Result<[u8; 16], StoreError> {
    bytes
        .try_into()
        .map_err(|_| StoreError::Corrupt(format!("{what} is not 16 bytes")))
}

impl SqliteOrgStore {
    fn meta(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT v FROM meta WHERE k = ?1", [key], |row| row.get(0))
            .optional()?)
    }

    fn number(&self, key: &str) -> Result<Option<u32>, StoreError> {
        let Some(bytes) = self.meta(key)? else {
            return Ok(None);
        };
        let bytes = <[u8; 4]>::try_from(bytes.as_slice())
            .map_err(|_| StoreError::Corrupt(format!("{key} is not 4 bytes")))?;
        Ok(Some(u32::from_be_bytes(bytes)))
    }

    fn records<T: Stored<Row: v1::Row>>(&self, sql: &str) -> Result<Vec<T>, StoreError> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for text in rows {
            out.push(T::from_row(decode_row(&text?)?));
        }
        Ok(out)
    }

    /// Every receipt row, oldest first, split by whether this binary can
    /// decode it. One unreadable row must not stop the server: it reports
    /// past work, and its indexed columns still keep its operation id claimed.
    /// Reading records strictly is right for live state, not for this.
    fn receipts(&self) -> Result<(Vec<Receipt>, Vec<UnreadableReceipt>), StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT operation, at, receipt FROM receipts ORDER BY at")?;
        let mut rows = stmt.query([])?;
        let (mut receipts, mut unreadable) = (Vec::new(), Vec::new());
        let mut first_error = None;
        while let Some(row) = rows.next()? {
            let error = match decode_receipt(row) {
                Ok(receipt) => {
                    receipts.push(receipt);
                    continue;
                }
                Err(error) => error,
            };
            first_error.get_or_insert(error);
            // No command can carry an id that is not 16 bytes, so there is
            // nothing to keep claimed for such a row.
            if let Ok(id) = key16(row.get_ref(0)?.as_blob().unwrap_or_default(), "operation") {
                unreadable.push(UnreadableReceipt {
                    operation: OperationId::from_bytes(id),
                    at: Stamp(u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0)),
                });
            }
        }
        if let Some(error) = first_error {
            tracing::warn!(
                claimed = unreadable.len(),
                %error,
                "org store holds receipts this binary cannot decode; \
                 retries of those operations are refused until they expire"
            );
        }
        Ok((receipts, unreadable))
    }
}

/// The receipt in `row`, or why its JSON column does not decode.
fn decode_receipt(row: &rusqlite::Row<'_>) -> Result<Receipt, String> {
    let column = row.get_ref(2).map_err(|error| error.to_string())?;
    let text = column.as_str().map_err(|error| error.to_string())?;
    decode_row(text)
        .map(Receipt::from_row)
        .map_err(|error| error.to_string())
}

impl OrgStore for SqliteOrgStore {
    fn load(&mut self) -> Result<Option<StoredOrg>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        check_writer(&tx, self.data_version, &self.path)?;
        let (Some(id), Some(inbox)) = (self.meta("authority")?, self.meta("inbox_session")?) else {
            return Ok(None);
        };
        let authority = Authority {
            id: AuthorityId::from_bytes(key16(&id, "authority")?),
            inbox_session: SessionKey::from_bytes(key16(&inbox, "inbox session")?),
        };
        let journal_seq = self
            .meta("journal_seq")?
            .map(|bytes| key8(&bytes))
            .transpose()?
            .unwrap_or(0);
        let first_free = match (self.number("next_pane")?, self.number("next_session")?) {
            (Some(pane), Some(session)) => Some(FirstFree { pane, session }),
            _ => None,
        };
        let (receipts, unreadable_receipts) = self.receipts()?;
        let stored = StoredOrg {
            authority,
            sessions: self.records("SELECT record FROM sessions")?,
            resources: self.records("SELECT record FROM resources")?,
            arrangements: self.records("SELECT record FROM arrangements")?,
            receipts,
            unreadable_receipts,
            journal_seq,
            first_free,
        };
        tx.commit()?;
        Ok(Some(stored))
    }

    fn commit(
        &mut self,
        transition: &Transition,
        journal_seq: u64,
        now: Stamp,
    ) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_writer(&tx, self.data_version, &self.path)?;
        for delta in &transition.deltas {
            apply_delta(&tx, delta, now)?;
        }
        let mut receipts = self.receipts;
        if let Some(receipt) = &transition.receipt
            && put_receipt(&tx, receipt)?
        {
            receipts += 1;
        }
        put_meta(&tx, "journal_seq", &journal_seq.to_be_bytes())?;
        if let Some(first) = self.first_free {
            put_meta(&tx, "next_pane", &first.pane.to_be_bytes())?;
            put_meta(&tx, "next_session", &first.session.to_be_bytes())?;
        }
        let receipts = prune(&tx, now, receipts)?;
        tx.commit()?;
        self.receipts = receipts;
        self.stored_first_free = self.first_free.take().or(self.stored_first_free);
        Ok(())
    }

    fn set_first_free(&mut self, first: FirstFree) {
        self.first_free = (self.stored_first_free != Some(first)).then_some(first);
    }

    fn import(&mut self, org: &Org) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        check_writer(&tx, self.data_version, &self.path)?;
        put_authority(&tx, org.authority())?;
        for s in org.sessions() {
            put_session(&tx, s)?;
        }
        for r in org.resources() {
            put_resource(&tx, r)?;
        }
        for a in org.arrangements() {
            put_arrangement(&tx, a)?;
        }
        let mut receipts = self.receipts;
        for receipt in org.receipts() {
            if put_receipt(&tx, receipt)? {
                receipts += 1;
            }
        }
        tx.commit()?;
        self.receipts = receipts;
        Ok(())
    }

    fn path(&self) -> Option<&Path> {
        Some(&self.path)
    }
}

fn key8(bytes: &[u8]) -> Result<u64, StoreError> {
    let array: [u8; 8] = bytes
        .try_into()
        .map_err(|_| StoreError::Corrupt("journal_seq is not 8 bytes".to_owned()))?;
    Ok(u64::from_be_bytes(array))
}

#[cfg(test)]
mod depth_tests;
