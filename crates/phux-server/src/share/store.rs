//! The folder and the revision rows for one share.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::Path;

use phux_beneath::{NodeKind, read_at, stat_fd, stat_name, walk, write_file};
use phux_protocol::share::path::SharePath;
use phux_protocol::share::{
    MAX_SHARE_DATA, MAX_SHARE_FILE, MAX_SHARE_LIST, ShareAnswer, ShareCode, ShareEntry,
    ShareRequest,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::db;

#[path = "cas.rs"]
mod cas;
use super::grep;
use super::journal;

#[cfg(test)]
pub(super) fn full_reads() -> u64 {
    FULL_READS.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
fn note_full_read() {
    FULL_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
static FULL_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(super) fn opens_for(database: &Path) -> usize {
    open_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&database.to_string_lossy().into_owned())
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
fn note_open(database: &Path) {
    let key = database.to_string_lossy().into_owned();
    *open_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(key)
        .or_insert(0) += 1;
}

#[cfg(test)]
fn open_counts() -> &'static std::sync::Mutex<std::collections::HashMap<String, usize>> {
    static OPENS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    &OPENS
}

pub(super) struct ShareStore {
    root: std::os::fd::OwnedFd,
    /// Resolved folder this descriptor was opened on.
    root_path: std::path::PathBuf,
    db: Connection,
    /// Database path. Waiters and writers share this key.
    key: String,
    actor: String,
    lens: journal::FeedLens,
}

struct WriteChunk<'a> {
    path: &'a str,
    if_absent: bool,
    key: Option<&'a str>,
    upload_id: Option<&'a str>,
    offset: u64,
    data: &'a [u8],
    end: bool,
    base_rev: Option<u64>,
}

impl WriteChunk<'_> {
    fn assemble(
        &self,
        db: &Connection,
        upload: Option<&db::Upload<'_>>,
    ) -> Result<(Vec<u8>, bool), ShareCode> {
        let (mut bytes, staged_absent) = if self.offset == 0 {
            (Vec::new(), self.if_absent)
        } else {
            match upload.and_then(|upload| upload.staged(db).ok().flatten()) {
                Some((bytes, absent)) if bytes.len() as u64 == self.offset => (bytes, absent),
                _ => return Err(ShareCode::Forbidden),
            }
        };
        if bytes.len() as u64 + self.data.len() as u64 > MAX_SHARE_FILE {
            return Err(ShareCode::TooLarge);
        }
        bytes.extend_from_slice(self.data);
        Ok((bytes, staged_absent || self.if_absent))
    }
}

impl ShareStore {
    pub(super) fn open(root: &Path, database: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root_path = root.to_path_buf();
        let root = phux_beneath::open_nofollow_absolute(root).map_err(|error| error.to_string())?;
        let db = db::open(database)?;
        journal::migrate(&db)?;
        let key = database.to_string_lossy().into_owned();
        if let Ok(head) = db::seq(&db) {
            journal::note_head(&key, head);
        }
        #[cfg(test)]
        note_open(database);
        Ok(Self {
            root,
            root_path,
            db,
            key,
            actor: String::new(),
            lens: journal::FeedLens::owner(),
        })
    }

    /// Database path this store waits and wakes on.
    pub(super) fn key(&self) -> &str {
        &self.key
    }

    /// Folder the store was opened on. A later command reuses the store only
    /// when the configured path still resolves to this folder.
    pub(super) fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// Credential id recorded on journal rows this store writes.
    pub(super) fn set_actor(&mut self, actor: &str) {
        actor.clone_into(&mut self.actor);
    }

    pub(super) fn set_lens(&mut self, lens: journal::FeedLens) {
        self.lens = lens;
    }

