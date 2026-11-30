//! The folder and the revision rows for one share.
//!
//! Opened once: the directory descriptor, the database, and the SHA-256
//! cache stay on the [`ShareStore`]. A command does not create the
//! directory, walk from `/`, or run DDL.

use std::collections::HashMap;
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::{Mutex, PoisonError};

use phux_beneath::{NodeKind, read_at, stat_fd, walk};
use phux_protocol::share::path::SharePath;
use phux_protocol::share::{
    MAX_SHARE_DATA, MAX_SHARE_FILE, MAX_SHARE_LIST, ShareAnswer, ShareCode, ShareEntry,
    ShareRequest,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

use super::cas;
use super::db;
use super::grep;

#[derive(Debug)]
pub(super) struct ShareStore {
    inner: Mutex<Inner>,
}

#[derive(Debug)]
pub(super) struct Inner {
    root: OwnedFd,
    db: Connection,
    stages: HashMap<String, Stage>,
    sha_cache: HashMap<StatKey, String>,
}

#[derive(Debug)]
pub(super) struct Stage {
    pub file: phux_beneath::StagedWrite,
    pub written: u64,
    pub hasher: Sha256,
    pub if_absent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StatKey {
    ino: u64,
    size: u64,
    mtime: i64,
    nsec: i64,
}

pub(super) struct Record {
    pub rev: u64,
    pub sha256: String,
    pub size: u64,
    pub too_large: bool,
}

pub(super) struct Opened {
    pub file: File,
    pub record: Record,
}

impl ShareStore {
    pub(super) fn open(root: &std::path::Path, database: &std::path::Path) -> Result<Self, String> {
        std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
        let root = phux_beneath::open_nofollow_absolute(root).map_err(|error| error.to_string())?;
        let db = db::open(database)?;
        Ok(Self {
            inner: Mutex::new(Inner {
                root,
                db,
                stages: HashMap::new(),
                sha_cache: HashMap::new(),
            }),
        })
    }

    pub(super) fn perform(
        &self,
        share: &str,
        credential: &str,
        request: ShareRequest,
    ) -> ShareAnswer {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        match request {
            ShareRequest::Read { path, offset, max } => inner.read(&path, offset, max),
            ShareRequest::Write {
                path,
                if_absent,
                idempotency_key,
                offset,
                data,
                end,
                base_rev,
            } => cas::write(
                &mut inner,
                share,
                credential,
                &cas::WriteReq {
                    path: &path,
                    if_absent,
                    key: idempotency_key.as_deref(),
                    offset,
                    data: &data,
                    end,
                    base_rev,
                },
            ),
            ShareRequest::Edit {
                path,
                old,
                new,
                base_rev,
            } => cas::edit(&mut inner, &path, &old, &new, base_rev),
            ShareRequest::Ls { prefix } => inner.ls(&prefix),
            ShareRequest::Rm { path, base_rev } => cas::remove(&mut inner, &path, base_rev),
            ShareRequest::Mv {
                from,
                to,
                from_rev,
                to_rev,
            } => cas::move_path(&mut inner, &from, &to, from_rev, to_rev),
            ShareRequest::Grep {
                prefix,
                pattern,
                fixed,
                context,
                max_matches,
                all,
            } => grep::search(
                &mut inner,
                &prefix,
                &pattern,
                fixed,
                context,
                max_matches,
                all,
            ),
        }
    }
}

impl Inner {
    pub(super) fn root(&self) -> BorrowedFd<'_> {
        self.root.as_fd()
    }

    pub(super) const fn db(&mut self) -> &mut Connection {
        &mut self.db
    }

    fn read(&mut self, path: &str, offset: u64, max: u32) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        let opened = match self.reconcile(&path) {
            Ok(Some(opened)) => opened,
            Ok(None) => return db::error(ShareCode::NotFound),
            Err(code) => return db::error(code),
        };
        if opened.record.too_large {
            return db::error(ShareCode::TooLarge);
        }
        let max = usize::try_from(max)
            .unwrap_or(MAX_SHARE_DATA)
            .min(MAX_SHARE_DATA);
        let data = match read_slice(&opened.file, offset, max, opened.record.size) {
            Ok(data) => data,
            Err(code) => return db::error(code),
        };
        ShareAnswer::Read {
            rev: opened.record.rev,
            sha256: opened.record.sha256,
            size: opened.record.size,
            offset,
            data,
        }
    }

    fn ls(&mut self, prefix: &str) -> ShareAnswer {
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
            let rev = self.listed_rev(&full, item.directory || item.symlink);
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
        }
    }

    fn listed_rev(&mut self, path: &str, skip: bool) -> u64 {
        if skip {
            return 0;
        }
        let Ok(path) = share_path(path) else {
            return 0;
        };
        self.reconcile(&path)
            .ok()
            .flatten()
            .map_or(0, |opened| opened.record.rev)
    }

    /// The file's current record. A stat change is re-hashed and stored as
    /// an `external` revision before the caller compares `base_rev`.
    pub(super) fn reconcile(&mut self, path: &SharePath) -> Result<Option<Opened>, ShareCode> {
        let file = match open_file(&self.root, path) {
            Ok(file) => file,
            Err(ShareCode::NotFound) => {
                self.forget(path.as_str())?;
                return Ok(None);
            }
            Err(code) => return Err(code),
        };
        let stat = stat_fd(file.as_fd()).map_err(|_| ShareCode::NotFound)?;
        if stat.kind != NodeKind::File {
            return Err(ShareCode::Forbidden);
        }
        let too_large = stat.size > MAX_SHARE_FILE;
        let row = db::file(&self.db, path.as_str()).map_err(|_| ShareCode::Forbidden)?;
        if let Some(row) = &row
            && same_stat(row, &stat)
        {
            self.remember_sha(&stat, &row.sha256);
            return Ok(Some(Opened {
                file,
                record: record_from(&stat, row.rev, row.sha256.clone(), too_large),
            }));
        }
        let sha = self.content_sha(&file, &stat, too_large)?;
        let rev = row.as_ref().map_or(1, |row| row.rev.saturating_add(1));
        self.store_external(path.as_str(), rev, &sha, &stat)?;
        Ok(Some(Opened {
            file,
            record: record_from(&stat, rev, sha, too_large),
        }))
    }

    fn content_sha(
        &mut self,
        file: &File,
        stat: &phux_beneath::FileStat,
        too_large: bool,
    ) -> Result<String, ShareCode> {
        if too_large {
            return Ok(String::new());
        }
        let key = stat_key(stat);
        if let Some(sha) = self.sha_cache.get(&key) {
            return Ok(sha.clone());
        }
        let sha = hash_file(file, stat.size)?;
        self.remember_sha(stat, &sha);
        Ok(sha)
    }

    fn store_external(
        &mut self,
        path: &str,
        rev: u64,
        sha: &str,
        stat: &phux_beneath::FileStat,
    ) -> Result<(), ShareCode> {
        let path = path.to_owned();
        let sha = sha.to_owned();
        let size = stat.size;
        let mtime = stat.mtime;
        let nsec = stat.mtime_nsec;
        let ino = stat.ino;
        db::commit_answer(
            &mut self.db,
            |conn| {
                db::upsert_file(
                    conn,
                    &db::Saved {
                        path: &path,
                        rev,
                        sha256: &sha,
                        size,
                        mtime,
                        mtime_nsec: nsec,
                        ino,
                        origin: db::ORIGIN_EXTERNAL,
                    },
                )
            },
            |seq| {
                let _ = seq;
                db::error(ShareCode::NotFound)
            },
            None,
        )
        .map(|_| ())
        .map_err(|_| ShareCode::Forbidden)
    }

    fn forget(&mut self, path: &str) -> Result<(), ShareCode> {
        let gone = db::file(&self.db, path)
            .map_err(|_| ShareCode::Forbidden)?
            .is_none();
        if gone {
            return Ok(());
        }
        let path = path.to_owned();
        db::commit_answer(
            &mut self.db,
            |conn| db::delete_file(conn, &path),
            |seq| {
                let _ = seq;
                db::error(ShareCode::NotFound)
            },
            None,
        )
        .map(|_| ())
        .map_err(|_| ShareCode::Forbidden)
    }

    pub(super) fn discard_stage(&mut self, path: &str) {
        self.stages.remove(path);
    }

    pub(super) fn take_stage(&mut self, path: &str) -> Option<Stage> {
        self.stages.remove(path)
    }

    pub(super) fn insert_stage(&mut self, path: String, stage: Stage) {
        self.stages.insert(path, stage);
    }

    pub(super) fn remember_written(&mut self, stat: &phux_beneath::FileStat, sha: &str) {
        self.remember_sha(stat, sha);
    }

    fn remember_sha(&mut self, stat: &phux_beneath::FileStat, sha: &str) {
        if self.sha_cache.len() >= 4096 {
            self.sha_cache.clear();
        }
        self.sha_cache.insert(stat_key(stat), sha.to_owned());
    }
}

