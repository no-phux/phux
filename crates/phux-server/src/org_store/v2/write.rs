//! One transition, as the row writes it is.

use std::collections::BTreeMap;

use phux_core::Stamp;
use phux_core::block::{
    Alias, BlockKey, Delta, Kept, MAX_OPTIONS_BYTES, MAX_SAVED_BYTES, Opaque, Payload, Receipt,
    Run, RunId, Session, Tab, YOUNG_MS, write_row,
};
use rusqlite::Transaction;
use rusqlite::types::Value;
use sha2::{Digest as _, Sha256};

use super::error::Error;
use super::rows::{
    self, Row as _, block_key, close_key, external_key, integer, owed_key, run_key, session_key,
    tab_key, text_value,
};
use super::table::{self, Raw, Shape};
use super::{RECEIPT_CAP, RECEIPT_HORIZON_MS};

/// How long a run that is over and no longer on its block is kept.
const PAST_RUN_HORIZON_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// How long it is known of a block that it was here and is gone.
const TOMBSTONE_HORIZON_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// The creators' bytes that travel beside a request. The transition names
/// them only by digest.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    /// How to start each block, for [`Delta::PutOptions`].
    pub options: BTreeMap<BlockKey, Opaque>,
    /// What each block saved, for [`Delta::PutSaved`].
    pub saved: BTreeMap<BlockKey, Opaque>,
    /// Blocks this request makes private
    /// ([`phux_core::block::Withdrawn::NotShared`]), and the name each had.
    /// The deltas take the name out of every record, and this out of what was
    /// set aside.
    pub forget: BTreeMap<BlockKey, Option<String>>,
    /// The lines of each run that begins or changes hands
    /// ([`super::Store::homes`]). They stay as long as the run is on its block,
    /// or has a stop pending.
    pub homes: Vec<((BlockKey, RunId), super::creators::LineHashes)>,
}

/// The bytes of one block, once they are the ones its request named.
fn named<'a>(
    all: &'a BTreeMap<BlockKey, Opaque>,
    block: BlockKey,
    digest: &[u8; 32],
    (what, most): (&'static str, usize),
) -> Result<&'a Opaque, Error> {
    let refuse = |why| Error::Beside { block, what, why };
    let given = all
        .get(&block)
        .ok_or_else(|| refuse("did not come with the request"))?;
    if given.bytes.len() > most {
        return Err(refuse("are too large"));
    }
    if Sha256::digest(&given.bytes).as_slice() != digest {
        return Err(refuse("are not the ones the request names"));
    }
    Ok(given)
}

/// One transaction, and what every write in it needs.
#[derive(Clone, Copy)]
pub(super) struct Db<'a> {
    pub(super) tx: &'a Transaction<'a>,
    pub(super) shape: &'a Shape,
    pub(super) now: Stamp,
}

