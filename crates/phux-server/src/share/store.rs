//! The folder and the revision rows for one share.

use std::fs::File;
use std::io::Read;
use std::os::fd::AsFd;
use std::path::Path;

use phux_beneath::{read_at, stat_fd, walk, write_file};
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
pub(super) use super::store_live::{BLOCK_OPEN, full_reads, live_for};

pub(super) struct ShareStore {
    pub(super) root: std::os::fd::OwnedFd,
    /// Resolved folder this descriptor was opened on.
    root_path: std::path::PathBuf,
    pub(super) db: Connection,
    /// Database path. Waiters and writers share this key.
    pub(super) key: String,
    pub(super) actor: String,
    /// Bulk-delete rail key. The owner shares one key across connections.
    pub(super) rail: String,
    pub(super) rail_window: u64,
    pub(super) file_limit: u64,
    share_limit: u64,
    write_rate: u64,
    write_rate_window: u64,
    pub(super) trash_ttl: u64,
    pub(super) excludes: Vec<String>,
    lens: journal::FeedLens,
    /// Folder name. Rows are filtered as this share.
    share: String,
    /// In-progress uploads, appended on disk. Keyed by actor, path, and id.
    stages: std::collections::HashMap<String, cas::Pending>,
}

pub(super) struct WriteChunk<'a> {
    path: &'a str,
    if_absent: bool,
    key: Option<&'a str>,
    upload_id: Option<&'a str>,
    offset: u64,
    data: &'a [u8],
    end: bool,
    base_rev: Option<u64>,
}

impl ShareStore {
    pub(super) fn open(root: &Path, database: &Path) -> Result<Self, String> {
        #[cfg(test)]
        if super::store_live::BLOCK_OPEN.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root_path = root.to_path_buf();
        let root = phux_beneath::open_nofollow_absolute(root).map_err(|error| error.to_string())?;
        let _ = phux_beneath::sweep_share_root(root.as_fd());
        let db = db::open(database)?;
        journal::migrate(&db)?;
        let key = database.to_string_lossy().into_owned();
        if let Ok(head) = db::seq(&db) {
            journal::note_head(&key, head);
        }
        #[cfg(test)]
        super::store_live::note_live(database, 1);
        let store = Self {
            root,
            root_path,
            db,
            key,
            actor: String::new(),
            rail: "owner".to_owned(),
            rail_window: phux_config::DEFAULT_SHARE_BULK_DELETE_WINDOW_SECS,
            file_limit: phux_config::DEFAULT_SHARE_FILE_BYTES.min(MAX_SHARE_FILE),
            share_limit: phux_config::DEFAULT_SHARE_BYTES,
            write_rate: phux_config::DEFAULT_SHARE_WRITE_RATE_BYTES,
            write_rate_window: phux_config::DEFAULT_SHARE_WRITE_RATE_WINDOW_SECS,
            trash_ttl: phux_config::DEFAULT_SHARE_TRASH_TTL_SECS,
            excludes: phux_protocol::share::path::DEFAULT_EXCLUDES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            lens: journal::FeedLens::owner(),
            share: String::new(),
            stages: std::collections::HashMap::new(),
        };
        store.sweep_expired();
        Ok(store)
    }

    pub(super) fn set_limits(&mut self, cfg: &phux_config::ShareCfg) {
        self.file_limit = cfg.max_file_bytes.min(MAX_SHARE_FILE);
        self.share_limit = cfg.max_share_bytes;
        self.write_rate = cfg.write_rate_bytes;
        self.write_rate_window = cfg.write_rate_window_secs;
        self.trash_ttl = cfg.trash_ttl_secs;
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
        super::store_live::note_live(Path::new(&self.key), -1);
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
        self.sweep_expired();
        self.prune_stages();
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
            ShareRequest::Restore { path } => self.restore(&path),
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
        if let Some(answer) = self.read_known(&file, path.as_str(), offset, max) {
            return answer;
        }
        #[cfg(test)]
        super::store_live::note_full_read();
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
            return db::refusal(
                ShareCode::TooLarge,
                format!("request limit is {MAX_SHARE_DATA} bytes"),
            );
        }
        if excluded(&path, &self.excludes) {
            return db::error(ShareCode::Forbidden);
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
                        self.discard_stage(path_text, upload.id);
                    }
                    return answer;
                }
                Ok(None) => {}
                Err(_) => return db::error(ShareCode::Forbidden),
            }
        }
        if chunk.offset == 0 && chunk.end && chunk.data.len() as u64 > self.file_limit {
            return db::refusal(
                ShareCode::TooLarge,
                format!("file limit is {} bytes", self.file_limit),
            );
        }
        if let Some(answer) = self.over_share(path.as_str(), chunk.data.len() as u64, 0) {
            return answer;
        }
        if let Some(answer) = self.over_rate(true, chunk.data.len() as u64) {
            return answer;
        }
        if !(chunk.offset == 0 && chunk.end) {
            return self.append_chunk(&path, chunk);
        }
        let bytes = chunk.data;
        let absent = chunk.if_absent;
        if let Some(expected) = chunk.base_rev {
            let (rev, sha) = self.observed(path.as_str());
            if rev != expected {
                return db::stale(rev, sha);
            }
        }
        let written = match write_file(self.root.as_fd(), path.as_rel(), bytes, absent) {
            Ok(written) => written,
            Err(error) => {
                if let Some(upload) = &upload {
                    let _ = upload.clear(&self.db);
                }
                return db::error(map_write(error.kind()));
            }
        };
        let sha256 = hex::encode(Sha256::digest(bytes));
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
    phux_protocol::share::path::is_store_component(name)
}

fn excluded(path: &SharePath, excludes: &[String]) -> bool {
    phux_protocol::share::path::path_is_excluded(path, excludes)
}

impl ShareStore {
    fn over_rate(&self, publishing: bool, bytes: u64) -> Option<ShareAnswer> {
        if !publishing
            || super::rate::admit(&self.rail, bytes, self.write_rate, self.write_rate_window)
        {
            return None;
        }
        Some(db::refusal(
            ShareCode::TooLarge,
            format!(
                "write rate limit is {} bytes per {}s",
                self.write_rate, self.write_rate_window
            ),
        ))
    }

    fn over_share(&self, path: &str, next_len: u64, staged_here: u64) -> Option<ShareAnswer> {
        let Ok(used) = db::bytes_used(&self.db) else {
            return Some(db::error(ShareCode::Forbidden));
        };
        let old = db::file_size(&self.db, path).unwrap_or(0);
        let live = self.staged_live_bytes();
        // `staged_here` is a sqlite stage already inside `used`. Live append
        // stages are only in memory, so they are added once.
        let next = used
            .saturating_sub(old)
            .saturating_sub(staged_here)
            .saturating_add(live)
            .saturating_add(next_len);
        (next > self.share_limit).then(|| {
            db::refusal(
                ShareCode::TooLarge,
                format!("share limit is {} bytes", self.share_limit),
            )
        })
    }
}

pub(super) const fn dir_flags() -> libc::c_int {
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC
}
