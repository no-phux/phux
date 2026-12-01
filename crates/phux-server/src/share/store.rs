//! The folder and the revision rows for one share.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::Path;

use phux_beneath::{walk, write_file};
use phux_protocol::share::path::SharePath;
use phux_protocol::share::{
    MAX_SHARE_DATA, MAX_SHARE_FILE, MAX_SHARE_LIST, ShareAnswer, ShareCode, ShareEntry,
    ShareRequest,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::db;
use super::journal;

#[cfg(test)]
pub(super) fn live_for(database: &Path) -> usize {
    live_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&database.to_string_lossy().into_owned())
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
#[allow(
    clippy::significant_drop_tightening,
    reason = "the live count is updated while the map lock is held"
)]
fn note_live(database: &Path, delta: isize) {
    let key = database.to_string_lossy().into_owned();
    let mut counts = live_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = counts.entry(key).or_insert(0);
    if delta.is_negative() {
        *count = count.saturating_sub(delta.unsigned_abs());
    } else {
        *count += usize::try_from(delta).unwrap_or(0);
    }
}

#[cfg(test)]
fn live_counts() -> &'static std::sync::Mutex<std::collections::HashMap<String, usize>> {
    static LIVE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    &LIVE
}

#[cfg(test)]
pub(super) static BLOCK_OPEN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(super) struct ShareStore {
    root: std::os::fd::OwnedFd,
    db: Connection,
    /// Database path. Waiters and writers share this key.
    key: String,
    actor: String,
    /// Bulk-delete rail key. The owner shares one key across connections.
    rail: String,
    rail_window: u64,
    file_limit: u64,
    share_limit: u64,
    excludes: Vec<String>,
    lens: journal::FeedLens,
    /// Folder name. Rows are filtered as this share.
    share: String,
}

struct WriteChunk<'a> {
    path: &'a str,
    if_absent: bool,
    key: Option<&'a str>,
    upload_id: Option<&'a str>,
    offset: u64,
    data: &'a [u8],
    end: bool,
}

impl WriteChunk<'_> {
    fn assemble(
        &self,
        db: &Connection,
        upload: Option<&db::Upload<'_>>,
        limit: u64,
    ) -> Result<(Vec<u8>, bool), ShareCode> {
        let (mut bytes, staged_absent) = if self.offset == 0 {
            (Vec::new(), self.if_absent)
        } else {
            match upload.and_then(|upload| upload.staged(db).ok().flatten()) {
                Some((bytes, absent)) if bytes.len() as u64 == self.offset => (bytes, absent),
                _ => return Err(ShareCode::Forbidden),
            }
        };
        if bytes.len() as u64 + self.data.len() as u64 > limit {
            return Err(ShareCode::TooLarge);
        }
        bytes.extend_from_slice(self.data);
        Ok((bytes, staged_absent || self.if_absent))
    }
}

impl ShareStore {
    pub(super) fn open(root: &Path, database: &Path) -> Result<Self, String> {
        #[cfg(test)]
        if BLOCK_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root = phux_beneath::open_nofollow_absolute(root).map_err(|error| error.to_string())?;
        let _ = phux_beneath::sweep_share_root(root.as_fd());
        let db = db::open(database)?;
        journal::migrate(&db)?;
        let key = database.to_string_lossy().into_owned();
        if let Ok(head) = db::seq(&db) {
            journal::note_head(&key, head);
        }
        #[cfg(test)]
        note_live(database, 1);
        Ok(Self {
            root,
            db,
            key,
            actor: String::new(),
            rail: "owner".to_owned(),
            rail_window: phux_config::DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS,
            file_limit: phux_config::DEFAULT_SHARE_FILE_BYTES.min(MAX_SHARE_FILE),
            share_limit: phux_config::DEFAULT_SHARE_BYTES,
            excludes: phux_protocol::share::path::DEFAULT_EXCLUDES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            lens: journal::FeedLens::owner(),
            share: String::new(),
        })
    }

    pub(super) fn set_limits(&mut self, cfg: &phux_config::ShareCfg) {
        self.file_limit = cfg.max_file_bytes.min(MAX_SHARE_FILE);
        self.share_limit = cfg.max_share_bytes;
        self.excludes.clone_from(&cfg.excludes);
    }

    pub(super) fn set_rail(&mut self, key: &str, window_secs: u64) {
        key.clone_into(&mut self.rail);
        self.rail_window = window_secs;
    }

    pub(super) fn set_share(&mut self, share: &str) {
        share.clone_into(&mut self.share);
    }
}

impl Drop for ShareStore {
    fn drop(&mut self) {
        #[cfg(test)]
        note_live(Path::new(&self.key), -1);
    }
}

