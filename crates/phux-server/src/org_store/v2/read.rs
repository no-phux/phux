//! Reading everything back when a server starts.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Alias, Block, BlockKey, External, HostKey, Kept, Owed, PendingClose, PendingStop, Receipt,
    Rows, Run, Session, Tab, read_row,
};
use phux_core::{OperationId, SessionKey, Stamp};
use rusqlite::Connection;
use rusqlite::types::Value;

use super::error::Error;
use super::mend::{Aside, SetAside, Then};
use super::rows::{self, Judged, Row, key16, number, stamp, text};
use super::schema::READS;
use super::table::{self, Cells, Def, Raw, Shape};
use super::write::Db;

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
pub(super) fn check_pages(db: &Db<'_>) -> Result<Option<String>, Error> {
    let faults = page_faults(db.tx)?;
    let Some(first) = faults.into_iter().next() else {
        return Ok(None);
    };
    let built = table::ALL.iter().try_for_each(|def| {
        if table::build_indexes(db.tx, def)? {
            return Ok(());
        }
        tell_apart(db, def)
    });
    match built.and_then(|()| page_faults(db.tx)) {
        Ok(left) if left.is_empty() => Ok(Some(first)),
        _ => Err(Error::damaged(first)),
    }
}

/// Damage gave two rows of a table the same key or number, so no index can
/// hold both. Put right what the checksums prove, before anything is looked
/// up in the table; what still repeats another row is set aside.
fn tell_apart(db: &Db<'_>, def: &'static Def) -> Result<(), Error> {
    let mut whole = Vec::new();
    let mut damaged = Vec::new();
    db.shape.each(db.tx, def, |raw| {
        if raw.is_whole() {
            whole.push(raw);
        } else {
            damaged.push((prove(&raw), raw));
        }
        Ok(())
    })?;
    table::clear(db.tx, def)?;
    // Those that are certain first, so that no other can take their place.
    damaged.sort_by_key(|(proof, _)| proof.is_none());
    let whole = whole.into_iter().map(|raw| (None, raw));
    for (proof, raw) in whole.chain(damaged) {
        let (cells, why) = proof.unzip();
        if let Some(why) = why {
            db.shelve_raw(&raw, &why)?;
        }
        if !table::put_back(db.tx, &raw, cells)? {
            db.shelve_raw(&raw, "damage gave it the key or number of another row")?;
        }
    }
    Ok(())
}

/// What a damaged row was, and what was wrong with it, when its checksum
/// proves it.
fn prove<'s>(raw: &Raw<'s>) -> Option<(Cells<'s>, String)> {
    fn by_text<'s, T: Row>(raw: &Raw<'s>) -> Option<(Cells<'s>, String)> {
        match rows::judge::<T>(raw) {
            Judged::Mended(_, cells, why) => Some((cells, why)),
            _ => None,
        }
    }
    let of_records = [
        (Session::DEF, by_text::<Session> as fn(&Raw<'s>) -> _),
        (Tab::DEF, by_text::<Tab>),
        (Block::DEF, by_text::<Block>),
        (PendingClose::DEF, by_text::<PendingClose>),
        (Owed::DEF, by_text::<Owed>),
        (PendingStop::DEF, by_text::<PendingStop>),
        (External::DEF, by_text::<External>),
        (table::RECEIPTS, |raw| {
            let (_, cells) = receipt_was(raw)?;
            Some((cells, COLUMN_RIGHTED.to_owned()))
        }),
        (table::RUNS, run_was),
    ];
    let known = of_records.iter().find(|(def, _)| def.name == raw.def.name);
    known.and_then(|(_, prove)| prove(raw)).or_else(|| {
        let why = "its checksum was damaged, and is put right";
        raw.was(&raw.cells)
            .then(|| (raw.cells.clone(), why.to_owned()))
    })
}

const COLUMN_RIGHTED: &str = "a column of it was damaged, and is put right";

/// A damaged receipt whose text and checksum agree.
fn receipt_was<'s>(raw: &Raw<'s>) -> Option<(Receipt, Cells<'s>)> {
    let receipt = read_row::<Receipt>(text(Some(raw.get("receipt")))?).ok()?;
    let [key] = rows::close_key(receipt.operation);
    let cells = raw.with(vec![key, rows::integer(receipt.at.as_millis())]);
    raw.was(&cells).then_some((receipt, cells))
}

/// A past run, whose text has its number.
fn run_was<'s>(raw: &Raw<'s>) -> Option<(Cells<'s>, String)> {
    let run = read_row::<Kept<Run>>(text(Some(raw.get("record")))?).ok()?;
    let number = rows::integer(run.id.get());
    let cells = raw.with(vec![raw.get("block").clone(), number]);
    raw.was(&cells).then(|| (cells, COLUMN_RIGHTED.to_owned()))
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
        let (why, then) = prove(&raw).map_or_else(
            || ("it does not match its checksum".to_owned(), Then::Drop),
            |(cells, why)| (why, Then::Write(cells)),
        );
        aside.found.push((raw, why, then));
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
        if let Some((receipt, cells)) = receipt_was(&raw) {
            receipts.push(receipt);
            aside
                .found
                .push((raw, COLUMN_RIGHTED.to_owned(), Then::Write(cells)));
            return Ok(());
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
        table::HOMES,
        table::TOMBSTONES,
    ] {
        others(conn, shape, def, aside)?;
    }
    Ok((rows, claimed))
}

/// Take what is said of a block out of everything set aside.
///
/// A damaged text can't be edited, so all of it goes when it is about the
/// block or holds its name. Where the block only has its place, in a layout,
/// it holds no name.
pub(super) fn forget(db: &Db<'_>, block: BlockKey, name: Option<&str>) -> Result<(), Error> {
    let key = block.to_string();
    let hex = hex::encode(block.as_bytes());
    let name = name.map(serde_json::to_string).transpose()?;
    let mut found = Vec::new();
    db.shape.each(db.tx, table::QUARANTINE, |raw| {
        let texts = ["record", "columns", "reason"].map(|column| match raw.get(column) {
            Value::Text(text) => text.clone(),
            Value::Blob(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            _ => String::new(),
        });
        let has = |what: &str| texts.iter().any(|text| text.contains(what));
        let is_layout = matches!(text(Some(raw.get("source"))), Some("tabs" | "sessions"));
        let is_about = !is_layout && (has(&key) || has(&hex));
        if is_about || name.as_deref().is_some_and(has) {
            found.push(raw);
        }
        Ok(())
    })?;
    for raw in found {
        let mut cells = raw.cells.clone();
        for (column, value) in &mut cells {
            match *column {
                "record" => *value = rows::text_value(""),
                "columns" => *value = rows::text_value("{}"),
                "reason" => {
                    let why = "damaged, and cleared: it was about something no longer shared";
                    *value = rows::text_value(why);
                }
                _ => {}
            }
        }
        table::rewrite(db.tx, &raw, cells)?;
    }
    Ok(())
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