    pub(super) fn perform(&mut self, request: ShareRequest) -> ShareAnswer {
        match request {
            ShareRequest::Read { path, offset, max } => self.read(&path, offset, max),
            ShareRequest::Write {
                path,
                if_absent,
                idempotency_key,
                upload_id,
                offset,
                data,
                end,
                base_rev,
            } => self.write(&WriteChunk {
                path: &path,
                if_absent,
                key: idempotency_key.as_deref(),
                upload_id: upload_id.as_deref(),
                offset,
                data: &data,
                end,
                base_rev,
            }),
            ShareRequest::Edit {
                path,
                old,
                new,
                base_rev,
            } => self.edit(&path, &old, &new, base_rev),
            ShareRequest::Mv {
                from,
                to,
                from_rev,
                to_rev,
            } => self.relocate(&from, &to, from_rev, to_rev),
            ShareRequest::Grep {
                prefix,
                pattern,
                fixed,
                context,
                max_matches,
                all,
            } => grep::search(
                &self.root,
                &prefix,
                &pattern,
                fixed,
                context,
                max_matches,
                all,
            ),
            ShareRequest::Ls { prefix } => self.ls(&prefix),
            ShareRequest::Rm { path, base_rev } => self.remove(&path, base_rev),
            ShareRequest::Changes { after, limit, .. } => self
                .poll_changes(after, limit)
                .unwrap_or_else(|_| db::error(ShareCode::Forbidden)),
        }
    }

    /// Journal rows after `after`, without waiting. A read-only transaction:
    /// it does not retain rows and does not take the write lock.
    pub(super) fn poll_changes(&mut self, after: u64, limit: u32) -> Result<ShareAnswer, String> {
        let lens = self.lens.clone();
        journal::poll_read(&mut self.db, after, limit, &lens)
    }

    /// Look for files changed outside phux.
    pub(super) fn scan(&mut self) -> Result<(), String> {
        super::scan::run(self.root.as_fd(), &mut self.db, &self.key)
    }

