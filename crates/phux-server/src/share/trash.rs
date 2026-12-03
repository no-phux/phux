//! Move a removed file into `.phux-share/trash/<seq>-<name>` and put it back.

use std::ffi::{CStr, CString};
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{SystemTime, UNIX_EPOCH};

use phux_protocol::share::path::{SharePath, path_is_excluded};
use phux_protocol::share::{ShareAnswer, ShareCode};
use sha2::{Digest, Sha256};

use super::db::{self, TrashInsert};
use super::journal;
use super::store::{self, ShareStore};

use store::share_path;

impl ShareStore {
    pub(super) fn remove(&mut self, path: &str, base_rev: Option<u64>) -> ShareAnswer {
        self.sweep_expired();
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        // Exclude before `observed`. A stale answer would return the revision
        // and digest of a file the caller is not allowed to read.
        if let Some(answer) = self.refuse_excluded(&path) {
            return answer;
        }
        if let Some(expected) = base_rev {
            let (rev, sha) = self.observed(path.as_str());
            if rev != expected {
                return db::stale(rev, sha);
            }
        }
        let parent = match parent_fd(&self.root, &path) {
            Ok(fd) => fd,
            Err(code) => return db::error(code),
        };
        let name = path.as_rel().file_name();
        let Some(stat) = lstat(&parent, name) else {
            return db::error(ShareCode::NotFound);
        };
        let kind = stat.st_mode & libc::S_IFMT;
        if kind == libc::S_IFDIR {
            return db::error(ShareCode::NotFound);
        }
        // A symlink, fifo, or device is not a share file. Renaming it would
        // take the name out of the tree, including a link to somewhere else.
        if kind != libc::S_IFREG {
            return db::error(ShareCode::Forbidden);
        }
        let size = u64::try_from(stat.st_size).unwrap_or(0);
        let tracked = db::tracked(&self.db, path.as_str()).ok().flatten();
        let rev = tracked.as_ref().map_or(0, |row| row.rev);
        let sha = tracked.map_or_else(
            || hash_fd(&parent, name).unwrap_or_default(),
            |row| row.sha256,
        );
        let Ok(seq) = db::next_seq(&self.db) else {
            return db::error(ShareCode::Forbidden);
        };
        let trash_name = format!("{seq}-{name}");
        let Ok(trash) = trash_dir(&self.root) else {
            return db::error(ShareCode::Forbidden);
        };
        if rename_at(&parent, name, &trash, &trash_name).is_err() {
            return db::error(ShareCode::NotFound);
        }
        let row = TrashInsert {
            seq,
            path: path.as_str().to_owned(),
            name: trash_name.clone(),
            rev,
            sha256: sha,
            size,
            expires: now_secs().saturating_add(i64::try_from(self.trash_ttl).unwrap_or(i64::MAX)),
        };
        let actor = self.actor.clone();
        let key = self.key.clone();
        let Ok(seq) = journal::trashed(&mut self.db, &key, &row, &actor) else {
            let _ = rename_at(&trash, &trash_name, &parent, name);
            return db::error(ShareCode::Forbidden);
        };
        super::record_share_rm(&self.rail, self.rail_window);
        ShareAnswer::Removed {
            path: path.as_str().to_owned(),
            seq,
        }
    }

    pub(super) fn restore(&mut self, path: &str) -> ShareAnswer {
        self.sweep_expired();
        let Ok(path) = share_path(path) else {
            return db::error(ShareCode::InvalidPath);
        };
        if path_is_excluded(&path, &self.excludes) {
            return db::error(ShareCode::Forbidden);
        }
        let parent = match parent_fd(&self.root, &path) {
            Ok(fd) => fd,
            Err(code) => return db::error(code),
        };
        let name = path.as_rel().file_name();
        let now = now_secs();
        let Some(row) = db::latest_trash(&self.db, path.as_str(), now)
            .ok()
            .flatten()
        else {
            return if name_present(&parent, name) {
                db::error(ShareCode::Forbidden)
            } else {
                db::error(ShareCode::NotFound)
            };
        };
        if row.size > self.file_limit {
            return db::refusal(
                ShareCode::TooLarge,
                format!("file limit is {} bytes", self.file_limit),
            );
        }
        let Ok(trash) = trash_dir(&self.root) else {
            return db::error(ShareCode::Forbidden);
        };
        // `RENAME_NOREPLACE` refuses when the name is already there. A prior
        // `lstat` plus `renameat` would replace a file created in between.
        if rename_noreplace(&trash, &row.name, &parent, name).is_err() {
            return db::error(ShareCode::Forbidden);
        }
        let (mtime_ns, ctime_ns) = super::scan::stamp(self.root.as_fd(), path.as_rel());
        let stat = lstat(&parent, name);
        let (mtime, ino) = stat.map_or((now, 0), |stat| (stat.st_mtime, stat.st_ino));
        let rev = row.rev.saturating_add(1);
        let actor = self.actor.clone();
        let key = self.key.clone();
        let Ok(seq) = journal::restored(
            &mut self.db,
            &key,
            &journal::RestoreNote {
                path: path.as_str(),
                rev,
                sha256: &row.sha256,
                size: row.size,
                mtime,
                mtime_ns,
                ctime_ns,
                ino,
                trash_seq: row.seq,
                actor: &actor,
            },
        ) else {
            let _ = rename_at(&parent, name, &trash, &row.name);
            return db::error(ShareCode::Forbidden);
        };
        ShareAnswer::Restored {
            path: path.as_str().to_owned(),
            seq,
            rev,
        }
    }

