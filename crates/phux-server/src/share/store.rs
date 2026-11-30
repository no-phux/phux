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

pub(super) struct ShareStore {
    pub(super) root: std::os::fd::OwnedFd,
    pub(super) db: Connection,
}

impl ShareStore {
    pub(super) fn open(root: &Path, database: &Path) -> Result<Self, String> {
        phux_beneath::with_share_io(|| {
            std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
            let root =
                phux_beneath::open_nofollow_absolute(root).map_err(|error| error.to_string())?;
            let _ = phux_beneath::sweep_orphan_temps(root.as_fd());
            let db = db::open(database)?;
            let store = Self { root, db };
            store.sweep_expired();
            Ok(store)
        })
    }

    pub(super) fn perform(
        &self,
        request: ShareRequest,
        cfg: &phux_config::ShareCfg,
        credential: &str,
    ) -> ShareAnswer {
        phux_beneath::with_share_io(|| match request {
            ShareRequest::Read { path, offset, max } => self.read(&path, offset, max, cfg),
            ShareRequest::Write {
                path,
                if_absent,
                idempotency_key,
                offset,
                data,
                end,
            } => self.write(
                &path,
                if_absent,
                idempotency_key.as_deref(),
                offset,
                &data,
                end,
                &ShareCtx { cfg, credential },
            ),
            ShareRequest::Ls { prefix } => self.ls(&prefix, cfg),
            ShareRequest::Rm { path } => self.remove(&path, cfg, credential),
            ShareRequest::Restore { path } => self.restore(&path, cfg),
        })
    }

    fn read(&self, path: &str, offset: u64, max: u32, cfg: &phux_config::ShareCfg) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if excluded(&path, cfg) {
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
        let limit = file_limit(cfg);
        if meta.len() > limit {
            return db::refusal(ShareCode::TooLarge, format!("file limit is {limit} bytes"));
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

    #[allow(
        clippy::too_many_arguments,
        reason = "path, chunk, and the share rail stay separate arguments at the call"
    )]
    fn write(
        &self,
        path: &str,
        if_absent: bool,
        key: Option<&str>,
        offset: u64,
        data: &[u8],
        end: bool,
        ctx: &ShareCtx<'_>,
    ) -> ShareAnswer {
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if excluded(&path, ctx.cfg) {
            return db::error(ShareCode::Forbidden);
        }
        if data.len() > MAX_SHARE_DATA {
            return db::refusal(
                ShareCode::TooLarge,
                format!("request limit is {MAX_SHARE_DATA} bytes"),
            );
        }
        if let Some(key) = key
            && let Ok(Some(answer)) = db::idempotent(&self.db, key)
        {
            return answer;
        }
        if !super::rate::admit(
            ctx.credential,
            data.len() as u64,
            ctx.cfg.write_rate_bytes,
            ctx.cfg.write_rate_window_secs,
        ) {
            return db::refusal(
                ShareCode::TooLarge,
                format!(
                    "write rate limit is {} bytes per {}s",
                    ctx.cfg.write_rate_bytes, ctx.cfg.write_rate_window_secs
                ),
            );
        }
        let prior = db::staged(&self.db, path.as_str()).ok().flatten();
        let (mut bytes, staged_absent) = if offset == 0 {
            (Vec::new(), if_absent)
        } else {
            match prior {
                Some((bytes, absent)) if bytes.len() as u64 == offset => (bytes, absent),
                _ => return db::error(ShareCode::Forbidden),
            }
        };
        let limit = file_limit(ctx.cfg);
        if bytes.len() as u64 + data.len() as u64 > limit {
            return db::refusal(ShareCode::TooLarge, format!("file limit is {limit} bytes"));
        }
        bytes.extend_from_slice(data);
        let absent = staged_absent || if_absent;
        if !end {
            if db::save_staged(&self.db, path.as_str(), &bytes, absent).is_err() {
                return db::error(ShareCode::Forbidden);
            }
            let seq = db::seq(&self.db).unwrap_or(0);
            return ShareAnswer::Write {
                rev: 0,
                sha256: String::new(),
                size: bytes.len() as u64,
                seq,
                staged: true,
            };
        }
        if let Some(answer) = over_share(&self.db, path.as_str(), bytes.len() as u64, ctx.cfg) {
            return answer;
        }
        let written = match write_file(self.root.as_fd(), path.as_rel(), &bytes, absent) {
            Ok(written) => written,
            Err(error) => {
                let _ = db::clear_staged(&self.db, path.as_str());
                return db::error(map_write(error.kind()));
            }
        };
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let previous = db::file(&self.db, path.as_str()).ok().flatten();
        let rev = previous.map_or(1, |row| row.rev.saturating_add(1));
        let Ok(seq) = db::commit_publish(
            &self.db,
            path.as_str(),
            rev,
            &sha256,
            written.size,
            written.mtime,
            written.ino,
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
        if let Some(key) = key {
            let _ = db::remember(&self.db, key, &answer);
        }
        answer
    }

    fn ls(&self, prefix: &str, cfg: &phux_config::ShareCfg) -> ShareAnswer {
        let dir = if prefix.is_empty() {
            match self.root.try_clone() {
                Ok(fd) => fd,
                Err(_) => return db::error(ShareCode::Forbidden),
            }
        } else {
            let Ok(path) = share_path(prefix) else {
                return db::error(ShareCode::InvalidPath);
            };
            if excluded(&path, cfg) {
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
            if phux_protocol::share::path::is_store_component(&item.name) {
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
        }
    }
}

pub(super) fn share_path(path: &str) -> Result<SharePath, ShareCode> {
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

struct ShareCtx<'a> {
    cfg: &'a phux_config::ShareCfg,
    credential: &'a str,
}

fn over_share(
    conn: &Connection,
    path: &str,
    next_len: u64,
    cfg: &phux_config::ShareCfg,
) -> Option<ShareAnswer> {
    let Ok(used) = db::bytes_used(conn) else {
        return Some(db::error(ShareCode::Forbidden));
    };
    let old = db::file_bytes(conn, path).unwrap_or(0);
    let next = used.saturating_sub(old).saturating_add(next_len);
    (next > cfg.max_share_bytes).then(|| {
        db::refusal(
            ShareCode::TooLarge,
            format!("share limit is {} bytes", cfg.max_share_bytes),
        )
    })
}

fn excluded(path: &SharePath, cfg: &phux_config::ShareCfg) -> bool {
    phux_protocol::share::path::path_is_excluded(path, &cfg.excludes)
}

fn file_limit(cfg: &phux_config::ShareCfg) -> u64 {
    cfg.max_file_bytes.min(MAX_SHARE_FILE)
}

const fn dir_flags() -> libc::c_int {
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC
}
