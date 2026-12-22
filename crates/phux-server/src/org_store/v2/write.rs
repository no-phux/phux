//! One transition, as the row writes it is.

use std::collections::BTreeMap;

use phux_core::Stamp;
use phux_core::block::{
    Alias, BlockKey, Delta, Kept, MAX_OPTIONS_BYTES, MAX_SAVED_BYTES, Opaque, Payload, Receipt,
    Run, write_row,
};
use rusqlite::types::Value;
use rusqlite::{OptionalExtension as _, Transaction, params, params_from_iter};
use sha2::{Digest as _, Sha256};

use super::error::Error;
use super::rows::{self, block_key, close_key, owed_key, run_key, session_key, tab_key, whole};
use crate::org_store::{RECEIPT_CAP, RECEIPT_HORIZON_MS, TOMBSTONE_HORIZON_MS};

/// The creators' bytes that travel beside a request. The transition names
/// them only by digest.
#[derive(Debug, Clone, Default)]
pub struct Beside {
    /// How to start each block, for [`Delta::PutOptions`].
    pub options: BTreeMap<BlockKey, Opaque>,
    /// What each block saved, for [`Delta::PutSaved`].
    pub saved: BTreeMap<BlockKey, Opaque>,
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

pub(super) fn exec(
    tx: &Transaction<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<usize, Error> {
    Ok(tx.prepare_cached(sql)?.execute(params)?)
}

pub(super) fn put_meta(tx: &Transaction<'_>, key: &str, value: &[u8]) -> Result<(), Error> {
    exec(
        tx,
        "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
        params![key, value],
    )?;
    Ok(())
}

pub(super) fn put_next_alias(tx: &Transaction<'_>, next: Alias) -> Result<(), Error> {
    put_meta(tx, "next_alias", &next.0.to_be_bytes())
}

/// Remember that a creator exists, without saying it ever registered.
pub(super) fn see_creator(tx: &Transaction<'_>, name: &str, now: Stamp) -> Result<(), Error> {
    exec(
        tx,
        "INSERT INTO creators (name, generation, seen_at) VALUES (?1, 0, ?2)
         ON CONFLICT(name) DO NOTHING",
        params![name, whole(now.as_millis())],
    )?;
    Ok(())
}

fn put_options(tx: &Transaction<'_>, block: BlockKey, options: &Opaque) -> Result<(), Error> {
    exec(
        tx,
        "INSERT INTO payloads (block, options_format, options) VALUES (?1, ?2, ?3)
         ON CONFLICT(block) DO UPDATE SET options_format = excluded.options_format,
             options = excluded.options",
        params![
            block.as_bytes().as_slice(),
            &*options.format,
            &options.bytes[..]
        ],
    )?;
    Ok(())
}

/// A block shown from an old layout has no options, so saving for one makes
/// its row with empty ones.
fn put_saved(tx: &Transaction<'_>, block: BlockKey, saved: &Opaque) -> Result<(), Error> {
    exec(
        tx,
        "INSERT INTO payloads (block, options_format, options, saved_format, saved)
         VALUES (?1, '', x'', ?2, ?3)
         ON CONFLICT(block) DO UPDATE SET saved_format = excluded.saved_format,
             saved = excluded.saved",
        params![
            block.as_bytes().as_slice(),
            &*saved.format,
            &saved.bytes[..]
        ],
    )?;
    Ok(())
}

pub(super) fn put_payload(
    tx: &Transaction<'_>,
    block: BlockKey,
    payload: &Payload,
) -> Result<(), Error> {
    put_options(tx, block, &payload.options)?;
    if let Some(saved) = &payload.saved {
        put_saved(tx, block, saved)?;
    }
    Ok(())
}

fn put_run(tx: &Transaction<'_>, block: BlockKey, run: &Kept<Run>) -> Result<(), Error> {
    let [block, number] = run_key(block, run.id);
    let record = Value::Text(write_row(run)?);
    exec(
        tx,
        "INSERT INTO runs (block, run, record) VALUES (?, ?, ?)
         ON CONFLICT(block, run) DO UPDATE SET record = excluded.record",
        params_from_iter([block, number, record]),
    )?;
    Ok(())
}

/// The block's row, its bytes and its past runs. The tombstone says the key
/// was used.
fn drop_block(tx: &Transaction<'_>, block: BlockKey, now: Stamp) -> Result<(), Error> {
    let key = block.as_bytes().as_slice();
    exec(tx, "DELETE FROM blocks WHERE key = ?1", [key])?;
    exec(tx, "DELETE FROM payloads WHERE block = ?1", [key])?;
    exec(tx, "DELETE FROM runs WHERE block = ?1", [key])?;
    exec(
        tx,
        "INSERT INTO tombstones (key, removed_at) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET removed_at = excluded.removed_at",
        params![key, whole(now.as_millis())],
    )?;
    Ok(())
}

/// Write one receipt; how many rows that added.
pub(super) fn put_receipt(tx: &Transaction<'_>, receipt: &Receipt) -> Result<u64, Error> {
    let operation = receipt.operation.as_bytes().as_slice();
    let had = tx
        .prepare_cached("SELECT 1 FROM receipts WHERE operation = ?1")?
        .query_row([operation], |_| Ok(()))
        .optional()?
        .is_some();
    exec(
        tx,
        "INSERT INTO receipts (operation, at, receipt) VALUES (?1, ?2, ?3)
         ON CONFLICT(operation) DO UPDATE SET at = excluded.at, receipt = excluded.receipt",
        params![
            operation,
            whole(receipt.at.as_millis()),
            write_row(receipt)?
        ],
    )?;
    Ok(u64::from(!had))
}

/// Carry out one write; how many receipts it added.
pub(super) fn apply(
    tx: &Transaction<'_>,
    delta: &Delta,
    beside: &Beside,
    now: Stamp,
) -> Result<u64, Error> {
    match delta {
        Delta::PutSession(row) => rows::put(tx, &**row)?,
        Delta::DropSession(key) => {
            rows::drop::<phux_core::block::Session>(tx, &session_key(*key))?;
        }
        Delta::PutTab(row) => rows::put(tx, &**row)?,
        Delta::DropTab(key) => rows::drop::<phux_core::block::Tab>(tx, &tab_key(*key))?,
        Delta::PutBlock(row) => {
            rows::put(tx, &**row)?;
            see_creator(tx, row.made_by.creator.as_str(), now)?;
        }
        Delta::PutOptions(block, digest) => {
            let limit = ("options", MAX_OPTIONS_BYTES);
            put_options(tx, *block, named(&beside.options, *block, digest, limit)?)?;
        }
        Delta::PutSaved(block, digest) => {
            let limit = ("saved state", MAX_SAVED_BYTES);
            put_saved(tx, *block, named(&beside.saved, *block, digest, limit)?)?;
        }
        Delta::DropSaved(block) => {
            exec(
                tx,
                "UPDATE payloads SET saved_format = NULL, saved = NULL WHERE block = ?",
                params_from_iter(block_key(*block)),
            )?;
        }
        Delta::DropBlock(key) => drop_block(tx, *key, now)?,
        Delta::DropTombstone(key) => {
            exec(
                tx,
                "DELETE FROM tombstones WHERE key = ?",
                params_from_iter(block_key(*key)),
            )?;
        }
        Delta::PutClose(row) => rows::put(tx, &**row)?,
        Delta::DropClose(key) => {
            rows::drop::<phux_core::block::PendingClose>(tx, &close_key(*key))?;
        }
        Delta::PutOwed(row) => rows::put(tx, &**row)?,
        Delta::DropOwed(host, block) => {
            rows::drop::<phux_core::block::Owed>(tx, &owed_key(*host, *block))?;
        }
        Delta::PutStop(row) => rows::put(tx, &**row)?,
        Delta::DropStop(block, run) => {
            rows::drop::<phux_core::block::PendingStop>(tx, &run_key(*block, *run))?;
        }
        Delta::PutReceipt(receipt) => return put_receipt(tx, receipt),
        Delta::PutExternal(row) => rows::put(tx, &**row)?,
        Delta::PastRun(block, run) => put_run(tx, *block, run)?,
        Delta::NextAlias(next) => put_next_alias(tx, *next)?,
    }
    Ok(0)
}

/// Drop receipts past their time, then the oldest beyond the most kept, and
/// tombstones past theirs. Each walks only the rows it drops. How many
/// receipts are left of `receipts`.
pub(super) fn prune(tx: &Transaction<'_>, now: Stamp, receipts: u64) -> Result<u64, Error> {
    let old = |horizon: u64| whole(now.as_millis().saturating_sub(horizon));
    let count = |rows: usize| u64::try_from(rows).unwrap_or(u64::MAX);
    let expired = exec(
        tx,
        "DELETE FROM receipts WHERE at < ?1",
        [old(RECEIPT_HORIZON_MS)],
    )?;
    let mut left = receipts.saturating_sub(count(expired));
    let over = left.saturating_sub(count(RECEIPT_CAP));
    if over > 0 {
        let dropped = exec(
            tx,
            // The bound on `at` keeps this on the index: only the oldest and
            // their ties are sorted.
            "DELETE FROM receipts WHERE operation IN (
                 SELECT operation FROM receipts
                 WHERE at <= (SELECT at FROM receipts ORDER BY at LIMIT 1 OFFSET ?1 - 1)
                 ORDER BY at, operation LIMIT ?1)",
            [whole(over)],
        )?;
        left = left.saturating_sub(count(dropped));
    }
    exec(
        tx,
        "DELETE FROM tombstones WHERE removed_at < ?1",
        [old(TOMBSTONE_HORIZON_MS)],
    )?;
    Ok(left)
}