    pub(super) fn sweep_expired(&self) {
        let now = now_secs();
        let Ok(rows) = db::expired_trash(&self.db, now) else {
            return;
        };
        let Ok(trash) = trash_dir(&self.root) else {
            return;
        };
        for (seq, name) in rows {
            let _ = unlink_at(&trash, &name);
            let _ = db::delete_trash(&self.db, seq);
        }
    }
}

fn parent_fd(root: &OwnedFd, path: &SharePath) -> Result<OwnedFd, ShareCode> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    path.as_rel().parent().map_or_else(
        || root.try_clone().map_err(|_| ShareCode::Forbidden),
        |parent| phux_beneath::walk(root.as_fd(), &parent, flags).map_err(|_| ShareCode::NotFound),
    )
}

fn trash_dir(root: &OwnedFd) -> io::Result<OwnedFd> {
    let share = ensure_dir(root, ".phux-share")?;
    ensure_dir(&share, "trash")
}

fn ensure_dir(parent: &OwnedFd, name: &str) -> io::Result<OwnedFd> {
    let c_name =
        CString::new(name).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    if let Ok(fd) = open_at(parent, &c_name, flags) {
        return Ok(fd);
    }
    // SAFETY: `c_name` is NUL-terminated and `parent` is an open directory.
    let rc = unsafe { libc::mkdirat(parent.as_raw_fd(), c_name.as_ptr(), 0o700) };
    if rc != 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    open_at(parent, &c_name, flags)
}

fn open_at(dir: &OwnedFd, name: &CStr, flags: libc::c_int) -> io::Result<OwnedFd> {
    // SAFETY: `name` is NUL-terminated and `dir` is an open directory.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: `openat` returned a fresh descriptor this process owns.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }
}

fn name_present(dir: &OwnedFd, name: &str) -> bool {
    let Ok(c_name) = CString::new(name) else {
        return false;
    };
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    match open_at(dir, &c_name, flags) {
        Ok(_) => true,
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

fn lstat(dir: &OwnedFd, name: &str) -> Option<libc::stat> {
    let c_name = CString::new(name).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `stat` is written by a successful `fstatat` before it is read.
    let rc = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            c_name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if rc != 0 {
        return None;
    }
    // SAFETY: `fstatat` succeeded and filled `stat`.
    Some(unsafe { stat.assume_init() })
}

fn rename_at(from_dir: &OwnedFd, from: &str, to_dir: &OwnedFd, to: &str) -> io::Result<()> {
    let from =
        CString::new(from).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let to =
        CString::new(to).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    // SAFETY: both names are NUL-terminated and both directories are open.
    let rc = unsafe {
        libc::renameat(
            from_dir.as_raw_fd(),
            from.as_ptr(),
            to_dir.as_raw_fd(),
            to.as_ptr(),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Move `from` onto `to` only when `to` does not already exist.
fn rename_noreplace(from_dir: &OwnedFd, from: &str, to_dir: &OwnedFd, to: &str) -> io::Result<()> {
    let from =
        CString::new(from).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let to =
        CString::new(to).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    // SAFETY: both names are NUL-terminated and both directories are open.
    // Linux refuses an existing destination (`RENAME_NOREPLACE`); macOS uses
    // `RENAME_EXCL` for the same promise.
    let rc = unsafe {
        #[cfg(target_os = "linux")]
        {
            libc::renameat2(
                from_dir.as_raw_fd(),
                from.as_ptr(),
                to_dir.as_raw_fd(),
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        }
        #[cfg(target_os = "macos")]
        {
            libc::renameatx_np(
                from_dir.as_raw_fd(),
                from.as_ptr(),
                to_dir.as_raw_fd(),
                to.as_ptr(),
                libc::RENAME_EXCL,
            )
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            libc::renameat(
                from_dir.as_raw_fd(),
                from.as_ptr(),
                to_dir.as_raw_fd(),
                to.as_ptr(),
            )
        }
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unlink_at(dir: &OwnedFd, name: &str) -> io::Result<()> {
    let name =
        CString::new(name).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    // SAFETY: `name` is NUL-terminated and `dir` is an open directory.
    let rc = unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn hash_fd(dir: &OwnedFd, name: &str) -> Option<String> {
    let c_name = CString::new(name).ok()?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = open_at(dir, &c_name, flags).ok()?;
    let mut file = std::fs::File::from(fd);
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 8192];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    Some(hex::encode(hasher.finalize()))
}

fn now_secs() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs()),
    )
    .unwrap_or(i64::MAX)
}
