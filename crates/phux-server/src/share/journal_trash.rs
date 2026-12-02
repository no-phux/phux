//! Trash and restore rows in the change journal.

use phux_protocol::share::ShareChangeOp;
use phux_protocol::share::path::SharePath;
use rusqlite::Connection;

use super::db;
use super::journal::{self, poke};

/// What a restore writes back into the file table and the journal.
pub(super) struct RestoreNote<'a> {
    pub path: &'a str,
    pub rev: u64,
    pub sha256: &'a str,
    pub size: u64,
    pub mtime: i64,
    pub mtime_ns: i64,
    pub ctime_ns: i64,
    pub ino: u64,
    pub trash_seq: u64,
    pub actor: &'a str,
}

/// Record a removal that moved the file into trash.
///
/// `trash.seq` is the sequence peeked before the rename. The bump inside
/// this transaction must land on it, or the caller undoes the rename.
pub(super) fn trashed(
    conn: &mut Connection,
    key: &str,
    trash: &db::TrashInsert,
    actor: &str,
) -> Result<u64, String> {
    if SharePath::parse(&trash.path).is_err() {
        return Err("path".to_owned());
    }
    let tx = journal::immediate(conn)?;
    let previous = journal::tracked_one(&tx, &trash.path)?;
    db::delete_file(&tx, &trash.path)?;
    let (rev, sha256, size) = previous.map_or_else(
        || (trash.rev, trash.sha256.clone(), trash.size),
        |row| (row.rev, row.sha256, row.size),
    );
    let seq = journal::append(
        &tx,
        &trash.path,
        ShareChangeOp::Rm,
        rev,
        &sha256,
        size,
        actor,
    )?;
    if seq != trash.seq {
        return Err("share sequence moved".to_owned());
    }
    db::insert_trash(
        &tx,
        &db::TrashInsert {
            seq,
            path: trash.path.clone(),
            name: trash.name.clone(),
            rev,
            sha256,
            size,
            expires: trash.expires,
        },
    )?;
    journal::retain_count(&tx)?;
    if db::remove_should_fail() {
        return Err("remove commit failed".to_owned());
    }
    tx.commit().map_err(|error| error.to_string())?;
    poke(key, seq);
    Ok(seq)
}

/// Put a trashed file back. One transaction updates the file table, drops
/// the trash row, and appends a journal row.
pub(super) fn restored(
    conn: &mut Connection,
    key: &str,
    note: &RestoreNote<'_>,
) -> Result<u64, String> {
    if SharePath::parse(note.path).is_err() {
        return Err("path".to_owned());
    }
    let tx = journal::immediate(conn)?;
    db::upsert_file(
        &tx,
        &db::FileStamp {
            path: note.path,
            rev: note.rev,
            sha256: note.sha256,
            size: note.size,
            mtime: note.mtime,
            mtime_ns: note.mtime_ns,
            ctime_ns: note.ctime_ns,
            ino: note.ino,
        },
    )?;
    db::delete_trash(&tx, note.trash_seq)?;
    let op = if note.rev <= 1 {
        ShareChangeOp::Create
    } else {
        ShareChangeOp::Write
    };
    let seq = journal::append(
        &tx,
        note.path,
        op,
        note.rev,
        note.sha256,
        note.size,
        note.actor,
    )?;
    journal::retain_count(&tx)?;
    tx.commit().map_err(|error| error.to_string())?;
    poke(key, seq);
    Ok(seq)
}