const fn record_from(
    stat: &phux_beneath::FileStat,
    rev: u64,
    sha256: String,
    too_large: bool,
) -> Record {
    Record {
        rev,
        sha256,
        size: stat.size,
        too_large,
    }
}

const fn same_stat(row: &db::Row, stat: &phux_beneath::FileStat) -> bool {
    row.size == stat.size
        && row.mtime == stat.mtime
        && row.mtime_nsec == stat.mtime_nsec
        && row.ino == stat.ino
}

const fn stat_key(stat: &phux_beneath::FileStat) -> StatKey {
    StatKey {
        ino: stat.ino,
        size: stat.size,
        mtime: stat.mtime,
        nsec: stat.mtime_nsec,
    }
}

pub(super) fn share_path(path: &str) -> Result<SharePath, ShareCode> {
    SharePath::parse(path).map_err(|_| ShareCode::InvalidPath)
}

fn open_file(root: &OwnedFd, path: &SharePath) -> Result<File, ShareCode> {
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = walk(root.as_fd(), path.as_rel(), flags).map_err(|error| map_walk(error.kind()))?;
    Ok(File::from(fd))
}

pub(super) fn read_slice(
    file: &File,
    offset: u64,
    max: usize,
    size: u64,
) -> Result<Vec<u8>, ShareCode> {
    if offset >= size || max == 0 {
        return Ok(Vec::new());
    }
    let available = usize::try_from(size - offset).unwrap_or(max).min(max);
    let mut buf = vec![0_u8; available];
    let mut filled = 0;
    while filled < buf.len() {
        let n = read_at(
            file.as_fd(),
            offset + u64::try_from(filled).unwrap_or(offset),
            &mut buf[filled..],
        )
        .map_err(|_| ShareCode::NotFound)?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    buf.truncate(filled);
    Ok(buf)
}

fn hash_file(file: &File, size: u64) -> Result<String, ShareCode> {
    let mut hasher = Sha256::new();
    let mut offset = 0_u64;
    let mut buf = vec![0_u8; MAX_SHARE_DATA];
    while offset < size {
        let want = usize::try_from(size - offset)
            .unwrap_or(buf.len())
            .min(buf.len());
        let n = read_at(file.as_fd(), offset, &mut buf[..want]).map_err(|_| ShareCode::NotFound)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        offset += u64::try_from(n).unwrap_or(0);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub(super) const fn map_walk(kind: phux_beneath::ErrorKind) -> ShareCode {
    match kind {
        phux_beneath::ErrorKind::NotFound => ShareCode::NotFound,
        phux_beneath::ErrorKind::Symlink => ShareCode::Forbidden,
        _ => ShareCode::InvalidPath,
    }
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
