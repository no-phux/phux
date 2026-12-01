//! Compare-and-swap publish, edit, and move on the journaled store.
//!
//! A `base_rev` is checked against the file table after a scan, so an
//! external change is visible before the conditional write. The caller of
//! [`super::ShareStore::perform`] holds `&mut self`, so two commands on one
//! store cannot both observe the same revision.

use std::io::Read;
use std::os::fd::AsFd;

use phux_beneath::{NodeKind, ensure_parent, open_parent, rename_at, stat_fd, stat_name};
use phux_protocol::share::{MAX_SHARE_FILE, ShareAnswer, ShareChangeOp, ShareCode};
use sha2::{Digest, Sha256};

use super::super::db;
use super::super::journal;
use super::{map_write, open_file, share_path};

impl super::ShareStore {
    /// Revision and digest after noticing changes made outside phux.
    pub(super) fn observed(&mut self, path: &str) -> (u64, String) {
        let Ok(parsed) = share_path(path) else {
            return (0, String::new());
        };
        let stored = self.stored(path);
        let Ok(mut file) = open_file(&self.root, &parsed) else {
            return (stored.map_or(0, |(rev, _)| rev), String::new());
        };
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return (stored.map_or(0, |(rev, _)| rev), String::new());
        }
        let sha = hex::encode(Sha256::digest(&bytes));
        let Some((rev, stored_sha)) = stored else {
            return (0, sha);
        };
        if stored_sha == sha {
            return (rev, sha);
        }
        let (mtime_ns, ctime_ns) = crate::share::scan::stamp(self.root.as_fd(), parsed.as_rel());
        let key = self.key.clone();
        let actor = self.actor.clone();
        let noted = journal::published(
            &mut self.db,
            &key,
            &journal::FileNote {
                path: parsed.as_str(),
                sha256: &sha,
                size: bytes.len() as u64,
                mtime: mtime_ns / 1_000_000_000,
                mtime_ns: mtime_ns.rem_euclid(1_000_000_000),
                ctime_ns,
                ino: 0,
                actor: &actor,
                upload_id: None,
            },
        );
        match noted {
            Ok((rev, _)) => (rev, sha),
            Err(_) => (rev, sha),
        }
    }

    fn stored(&self, path: &str) -> Option<(u64, String)> {
        self.db
            .query_row(
                "SELECT rev, sha256 FROM files WHERE path = ?1",
                [path],
                |row| {
                    Ok((
                        u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                        row.get(1)?,
                    ))
                },
            )
            .ok()
    }

    pub(super) fn edit(
        &mut self,
        path: &str,
        old: &[u8],
        new: &[u8],
        base_rev: Option<u64>,
    ) -> ShareAnswer {
        let Ok(parsed) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if old.is_empty() {
            return db::error(ShareCode::Forbidden);
        }
        let (rev, sha) = self.observed(path);
        if let Some(expected) = base_rev
            && rev != expected
        {
            return db::stale(rev, sha);
        }
        let mut file = match open_file(&self.root, &parsed) {
            Ok(file) => file,
            Err(code) => return db::error(code),
        };
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return db::error(ShareCode::NotFound);
        }
        let Some(at) = find_once(&bytes, old) else {
            return db::error(ShareCode::Forbidden);
        };
        let mut next = Vec::with_capacity(bytes.len() - old.len() + new.len());
        next.extend_from_slice(&bytes[..at]);
        next.extend_from_slice(new);
        next.extend_from_slice(&bytes[at + old.len()..]);
        if next.len() as u64 > MAX_SHARE_FILE {
            return db::error(ShareCode::TooLarge);
        }
        let written =
            match phux_beneath::write_file(self.root.as_fd(), parsed.as_rel(), &next, false) {
                Ok(written) => written,
                Err(error) => return db::error(map_write(error.kind())),
            };
        let sha256 = hex::encode(Sha256::digest(&next));
        let (mtime_ns, ctime_ns) = crate::share::scan::stamp(self.root.as_fd(), parsed.as_rel());
        let key = self.key.clone();
        let actor = self.actor.clone();
        let Ok((rev, seq)) = journal::published(
            &mut self.db,
            &key,
            &journal::FileNote {
                path: parsed.as_str(),
                sha256: &sha256,
                size: written.size,
                mtime: written.mtime,
                mtime_ns,
                ctime_ns,
                ino: written.ino,
                actor: &actor,
                upload_id: None,
            },
        ) else {
            return db::error(ShareCode::Forbidden);
        };
        ShareAnswer::Edited {
            path: parsed.as_str().to_owned(),
            rev,
            sha256,
            size: written.size,
            seq,
        }
    }

    pub(super) fn relocate(
        &mut self,
        from: &str,
        to: &str,
        from_rev: Option<u64>,
        to_rev: Option<u64>,
    ) -> ShareAnswer {
        let Ok(from_path) = share_path(from) else {
            return db::error(ShareCode::InvalidPath);
        };
        let Ok(to_path) = share_path(to) else {
            return db::error(ShareCode::InvalidPath);
        };
        if from_path.as_str() == to_path.as_str() {
            return db::error(ShareCode::Forbidden);
        }
        let (source_rev, source_sha) = self.observed(from);
        if let Some(expected) = from_rev
            && source_rev != expected
        {
            return db::stale(source_rev, source_sha);
        }
        let (dest_rev, dest_sha) = self.observed(to);
        if let Some(expected) = to_rev
            && dest_rev != expected
        {
            return db::stale(dest_rev, dest_sha);
        }
        if to_rev.is_none() && dest_rev != 0 {
            return db::stale(dest_rev, dest_sha);
        }
        let (src_parent, src_name) = match open_parent(self.root.as_fd(), from_path.as_rel()) {
            Ok(opened) => opened,
            Err(error) => return db::error(map_write(error.kind())),
        };
        let (dst_parent, dst_name) = match ensure_parent(self.root.as_fd(), to_path.as_rel()) {
            Ok(opened) => opened,
            Err(error) => return db::error(map_write(error.kind())),
        };
        if let Ok(stat) = stat_name(src_parent.as_fd(), &src_name)
            && (stat.kind != NodeKind::File || stat.nlink > 1)
        {
            return db::error(ShareCode::Forbidden);
        }
        if let Ok(stat) = stat_name(dst_parent.as_fd(), &dst_name)
            && (stat.kind != NodeKind::File || stat.nlink > 1)
        {
            return db::error(ShareCode::Forbidden);
        }
        if rename_at(
            src_parent.as_fd(),
            &src_name,
            dst_parent.as_fd(),
            &dst_name,
            to_path.as_str(),
        )
        .is_err()
        {
            return db::error(ShareCode::Forbidden);
        }
        let Ok(fd) = phux_beneath::open_child(
            dst_parent.as_fd(),
            &dst_name,
            libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        ) else {
            return db::error(ShareCode::Forbidden);
        };
        let Ok(stat) = stat_fd(fd.as_fd()) else {
            return db::error(ShareCode::Forbidden);
        };
        let rev = source_rev.max(dest_rev).saturating_add(1);
        let sha = source_sha;
        let actor = self.actor.clone();
        let key = self.key.clone();
        let (_mtime_ns, ctime_ns) = crate::share::scan::stamp(self.root.as_fd(), to_path.as_rel());
        let moved = record_move(
            &mut self.db,
            &MoveRow {
                from: from_path.as_str(),
                to: to_path.as_str(),
                rev,
                sha: &sha,
                stat: &stat,
                ctime_ns,
                actor: &actor,
            },
        );
        let Ok(seq) = moved else {
            return db::error(ShareCode::Forbidden);
        };
        journal::poke(&key, seq);
        ShareAnswer::Moved {
            from: from_path.as_str().to_owned(),
            to: to_path.as_str().to_owned(),
            rev,
            sha256: sha,
            seq,
        }
    }
}

struct MoveRow<'a> {
    from: &'a str,
    to: &'a str,
    rev: u64,
    sha: &'a str,
    stat: &'a phux_beneath::FileStat,
    ctime_ns: i64,
    actor: &'a str,
}

fn record_move(db: &mut rusqlite::Connection, row: &MoveRow<'_>) -> Result<u64, String> {
    let tx = db.transaction().map_err(|error| error.to_string())?;
    db::delete_file(&tx, row.from)?;
    db::upsert_file(
        &tx,
        &db::FileStamp {
            path: row.to,
            rev: row.rev,
            sha256: row.sha,
            size: row.stat.size,
            mtime: row.stat.mtime,
            mtime_ns: row.stat.mtime_nsec,
            ctime_ns: row.ctime_ns,
            ino: row.stat.ino,
        },
    )?;
    let seq = journal::append_change(
        &tx,
        row.to,
        ShareChangeOp::Mv,
        row.rev,
        row.sha,
        row.stat.size,
        row.actor,
    )?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(seq)
}

/// Index of `needle` when it occurs once. More or fewer is `None`.
fn find_once(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let mut found = None;
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        if &haystack[at..at + needle.len()] == needle {
            if found.is_some() {
                return None;
            }
            found = Some(at);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}