impl Db<'_> {
    pub(super) fn put_meta(&self, key: &str, value: &[u8]) -> Result<(), Error> {
        let values = vec![text_value(key), Value::Blob(value.to_vec())];
        self.shape.put(self.tx, table::META, values)
    }

    pub(super) fn put_next_alias(&self, next: Alias) -> Result<(), Error> {
        self.put_meta("next_alias", &next.0.to_be_bytes())
    }

    pub(super) fn put<T: rows::Row>(&self, row: &T) -> Result<(), Error> {
        rows::put(self.tx, self.shape, row)
    }

    /// Remember that a creator exists, without saying it ever registered.
    pub(super) fn see_creator(&self, name: &str) -> Result<(), Error> {
        if table::has(self.tx, table::CREATORS, &[text_value(name)])? {
            return Ok(());
        }
        self.put_creator(name, 0, self.now, Value::Null)
    }

    pub(super) fn put_creator(
        &self,
        name: &str,
        generation: u64,
        seen: Stamp,
        declaration: Value,
    ) -> Result<(), Error> {
        let values = vec![
            text_value(name),
            integer(generation),
            integer(seen.as_millis()),
            declaration,
        ];
        self.shape.put(self.tx, table::CREATORS, values)
    }

    pub(super) fn put_payload(&self, block: BlockKey, payload: &Payload) -> Result<(), Error> {
        let [key] = block_key(block);
        let saved = payload.saved.as_ref();
        let values = vec![
            key,
            text_value(&payload.options.format),
            Value::Blob(payload.options.bytes.to_vec()),
            saved.map_or(Value::Null, |saved| text_value(&saved.format)),
            saved.map_or(Value::Null, |saved| Value::Blob(saved.bytes.to_vec())),
        ];
        self.shape.put(self.tx, table::PAYLOADS, values)
    }

    /// Change one half of a block's bytes. A block shown from an old layout
    /// has no options, so saving for one makes its row with empty ones.
    fn edit_payload(&self, block: BlockKey, edit: impl FnOnce(&mut Payload)) -> Result<(), Error> {
        let empty = || Payload {
            options: Opaque {
                format: "".into(),
                bytes: bytes::Bytes::new(),
            },
            saved: None,
        };
        let mut payload = payload(self.tx, self.shape, block)?.unwrap_or_else(empty);
        edit(&mut payload);
        self.put_payload(block, &payload)
    }

    /// Note where runs began, and forget it for those that are gone.
    pub(super) fn put_homes(&self, deltas: &[Delta], beside: &Beside) -> Result<(), Error> {
        for ((block, run), [began, last]) in &beside.homes {
            let [block, run] = run_key(*block, *run);
            let values = vec![
                block,
                run,
                Value::Blob(began.to_vec()),
                Value::Blob(last.to_vec()),
            ];
            self.shape.put(self.tx, table::HOMES, values)?;
        }
        for delta in deltas {
            match delta {
                Delta::DropStop(block, run) => {
                    table::drop(self.tx, table::HOMES, &run_key(*block, *run))?;
                }
                Delta::PastRun(block, run) => {
                    table::drop(self.tx, table::HOMES, &run_key(*block, run.id))?;
                }
                Delta::DropBlock(block) => {
                    let mut gone = self.tx.prepare_cached(
                        "DELETE FROM homes WHERE block = ?1
                             AND run NOT IN (SELECT run FROM stops WHERE block = ?1)",
                    )?;
                    let [block] = block_key(*block);
                    gone.execute([block])?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn put_run(&self, block: BlockKey, run: &Kept<Run>) -> Result<(), Error> {
        let [block, number] = run_key(block, run.id);
        let at = integer(self.now.as_millis());
        let values = vec![block, number, at, Value::Text(write_row(run)?)];
        self.shape.put(self.tx, table::RUNS, values)
    }

    /// The block's row, its bytes and its past runs. The tombstone says the
    /// key was used.
    fn drop_block(&self, block: BlockKey) -> Result<(), Error> {
        let [key] = block_key(block);
        table::drop(self.tx, table::BLOCKS, std::slice::from_ref(&key))?;
        table::drop(self.tx, table::PAYLOADS, std::slice::from_ref(&key))?;
        let mut runs = self
            .tx
            .prepare_cached("DELETE FROM runs WHERE block = ?1")?;
        runs.execute([&key])?;
        let values = vec![key, integer(self.now.as_millis())];
        self.shape.put(self.tx, table::TOMBSTONES, values)
    }

    /// Write one receipt; how many rows that added.
    pub(super) fn put_receipt(&self, receipt: &Receipt) -> Result<u64, Error> {
        let [key] = close_key(receipt.operation);
        let had = table::has(self.tx, table::RECEIPTS, std::slice::from_ref(&key))?;
        let text = Value::Text(write_row(receipt)?);
        let values = vec![key, integer(receipt.at.as_millis()), text];
        self.shape.put(self.tx, table::RECEIPTS, values)?;
        Ok(u64::from(!had))
    }

    /// Keep a request's id used without an answer, unless it has one. No
    /// receipt reads as `null`.
    pub(super) fn claim(&self, operation: phux_core::OperationId, at: Stamp) -> Result<(), Error> {
        let [key] = close_key(operation);
        if table::has(self.tx, table::RECEIPTS, std::slice::from_ref(&key))? {
            return Ok(());
        }
        let values = vec![key, integer(at.as_millis()), text_value("null")];
        self.shape.put(self.tx, table::RECEIPTS, values)
    }

    /// Carry out one write; how many receipts it added.
    pub(super) fn apply(&self, delta: &Delta, beside: &Beside) -> Result<u64, Error> {
        let tx = self.tx;
        match delta {
            Delta::PutSession(row) => self.put(&**row)?,
            Delta::DropSession(key) => {
                table::drop(tx, Session::DEF, &session_key(*key))?;
                super::data::drop_at(tx, "session", key.as_bytes())?;
            }
            Delta::PutTab(row) => self.put(&**row)?,
            Delta::DropTab(key) => {
                table::drop(tx, Tab::DEF, &tab_key(*key))?;
                super::data::drop_at(tx, "tab", key.as_bytes())?;
            }
            Delta::PutBlock(row) => {
                self.put(&**row)?;
                self.see_creator(row.made_by.creator.as_str())?;
            }
            Delta::PutOptions(block, digest) => {
                let limit = ("options", MAX_OPTIONS_BYTES);
                let options = named(&beside.options, *block, digest, limit)?;
                self.edit_payload(*block, |payload| payload.options = options.clone())?;
            }
            Delta::PutSaved(block, digest) => {
                let limit = ("saved state", MAX_SAVED_BYTES);
                let saved = named(&beside.saved, *block, digest, limit)?;
                self.edit_payload(*block, |payload| payload.saved = Some(saved.clone()))?;
            }
            Delta::DropSaved(block) => {
                if table::has(tx, table::PAYLOADS, &block_key(*block))? {
                    self.edit_payload(*block, |payload| payload.saved = None)?;
                }
            }
            Delta::DropBlock(key) => {
                self.drop_block(*key)?;
                super::data::drop_at(tx, "block", key.as_bytes())?;
            }
            Delta::DropTombstone(key) => table::drop(tx, table::TOMBSTONES, &block_key(*key))?,
            Delta::PutClose(row) => self.put(&**row)?,
            Delta::DropClose(key) => table::drop(tx, table::CLOSES, &close_key(*key))?,
            Delta::PutOwed(row) => self.put(&**row)?,
            Delta::DropOwed(host, block) => {
                table::drop(tx, table::OWED, &owed_key(*host, *block))?;
            }
            Delta::PutStop(row) => self.put(&**row)?,
            Delta::DropStop(block, run) => table::drop(tx, table::STOPS, &run_key(*block, *run))?,
            Delta::PutReceipt(receipt) => return self.put_receipt(receipt),
            Delta::PutExternal(row) => self.put(&**row)?,
            Delta::DropExternal(creator, id) => {
                table::drop(tx, table::EXTERNALS, &external_key(creator, id))?;
            }
            Delta::PastRun(block, run) => self.put_run(*block, run)?,
            Delta::NextAlias(next) => self.put_next_alias(*next)?,
        }
        Ok(0)
    }

    /// Drop receipts past their time, then the oldest beyond the most kept
    /// but none that is young,
    /// and past runs and tombstones past theirs. Each walks only the rows it drops. How
    /// many receipts are left of `receipts`.
    pub(super) fn prune(&self, receipts: u64) -> Result<u64, Error> {
        let now = self.now.as_millis();
        let old = |horizon: u64| rows::whole(now.saturating_sub(horizon));
        let count = |rows: usize| u64::try_from(rows).unwrap_or(u64::MAX);
        let delete = |sql, with: i64| -> Result<usize, Error> {
            Ok(self.tx.prepare_cached(sql)?.execute([with])?)
        };
        let expired = delete(
            "DELETE FROM receipts WHERE at < ?1",
            old(RECEIPT_HORIZON_MS),
        )?;
        let mut left = receipts.saturating_sub(count(expired));
        let over = left.saturating_sub(count(RECEIPT_CAP));
        if over > 0 {
            let mut oldest = self.tx.prepare_cached(
                // The bound on `at` keeps this on the index: only the oldest
                // and their ties are sorted, and none that is young is read.
                "DELETE FROM receipts WHERE operation IN (
                     SELECT operation FROM receipts
                     WHERE at <= coalesce(
                         (SELECT at FROM receipts WHERE at < ?2
                          ORDER BY at LIMIT 1 OFFSET ?1 - 1),
                         ?2 - 1)
                     ORDER BY at, operation LIMIT ?1)",
            )?;
            let dropped = oldest.execute([rows::whole(over), old(YOUNG_MS)])?;
            left = left.saturating_sub(count(dropped));
        }
        // A block that ended leaves its last run behind, and only this ever
        // removes that.
        delete("DELETE FROM runs WHERE at < ?1", old(PAST_RUN_HORIZON_MS))?;
        delete(
            "DELETE FROM tombstones WHERE removed_at < ?1",
            old(TOMBSTONE_HORIZON_MS),
        )?;
        Ok(left)
    }

    /// Keep something as it was found, and why it is not where it was.
    pub(super) fn shelve(
        &self,
        source: &str,
        record: Value,
        columns: String,
        reason: &str,
    ) -> Result<(), Error> {
        let record = match record {
            Value::Null => text_value(""),
            record => record,
        };
        let values = vec![
            Value::Integer(self.last_shelved()? + 1),
            text_value(source),
            integer(self.now.as_millis()),
            text_value(reason),
            record,
            Value::Text(columns),
            Value::Null,
        ];
        self.shape.put(self.tx, table::QUARANTINE, values)
    }

    pub(super) fn last_shelved(&self) -> Result<i64, Error> {
        let sql = "SELECT COALESCE(MAX(id), 0) FROM quarantine";
        Ok(self.tx.query_row(sql, [], |row| row.get(0))?)
    }

    pub(super) fn shelve_raw(&self, raw: &Raw<'_>, reason: &str) -> Result<(), Error> {
        let text = raw.def.columns.last().copied();
        let text = text.filter(|name| matches!(*name, "record" | "receipt"));
        let record = text.map_or(Value::Null, |name| raw.get(name).clone());
        let rest = raw.cells.iter().filter(|(name, _)| Some(*name) != text);
        let columns: serde_json::Map<_, _> = rest
            .map(|(name, value)| ((*name).to_owned(), shown(value)))
            .collect();
        let columns = serde_json::Value::Object(columns).to_string();
        self.shelve(raw.def.name, record, columns, reason)
    }
}

/// Bytes as hex.
fn shown(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Integer(number) => (*number).into(),
        Value::Real(number) => (*number).into(),
        Value::Text(text) => text.clone().into(),
        Value::Blob(bytes) => serde_json::json!({ "hex": hex::encode(bytes) }),
    }
}

/// What a block's creator stored for it, once its checksum vouches for it: a
/// damaged command must never run.
pub(super) fn payload(
    conn: &rusqlite::Connection,
    shape: &Shape,
    block: BlockKey,
) -> Result<Option<Payload>, Error> {
    let Some(raw) = shape.one(conn, table::PAYLOADS, &block_key(block))? else {
        return Ok(None);
    };
    let opaque = |format: &str, bytes: &str| match (raw.get(format), raw.get(bytes)) {
        (Value::Text(format), Value::Blob(bytes)) => Some(Opaque {
            format: format.as_str().into(),
            bytes: bytes.clone().into(),
        }),
        _ => None,
    };
    let options = opaque("options_format", "options").filter(|_| raw.is_whole());
    let options = options.ok_or_else(|| {
        Error::damaged(format!(
            "the options of block {block} are not what was stored"
        ))
    })?;
    Ok(Some(Payload {
        options,
        saved: opaque("saved_format", "saved"),
    }))
}