impl ShareStore {
    /// Database path this store waits and wakes on.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "tests identify a store by its database path")
    )]
    pub(super) fn key(&self) -> &str {
        &self.key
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
            } => self.write(&WriteChunk {
                path: &path,
                if_absent,
                key: idempotency_key.as_deref(),
                upload_id: upload_id.as_deref(),
                offset,
                data: &data,
                end,
            }),
            ShareRequest::Ls { prefix } => self.ls(&prefix),
            ShareRequest::Rm { path } => self.remove(&path),
            ShareRequest::Changes { after, limit, .. } => self
                .poll_changes(after, limit)
                .unwrap_or_else(|_| db::error(ShareCode::Forbidden)),
        }
    }

    /// Journal rows after `after`, without waiting. A read-only transaction:
    /// it does not retain rows and does not take the write lock.
    pub(super) fn poll_changes(&mut self, after: u64, limit: u32) -> Result<ShareAnswer, String> {
        let lens = self.lens.clone();
        journal::poll_read(&mut self.db, after, limit, &lens, &self.share)
    }

    /// Look for files changed outside phux.
    pub(super) fn scan(&mut self) -> Result<(), String> {
        super::scan::run(self.root.as_fd(), &mut self.db, &self.key)
    }

    fn read(&self, path: &str, offset: u64, max: u32) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if excluded(&path, &self.excludes) {
            return db::error(ShareCode::Forbidden);
        }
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
        if meta.len() > self.file_limit {
            return db::refusal(
                ShareCode::TooLarge,
                format!("file limit is {} bytes", self.file_limit),
            );
        }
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

    fn write(&mut self, chunk: &WriteChunk<'_>) -> ShareAnswer {
        let Ok(path) = share_path(chunk.path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if chunk.data.len() > MAX_SHARE_DATA {
            return db::refusal(
                ShareCode::TooLarge,
                format!("request limit is {MAX_SHARE_DATA} bytes"),
            );
        }
        if excluded(&path, &self.excludes) {
            return db::error(ShareCode::Forbidden);
        }
        let actor = &self.actor;
        let path_text = path.as_str();
        let upload = match chunk.upload_id {
            Some(id) if valid_upload_id(id) => Some(db::Upload {
                actor,
                path: path_text,
                id,
            }),
            None if chunk.offset == 0 && chunk.end => None,
            _ => return db::error(ShareCode::Forbidden),
        };
        if let Some(key) = chunk.key {
            match db::idempotent(&self.db, actor, path_text, key) {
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
        let (bytes, absent) = match chunk.assemble(&self.db, upload.as_ref(), self.file_limit) {
            Ok(assembled) => assembled,
            Err(ShareCode::TooLarge) => {
                return db::refusal(
                    ShareCode::TooLarge,
                    format!("file limit is {} bytes", self.file_limit),
                );
            }
            Err(code) => return db::error(code),
        };
        if let Some(answer) = self.over_share(path.as_str(), bytes.len() as u64) {
            return answer;
        }
        if !chunk.end {
            return self.stage_write(upload.as_ref(), &bytes, absent);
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
                actor,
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
            let _ = db::remember(&self.db, actor, path_text, key, &answer);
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
            if excluded(&path, &self.excludes) {
                return db::error(ShareCode::Forbidden);
            }
            match walk(self.root.as_fd(), path.as_rel(), dir_flags()) {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::NotFound),
            }
        };
        let Ok((found, _)) = phux_beneath::list_share(dir, MAX_SHARE_LIST) else {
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

    fn remove(&mut self, path: &str) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if excluded(&path, &self.excludes) {
            return db::error(ShareCode::Forbidden);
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
        if unlink(&parent, path.as_rel().file_name()).is_err() {
            return db::error(ShareCode::NotFound);
        }
        let actor = self.actor.clone();
        let key = self.key.clone();
        let Ok(seq) = journal::removed(&mut self.db, &key, path.as_str(), &actor) else {
            return db::error(ShareCode::Forbidden);
        };
        super::record_share_rm(&self.rail, self.rail_window);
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

fn share_path(path: &str) -> Result<SharePath, ShareCode> {
    SharePath::parse(path).map_err(|_| ShareCode::InvalidPath)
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

const fn map_write(kind: phux_beneath::ErrorKind) -> ShareCode {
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
    phux_protocol::share::path::is_store_component(name)
}

fn excluded(path: &SharePath, excludes: &[String]) -> bool {
    phux_protocol::share::path::path_is_excluded(path, excludes)
}

impl ShareStore {
    fn over_share(&self, path: &str, next_len: u64) -> Option<ShareAnswer> {
        let Ok(used) = db::bytes_used(&self.db) else {
            return Some(db::error(ShareCode::Forbidden));
        };
        let old = db::file_size(&self.db, path).unwrap_or(0);
        let next = used.saturating_sub(old).saturating_add(next_len);
        (next > self.share_limit).then(|| {
            db::refusal(
                ShareCode::TooLarge,
                format!("share limit is {} bytes", self.share_limit),
            )
        })
    }
}

const fn dir_flags() -> libc::c_int {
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
