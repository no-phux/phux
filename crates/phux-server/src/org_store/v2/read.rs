//! Reading everything back when a server starts.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{Alias, HostKey, Receipt, Rows, read_row};
use phux_core::{OperationId, SessionKey, Stamp};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::error::Error;
use super::mend::{Aside, SetAside, Then};
use super::rows::{self, Judged, Row, key16, number, stamp, text};
use super::schema::READS;
use super::table::{self, Def, Raw, Shape};

/// A request that was carried out and whose answer can't be told: its receipt
/// is damaged, or it came from 1.x. Its id stays used, so a retry is refused
/// and never run a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claimed {
    /// The request.
    pub operation: OperationId,
    /// When it was carried out, or when its receipt was found damaged.
    pub at: Stamp,
}

/// The host's own few values. None can be told from anything else, so a
/// damaged one is not guessed.
pub(super) struct Meta(BTreeMap<String, Vec<u8>>);

impl Meta {
    /// Read them from the table itself: its index may be damaged.
    pub(super) fn read(conn: &Connection, shape: &Shape) -> Result<Self, Error> {
        let mut all = BTreeMap::new();
        shape.each(conn, table::META, |raw| {
            match (raw.get("k"), raw.get("v")) {
                (Value::Text(key), Value::Blob(value)) if raw.was(&raw.cells) => {
                    all.insert(key.clone(), value.clone());
                    Ok(())
                }
                (key, _) => Err(Error::damaged(format!("its own value {key:?}"))),
            }
        })?;
        Ok(Self(all))
    }

    pub(super) fn get(&self, key: &str) -> Option<&[u8]> {
        self.0.get(key).map(Vec::as_slice)
    }

    pub(super) fn fixed<const N: usize>(&self, key: &str) -> Result<[u8; N], Error> {
        let value = self.get(key).and_then(|value| value.try_into().ok());
        value.ok_or_else(|| Error::damaged(format!("its {key} is missing")))
    }

    /// Refuse a file that only a newer build reads correctly.
    pub(super) fn check_reader(&self) -> Result<(), Error> {
        let needs = u32::from_be_bytes(self.fixed("min_reader")?);
        if needs > READS {
            return Err(Error::TooNew {
                needs,
                reads: READS,
            });
        }
        Ok(())
    }
}

/// Whether the tables are there. They and the first rows are one commit, so
/// it has all of them or none.
pub(super) fn is_finished(conn: &Connection) -> Result<bool, Error> {
    let found = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'meta')",
        [],
        |row| row.get(0),
    )?;
    Ok(found)
}

/// Check every page, and build the indexes anew when only they are wrong.
/// Returns what was wrong with them.
///
/// In a transaction that must not be kept if this fails.
pub(super) fn check_pages(conn: &Connection) -> Result<Option<String>, Error> {
    let faults = page_faults(conn)?;
    let Some(first) = faults.into_iter().next() else {
        return Ok(None);
    };
    let again = conn
        .execute_batch("REINDEX")
        .map_err(Error::from)
        .and_then(|()| page_faults(conn));
    match again {
        Ok(left) if left.is_empty() => Ok(Some(first)),
        _ => Err(Error::damaged(first)),
    }
}

fn page_faults(conn: &Connection) -> Result<Vec<String>, Error> {
    let mut check = conn.prepare("PRAGMA integrity_check(1000000)")?;
    let found = check.query_map([], |row| row.get::<_, String>(0))?;
    let mut faults = found.collect::<Result<Vec<_>, _>>()?;
    // An empty column is one row's damage, and its checksum finds it.
    faults.retain(|fault| fault != "ok" && !fault.starts_with("NULL value in "));
    Ok(faults)
}

/// Every row of one table. One that is damaged beyond doubt is put right, and
/// of any other what its columns still say takes its place.
fn all<'s, T: Row>(
    conn: &Connection,
    shape: &'s Shape,
    now: Stamp,
    aside: &mut Aside<'s>,
) -> Result<Vec<T>, Error> {
    let mut rows = Vec::new();
    let mut found = Vec::new();
    shape.each(conn, T::DEF, |raw| {
        match rows::judge::<T>(&raw) {
            Judged::Whole(row) => rows.push(row),
            Judged::Mended(row, cells, why) => {
                rows.push(row);
                found.push((raw, why, Then::Write(cells)));
            }
            Judged::Damaged(why) => {
                let stand_in = T::stand_in(&raw.beside_text(), now);
                let then = stand_in
                    .as_ref()
                    .map_or(Then::Drop, |row| Then::StandIn(row.name()));
                rows.extend(stand_in);
                found.push((raw, why, then));
            }
        }
        Ok(())
    })?;
    aside.found.extend(found);
    Ok(rows)
}

/// The rows of a table nothing in the model comes from. Damaged ones leave
/// it.
fn others<'s>(
    conn: &Connection,
    shape: &'s Shape,
    def: &'static Def,
    aside: &mut Aside<'s>,
) -> Result<(), Error> {
    shape.each(conn, def, |raw| {
        if raw.is_whole() {
            return Ok(());
        }
        let (why, then) = if raw.was(&raw.cells) {
            let why = "its checksum was damaged, and is put right";
            (why, Then::Write(raw.cells.clone()))
        } else {
            ("it does not match its checksum", Then::Drop)
        };
        aside.found.push((raw, why.to_owned(), then));
        Ok(())
    })
}

