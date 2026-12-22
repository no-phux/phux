//! Reading everything back when a server starts.

use phux_core::block::{Alias, HostKey, Receipt, Rows, read_row};
use phux_core::{OperationId, SessionKey, Stamp};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension as _, Transaction};

use super::error::Error;
use super::mend::{Aside, SetAside};
use super::rows::{self, Row, stamp};
use super::schema::READS;

/// A request that was carried out and whose answer can't be told: its receipt
/// is damaged, or it came from 1.x. Its id stays used, so a retry is refused
/// and never run a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claimed {
    /// The request.
    pub operation: OperationId,
    /// When it was carried out.
    pub at: Stamp,
}

pub(super) fn meta(conn: &Connection, key: &str) -> Result<Option<Vec<u8>>, Error> {
    let found = conn
        .prepare_cached("SELECT v FROM meta WHERE k = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    Ok(found)
}

pub(super) fn fixed<const N: usize>(conn: &Connection, key: &str) -> Result<[u8; N], Error> {
    let bytes = meta(conn, key)?;
    bytes
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| Error::Damaged(format!("its {key} is missing or unreadable")))
}

/// Whether anything was ever kept in the file. Its tables and first rows are
/// one commit, so it has all of them or none.
pub(super) fn is_finished(conn: &Connection) -> Result<bool, Error> {
    let found = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'meta')",
        [],
        |row| row.get(0),
    )?;
    Ok(found)
}

/// Refuse a file that only a newer build reads correctly.
pub(super) fn check_reader(conn: &Connection) -> Result<(), Error> {
    let needs = u32::from_be_bytes(fixed(conn, "min_reader")?);
    if needs > READS {
        return Err(Error::TooNew {
            needs,
            reads: READS,
        });
    }
    Ok(())
}

/// Every row of one table. One that can't be read is set aside, and what its
/// columns still say takes its place.
fn all<T: Row>(tx: &Transaction<'_>, now: Stamp, aside: &mut Aside) -> Result<Vec<T>, Error> {
    let sql = format!(
        "SELECT rowid, record, {} FROM {}",
        T::COLUMNS.join(", "),
        T::TABLE
    );
    let mut statement = tx.prepare(&sql)?;
    let mut found = statement.query([])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        let columns = (2..2 + T::COLUMNS.len())
            .map(|at| row.get::<_, Value>(at))
            .collect::<Result<Vec<_>, _>>();
        // Text that is not UTF-8 fails already here.
        let (columns, read) = match columns {
            Ok(columns) => {
                let read = rows::read::<T>(&row.get_ref(1)?, &columns);
                (columns, read)
            }
            Err(error) => (Vec::new(), Err(error.to_string())),
        };
        match read {
            Ok(row) => rows.push(row),
            Err(reason) => {
                let stand_in = T::stand_in(&columns, now);
                aside.unreadable(
                    T::TABLE,
                    row.get(0)?,
                    stand_in.as_ref().map(Row::name),
                    reason,
                );
                rows.extend(stand_in);
            }
        }
    }
    Ok(rows)
}

/// Every receipt this build can read, oldest first, and the ids of the rest.
/// An unreadable one stays where it is until its time is up.
fn receipts(tx: &Transaction<'_>) -> Result<(Vec<Receipt>, Vec<Claimed>), Error> {
    let mut statement = tx.prepare("SELECT operation, at, receipt FROM receipts ORDER BY at")?;
    let mut found = statement.query([])?;
    let (mut receipts, mut claimed) = (Vec::new(), Vec::new());
    while let Some(row) = found.next()? {
        // No request can carry an id that is not 16 bytes.
        let Some(id) = rows::key16(row.get::<_, Value>(0).ok().as_ref()) else {
            continue;
        };
        let operation = OperationId::from_bytes(id);
        let text = row.get_ref(2)?;
        let read = text
            .as_str()
            .ok()
            .and_then(|text| read_row::<Receipt>(text).ok());
        match read.filter(|receipt| receipt.operation == operation) {
            Some(receipt) => receipts.push(receipt),
            None => claimed.push(Claimed {
                operation,
                at: stamp(row.get(1).unwrap_or_default()),
            }),
        }
    }
    Ok((receipts, claimed))
}

/// Everything the model is made of, whatever state it is in.
pub(super) fn everything(
    tx: &Transaction<'_>,
    now: Stamp,
    aside: &mut Aside,
) -> Result<(Rows, Vec<Claimed>), Error> {
    let (receipts, claimed) = receipts(tx)?;
    let rows = Rows {
        host: HostKey::from_bytes(fixed(tx, "host")?),
        intake: SessionKey::from_bytes(fixed(tx, "intake")?),
        next_alias: Alias(u32::from_be_bytes(fixed(tx, "next_alias")?)),
        sessions: all(tx, now, aside)?,
        tabs: all(tx, now, aside)?,
        blocks: all(tx, now, aside)?,
        closes: all(tx, now, aside)?,
        owed: all(tx, now, aside)?,
        stops: all(tx, now, aside)?,
        externals: all(tx, now, aside)?,
        receipts,
    };
    Ok((rows, claimed))
}

/// Every row ever set aside, oldest first.
pub(super) fn quarantine(conn: &Connection) -> Result<Vec<SetAside>, Error> {
    let mut statement =
        conn.prepare("SELECT source, at, reason, record FROM quarantine ORDER BY rowid")?;
    let rows = statement.query_map([], |row| {
        Ok(SetAside {
            table: row.get(0)?,
            at: stamp(row.get(1)?),
            reason: row.get(2)?,
            record: match row.get_ref(3)? {
                rusqlite::types::ValueRef::Text(bytes) | rusqlite::types::ValueRef::Blob(bytes) => {
                    bytes.to_vec()
                }
                other => format!("{other:?}").into_bytes(),
            },
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