    fn read(&self, path: &str, offset: u64, max: u32) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        let max = usize::try_from(max)
            .unwrap_or(MAX_SHARE_DATA)
            .min(MAX_SHARE_DATA);
        let file = match open_file(&self.root, &path) {
            Ok(file) => file,
            Err(code) => return db::error(code),
        };
        let meta = match file.metadata() {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return db::error(ShareCode::Forbidden),
            Err(_) => return db::error(ShareCode::NotFound),
        };
        if meta.len() > MAX_SHARE_FILE {
            return db::error(ShareCode::TooLarge);
        }
        if let Some(answer) = self.read_known(&file, path.as_str(), offset, max) {
            return answer;
        }
        #[cfg(test)]
        note_full_read();
        let mut all = Vec::new();
        let mut file = file;
        if file.read_to_end(&mut all).is_err() {
            return db::error(ShareCode::NotFound);
        }
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(all.len());
        let end = start.saturating_add(max).min(all.len());
        let data = all[start..end].to_vec();
        let sha256 = hex::encode(Sha256::digest(&all));
        let row = db::file(&self.db, path.as_str()).ok().flatten();
        ShareAnswer::Read {
            rev: row.as_ref().map_or(0, |row| row.rev),
            sha256,
            size: all.len() as u64,
            offset,
            data,
        }
    }

    /// A slice of a file whose stored stamp still matches. `None` when the
    /// file has to be hashed.
    fn read_known(&self, file: &File, path: &str, offset: u64, max: usize) -> Option<ShareAnswer> {
        let stat = stat_fd(file.as_fd()).ok()?;
        let row = db::identity(&self.db, path).ok().flatten()?;
        let mtime_ns = stat
            .mtime
            .saturating_mul(1_000_000_000)
            .saturating_add(stat.mtime_nsec);
        if row.size != stat.size || row.mtime_ns != mtime_ns || row.ino != stat.ino {
            return None;
        }
        let data = read_window(file, offset, max, stat.size).ok()?;
        Some(ShareAnswer::Read {
            rev: row.rev,
            sha256: row.sha256,
            size: stat.size,
            offset,
            data,
        })
    }

    fn write(&mut self, chunk: &WriteChunk<'_>) -> ShareAnswer {
        let Ok(path) = share_path(chunk.path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if chunk.data.len() > MAX_SHARE_DATA {
            return db::error(ShareCode::TooLarge);
        }
        let actor = self.actor.clone();
        let path_text = path.as_str();
        let upload = match chunk.upload_id {
            Some(id) if valid_upload_id(id) => Some(db::Upload {
                actor: &actor,
                path: path_text,
                id,
            }),
            None if chunk.offset == 0 && chunk.end => None,
            _ => return db::error(ShareCode::Forbidden),
        };
        if let Some(key) = chunk.key {
            match db::idempotent(&self.db, &actor, path_text, key) {
                Ok(Some(answer)) => {
                    if let Some(upload) = &upload {
                        let _ = upload.clear(&self.db);
                    }
                    return answer;
                }
                Ok(None) => {}
                Err(_) => return db::error(ShareCode::Forbidden),
            }
        }
        let (bytes, absent) = match chunk.assemble(&self.db, upload.as_ref()) {
            Ok(assembled) => assembled,
            Err(code) => return db::error(code),
        };
        if !chunk.end {
            return self.stage_write(upload.as_ref(), &bytes, absent);
        }
        if let Some(expected) = chunk.base_rev {
            let (rev, sha) = self.observed(path.as_str());
            if rev != expected {
                return db::stale(rev, sha);
            }
        }
        let written = match write_file(self.root.as_fd(), path.as_rel(), &bytes, absent) {
            Ok(written) => written,
            Err(error) => {
                if let Some(upload) = &upload {
                    let _ = upload.clear(&self.db);
                }
                return db::error(map_write(error.kind()));
            }
        };
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let (mtime_ns, ctime_ns) = super::scan::stamp(self.root.as_fd(), path.as_rel());
        let share_key = self.key.clone();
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
                upload_id: chunk.upload_id,
            },
        ) else {
            return db::error(ShareCode::Forbidden);
        };
        let answer = ShareAnswer::Write {
            rev,
            sha256,
            size: written.size,
            seq,
            staged: false,
        };
        if let Some(key) = chunk.key {
            let _ = db::remember(&self.db, &actor, path_text, key, &answer);
        }
        answer
    }

    fn stage_write(
        &self,
        upload: Option<&db::Upload<'_>>,
        bytes: &[u8],
        absent: bool,
    ) -> ShareAnswer {
        let Some(upload) = upload else {
            return db::error(ShareCode::Forbidden);
        };
        if upload.save(&self.db, bytes, absent).is_err() {
            return db::error(ShareCode::Forbidden);
        }
        ShareAnswer::Write {
            rev: 0,
            sha256: String::new(),
            size: bytes.len() as u64,
            seq: db::seq(&self.db).unwrap_or(0),
            staged: true,
        }
    }

    fn ls(&self, prefix: &str) -> ShareAnswer {
        let dir = if prefix.is_empty() {
            match self.root.try_clone() {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::Forbidden),
            }
        } else {
            let Ok(path) = share_path(prefix) else {
                return db::error(ShareCode::InvalidPath);
            };
            match walk(self.root.as_fd(), path.as_rel(), dir_flags()) {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::NotFound),
            }
        };
        let Ok((found, _)) = phux_beneath::list(dir, MAX_SHARE_LIST) else {
            return db::error(ShareCode::Forbidden);
        };
        let mut entries = Vec::new();
        for item in found {
            if reserved(&item.name) {
                continue;
            }
            let full = if prefix.is_empty() {
                item.name.clone()
            } else {
                format!("{prefix}/{}", item.name)
            };
            let rev = db::file(&self.db, &full)
                .ok()
                .flatten()
                .map_or(0, |row| row.rev);
            entries.push(ShareEntry {
                name: item.name,
                directory: item.directory,
                size: if item.directory { 0 } else { item.size },
                rev,
            });
        }
        ShareAnswer::Ls {
            prefix: prefix.to_owned(),
            entries,
            baselined: journal::listing_baselined(&self.db),
        }
    }

    fn remove(&mut self, path: &str, base_rev: Option<u64>) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if let Some(expected) = base_rev {
            let (rev, sha) = self.observed(path.as_str());
            if rev != expected {
                return db::stale(rev, sha);
            }
        }
        let parent = match path.as_rel().parent() {
            Some(parent) => match walk(self.root.as_fd(), &parent, dir_flags()) {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::NotFound),
            },
            None => match self.root.try_clone() {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::Forbidden),
            },
        };
        let name = path.as_rel().file_name();
        if let Ok(stat) = stat_name(parent.as_fd(), name)
            && (stat.kind != NodeKind::File || stat.nlink > 1)
        {
            return db::error(ShareCode::Forbidden);
        }
        if unlink(&parent, name).is_err() {
            return db::error(ShareCode::NotFound);
        }
        let actor = self.actor.clone();
        let key = self.key.clone();
        let Ok(seq) = journal::removed(&mut self.db, &key, path.as_str(), &actor) else {
            return db::error(ShareCode::Forbidden);
        };
        ShareAnswer::Removed {
            path: path.as_str().to_owned(),
            seq,
        }
    }
}

