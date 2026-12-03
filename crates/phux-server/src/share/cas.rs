//! Compare-and-swap publish, edit, and move on the journaled store.
//!
//! A `base_rev` is checked against the file table after a scan, so an
//! external change is visible before the conditional write. The caller of
//! [`super::ShareStore::perform`] holds `&mut self`, so two commands on one
//! store cannot both observe the same revision.

use std::io::Read;
use std::os::fd::AsFd;

use phux_beneath::{NodeKind, ensure_parent, open_parent, rename_at, stat_fd, stat_name};
use phux_protocol::share::{ShareAnswer, ShareChangeOp, ShareCode};
use sha2::{Digest, Sha256};

use super::super::db;
use super::super::journal;
use super::{map_write, open_file, share_path};

impl super::ShareStore {
    /// Revision and digest after noticing changes made outside phux.
    pub(in crate::share) fn observed(&mut self, path: &str) -> (u64, String) {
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
        if let Some(answer) = self.refuse_excluded(&parsed) {
            return answer;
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
        if let Some(answer) = self.admit_publish(parsed.as_str(), next.len() as u64) {
            return answer;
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
        if let Some(answer) = self.refuse_excluded(&from_path) {
            return answer;
        }
        if let Some(answer) = self.refuse_excluded(&to_path) {
            return answer;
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

/// One upload being appended. The temporary file is the only copy of the bytes.
pub(super) struct Pending {
    file: phux_beneath::StagedWrite,
    written: u64,
    if_absent: bool,
    hasher: Sha256,
    /// Unix seconds when this upload started. Older than an hour is abandoned.
    created: i64,
}

impl super::ShareStore {
    pub(super) fn discard_stage(&self, path: &str, id: &str) {
        let key = stage_key(&self.actor, path, id);
        self.with_stages(|stages, _reserved| {
            stages.remove(&key);
        });
    }

    /// Extend the upload's temporary file. A finished chunk is renamed into place.
    pub(super) fn append_chunk(
        &mut self,
        path: &phux_protocol::share::path::SharePath,
        chunk: &super::WriteChunk<'_>,
    ) -> ShareAnswer {
        let Some(id) = chunk.upload_id else {
            return db::error(ShareCode::Forbidden);
        };
        let key = stage_key(&self.actor, path.as_str(), id);
        if chunk.offset == 0 && !self.begin_stage(&key, path) {
            return db::error(ShareCode::Forbidden);
        }
        let added = u64::try_from(chunk.data.len()).unwrap_or(u64::MAX);
        let Some(written) =
            self.with_stages(|stages, _reserved| stages.get(&key).map(|pending| pending.written))
        else {
            return db::error(ShareCode::Forbidden);
        };
        if written != chunk.offset {
            return db::error(ShareCode::Forbidden);
        }
        if written.saturating_add(added) > self.file_limit {
            return super::super::db::refusal(
                ShareCode::TooLarge,
                format!("file limit is {} bytes", self.file_limit),
            );
        }
        #[cfg(test)]
        {
            // After the unlocked offset and file-limit check, before
            // extend_stage rechecks both under the stage lock. Two extends
            // meet here, so dropping the recheck lets both append.
            super::super::wait_stage_quota_gate();
        }
        if chunk.end
            && let Some(expected) = chunk.base_rev
        {
            let (rev, sha) = self.observed(path.as_str());
            if rev != expected {
                return db::stale(rev, sha);
            }
        }
        if let Err(answer) = self.extend_stage(
            &key,
            path.as_str(),
            chunk.offset,
            chunk.data,
            chunk.if_absent,
        ) {
            return answer;
        }
        if !chunk.end {
            let size = self.with_stages(|stages, _reserved| {
                stages.get(&key).map_or(0, |pending| pending.written)
            });
            return staged_answer(&self.db, size);
        }
        let answer = self.finish_stage(&key, path, chunk.upload_id);
        if let Some(key) = chunk.key
            && matches!(answer, ShareAnswer::Write { staged: false, .. })
        {
            let _ = db::remember(&self.db, &self.actor, path.as_str(), key, &answer);
        }
        answer
    }

    fn begin_stage(&self, key: &str, path: &phux_protocol::share::path::SharePath) -> bool {
        self.prune_stages();
        let Ok(file) = phux_beneath::stage_in_parent(self.root.as_fd(), path.as_rel()) else {
            return false;
        };
        #[cfg(test)]
        super::super::wait_stage_cap_gate();
        let prefix = format!("{}\0", self.actor);
        let max = usize::try_from(super::super::db::MAX_LIVE_STAGES_PER_ACTOR).unwrap_or(8);
        self.with_stages(|stages, _reserved| {
            stages.remove(key);
            let count = stages
                .keys()
                .filter(|existing| existing.starts_with(&prefix))
                .count();
            if count >= max {
                return false;
            }
            stages.insert(
                key.to_owned(),
                Pending {
                    file,
                    written: 0,
                    if_absent: false,
                    hasher: Sha256::new(),
                    created: now_secs(),
                },
            );
            true
        })
    }

    pub(super) fn staged_live_bytes(&self) -> u64 {
        self.with_stages(|stages, reserved| {
            stages.values().map(|pending| pending.written).sum::<u64>() + *reserved
        })
    }

    pub(in crate::share) fn prune_stages(&self) {
        let cutoff = now_secs().saturating_sub(super::super::db::STAGE_TTL_SECS);
        self.with_stages(|stages, _reserved| {
            stages.retain(|_, pending| pending.created > cutoff);
        });
    }

    #[cfg(test)]
    pub(in crate::share) fn backdate_stages(&self) {
        self.with_stages(|stages, _reserved| {
            for pending in stages.values_mut() {
                pending.created = 0;
            }
        });
    }

    fn extend_stage(
        &self,
        key: &str,
        path: &str,
        offset: u64,
        data: &[u8],
        if_absent: bool,
    ) -> Result<(), ShareAnswer> {
        self.with_stages(|stages, reserved| {
            let Some(pending) = stages.get(key) else {
                return Err(db::error(ShareCode::Forbidden));
            };
            let added = u64::try_from(data.len()).unwrap_or(u64::MAX);
            if pending.written != offset {
                return Err(db::error(ShareCode::Forbidden));
            }
            if pending.written.saturating_add(added) > self.file_limit {
                return Err(super::super::db::refusal(
                    ShareCode::TooLarge,
                    format!("file limit is {} bytes", self.file_limit),
                ));
            }
            let live = stages.values().map(|pending| pending.written).sum::<u64>() + *reserved;
            if let Some(answer) = self.quota_with_live(path, added, live) {
                return Err(answer);
            }
            let Some(pending) = stages.get_mut(key) else {
                return Err(db::error(ShareCode::Forbidden));
            };
            if pending.file.append_at(pending.written, data).is_err() {
                return Err(db::error(ShareCode::Forbidden));
            }
            pending.hasher.update(data);
            pending.written = pending.written.saturating_add(added);
            pending.if_absent = pending.if_absent || if_absent;
            Ok(())
        })
    }

    fn finish_stage(
        &mut self,
        key: &str,
        path: &phux_protocol::share::path::SharePath,
        upload_id: Option<&str>,
    ) -> ShareAnswer {
        let Some(pending) = self.with_stages(|stages, _reserved| stages.remove(key)) else {
            return db::error(ShareCode::Forbidden);
        };
        let sha256 = hex::encode(pending.hasher.finalize());
        let if_absent = pending.if_absent;
        let written = match pending.file.publish(path.as_rel().file_name(), if_absent) {
            Ok(written) => written,
            Err(error) => return db::error(map_write(error.kind())),
        };
        let (mtime_ns, ctime_ns) = crate::share::scan::stamp(self.root.as_fd(), path.as_rel());
        let share_key = self.key.clone();
        let actor = self.actor.clone();
        let Ok((rev, seq)) = journal::published(
            &mut self.db,
            &share_key,
            &journal::FileNote {
                path: path.as_str(),
                sha256: &sha256,
                size: written.size,
                mtime: written.mtime,
                mtime_ns,
                ctime_ns,
                ino: written.ino,
                actor: &actor,
                upload_id,
            },
        ) else {
            return db::error(ShareCode::Forbidden);
        };
        ShareAnswer::Write {
            rev,
            sha256,
            size: written.size,
            seq,
            staged: false,
        }
    }
}

fn now_secs() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    )
    .unwrap_or(i64::MAX)
}

fn stage_key(actor: &str, path: &str, id: &str) -> String {
    format!("{actor}\0{path}\0{id}")
}

#[path = "stage_book.rs"]
mod stage_book;

fn staged_answer(db: &rusqlite::Connection, size: u64) -> ShareAnswer {
    ShareAnswer::Write {
        rev: 0,
        sha256: String::new(),
        size,
        seq: db::seq(db).unwrap_or(0),
        staged: true,
    }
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