/// Every receipt this build can read, and the ids of the rest.
fn receipts<'s>(
    conn: &Connection,
    shape: &'s Shape,
    now: Stamp,
    aside: &mut Aside<'s>,
) -> Result<(Vec<Receipt>, Vec<Claimed>), Error> {
    let (mut receipts, mut claimed) = (Vec::new(), Vec::new());
    shape.each(conn, table::RECEIPTS, |raw| {
        let stored = text(Some(raw.get("receipt")));
        let read = stored.and_then(|text| read_row::<Receipt>(text).ok());
        let id = key16(Some(raw.get("operation"))).map(OperationId::from_bytes);
        let at = stamp(number(Some(raw.get("at"))).unwrap_or_default());
        if raw.is_whole() {
            match (read, id) {
                (Some(receipt), Some(id)) if receipt.operation == id => receipts.push(receipt),
                // It was carried out, and that is all that can be told.
                (_, Some(operation)) => claimed.push(Claimed { operation, at }),
                (_, None) => {}
            }
            return Ok(());
        }
        if let Some(receipt) = &read {
            let [key] = rows::close_key(receipt.operation);
            let cells = raw.with(vec![key, rows::integer(receipt.at.as_millis())]);
            if raw.was(&cells) {
                receipts.push(receipt.clone());
                let why = "a column of it was damaged, and is put right";
                aside.found.push((raw, why.to_owned(), Then::Write(cells)));
                return Ok(());
            }
        }
        // Either id may be the damaged one, so both stay used.
        let said = read.map(|receipt| receipt.operation);
        let said = said.or_else(|| stored.and_then(id_in));
        let ids: BTreeSet<_> = id.into_iter().chain(said).collect();
        aside.claims.extend(&ids);
        let why = "it does not match its checksum; its request stays carried out";
        aside.found.push((raw, why.to_owned(), Then::Drop));
        Ok(())
    })?;
    let answered: BTreeSet<_> = receipts.iter().map(|receipt| receipt.operation).collect();
    let lost = aside.claims.iter().filter(|id| !answered.contains(id));
    claimed.extend(lost.map(|operation| Claimed {
        operation: *operation,
        at: now,
    }));
    Ok((receipts, claimed))
}

/// The request a damaged receipt still names.
fn id_in(text: &str) -> Option<OperationId> {
    let (_, rest) = text.split_once("\"operation\":\"")?;
    let (id, _) = rest.split_once('"')?;
    serde_json::from_value(id.into()).ok()
}

/// Everything the model is made of, whatever state it is in.
pub(super) fn everything<'s>(
    conn: &Connection,
    shape: &'s Shape,
    meta: &Meta,
    now: Stamp,
    aside: &mut Aside<'s>,
) -> Result<(Rows, Vec<Claimed>), Error> {
    let (receipts, claimed) = receipts(conn, shape, now, aside)?;
    let rows = Rows {
        host: HostKey::from_bytes(meta.fixed("host")?),
        intake: SessionKey::from_bytes(meta.fixed("intake")?),
        next_alias: Alias(u32::from_be_bytes(meta.fixed("next_alias")?)),
        sessions: all(conn, shape, now, aside)?,
        tabs: all(conn, shape, now, aside)?,
        blocks: all(conn, shape, now, aside)?,
        closes: all(conn, shape, now, aside)?,
        owed: all(conn, shape, now, aside)?,
        stops: all(conn, shape, now, aside)?,
        externals: all(conn, shape, now, aside)?,
        receipts,
    };
    for def in [
        table::META,
        table::PAYLOADS,
        table::RUNS,
        table::HOSTS,
        table::CALLERS,
        table::CREATORS,
        table::REGISTRATIONS,
        table::TOMBSTONES,
    ] {
        others(conn, shape, def, aside)?;
    }
    Ok((rows, claimed))
}

/// Every row ever set aside, oldest first, or only those nobody has seen.
pub(super) fn quarantine(
    conn: &Connection,
    shape: &Shape,
    unseen: bool,
) -> Result<Vec<SetAside>, Error> {
    let mut all = Vec::new();
    shape.each(conn, table::QUARANTINE, |raw| {
        let seen = number(Some(raw.get("seen"))).map(stamp);
        if !(unseen && seen.is_some()) {
            all.push(shelved(&raw, seen));
        }
        Ok(())
    })?;
    all.sort_by_key(|row| row.id);
    Ok(all)
}

fn shelved(raw: &Raw<'_>, seen: Option<Stamp>) -> SetAside {
    let words = |column| text(Some(raw.get(column))).unwrap_or_default().to_owned();
    let mut reason = words("reason");
    if !raw.is_whole() {
        reason.push_str("; this copy was damaged since");
    }
    SetAside {
        id: raw.rowid,
        table: words("source"),
        at: stamp(number(Some(raw.get("at"))).unwrap_or_default()),
        reason,
        record: match raw.get("record") {
            Value::Text(text) => text.clone().into_bytes(),
            Value::Blob(bytes) => bytes.clone(),
            other => format!("{other:?}").into_bytes(),
        },
        columns: words("columns"),
        seen,
    }
}