fn valid_upload_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

pub(super) fn share_path(path: &str) -> Result<SharePath, ShareCode> {
    SharePath::parse(path).map_err(|_| ShareCode::InvalidPath)
}

fn read_window(file: &File, offset: u64, max: usize, size: u64) -> Result<Vec<u8>, ()> {
    let start = offset.min(size);
    let len = usize::try_from(size - start).unwrap_or(usize::MAX).min(max);
    let mut buf = vec![0u8; len];
    let mut filled = 0usize;
    while filled < len {
        let at = start + u64::try_from(filled).unwrap_or(u64::MAX);
        match read_at(file.as_fd(), at, &mut buf[filled..]) {
            Ok(0) => return Err(()),
            Ok(n) => filled += n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Err(()),
        }
    }
    Ok(buf)
}

fn open_file(root: &std::os::fd::OwnedFd, path: &SharePath) -> Result<File, ShareCode> {
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = walk(root.as_fd(), path.as_rel(), flags).map_err(|error| match error.kind() {
        phux_beneath::ErrorKind::NotFound => ShareCode::NotFound,
        phux_beneath::ErrorKind::Symlink => ShareCode::Forbidden,
        _ => ShareCode::InvalidPath,
    })?;
    Ok(File::from(fd))
}

pub(super) const fn map_walk(kind: phux_beneath::ErrorKind) -> ShareCode {
    map_write(kind)
}

pub(super) const fn map_write(kind: phux_beneath::ErrorKind) -> ShareCode {
    match kind {
        phux_beneath::ErrorKind::NotFound => ShareCode::NotFound,
        phux_beneath::ErrorKind::Invalid => ShareCode::InvalidPath,
        phux_beneath::ErrorKind::Exists
        | phux_beneath::ErrorKind::HardLink
        | phux_beneath::ErrorKind::Symlink
        | phux_beneath::ErrorKind::Io => ShareCode::Forbidden,
    }
}

fn reserved(name: &str) -> bool {
    SharePath::parse(name).is_err()
}

pub(super) const fn dir_flags() -> libc::c_int {
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC
}

fn unlink(dir: &std::os::fd::OwnedFd, name: &str) -> Result<(), ()> {
    let Ok(c_name) = std::ffi::CString::new(name) else {
        return Err(());
    };
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    // The flag is zero, so a symlink is removed and not followed.
    let rc = unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) };
    if rc == 0 { Ok(()) } else { Err(()) }
}

use std::os::fd::AsRawFd;
