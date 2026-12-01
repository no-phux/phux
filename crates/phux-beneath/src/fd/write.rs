//! Publish a file by renaming it into place inside its parent directory.

use std::ffi::CString;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{DIR_FLAGS, c_name, fstat, lstat_at, openat};
use phux_protocol::share::path::RelPath;

use crate::error::Error;

/// `st_size`, modification time, and `st_ino` of a file just published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    /// Byte length.
    pub size: u64,
    /// Modification time, in seconds since the Unix epoch.
    pub mtime: i64,
    /// Fractional modification time, in nanoseconds.
    pub mtime_nsec: i64,
    /// Inode number.
    pub ino: u64,
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Write `bytes` to `rel` beneath `root`.
///
/// The temporary file is created in the destination's parent directory
/// (`O_EXCL`), so the publish is a `renameat` on that one descriptor and
/// cannot cross devices. The file and the directory are both fsynced before
/// the function returns. `if_absent` uses `renameat2(RENAME_NOREPLACE)` on
/// Linux and `renameatx_np(RENAME_EXCL)` on macOS. On any other Unix the
/// rename is plain `renameat`, and only the caller's lock keeps two writers
/// apart.
///
/// A destination with `nlink > 1`, or a temporary file whose link count
/// rises above one before the rename, is refused and left unchanged.
///
/// # Errors
///
/// [`Error::Exists`] when `if_absent` and the name is taken,
/// [`Error::HardLink`] for `nlink > 1`, [`Error::Symlink`] when a component
/// is a link, and [`Error::Io`] otherwise.
pub fn write_file(
    root: BorrowedFd<'_>,
    rel: &RelPath,
    bytes: &[u8],
    if_absent: bool,
) -> Result<Written, Error> {
    let (parent, name) = parent_of(root, rel, true)?;
    if let Some(stat) = existing(&parent, &name, rel.as_str())? {
        if if_absent {
            return Err(Error::exists(rel.as_str()));
        }
        refuse_destination(&stat, rel.as_str())?;
    }
    let temp = temp_name();
    let file = create_exclusive(&parent, &temp, rel.as_str())?;
    if let Err(error) = write_synced(&file, bytes, rel.as_str()) {
        let _ = unlink_at(&parent, &temp);
        return Err(error);
    }
    if nlink(&fstat(file.as_fd()).map_err(|error| Error::io(rel.as_str(), error))?) > 1 {
        let _ = unlink_at(&parent, &temp);
        return Err(Error::hard_link(rel.as_str()));
    }
    if let Err(error) = publish(&parent, &temp, &name, if_absent, rel.as_str()) {
        let _ = unlink_at(&parent, &temp);
        return Err(error);
    }
    fsync_dir(&parent, rel.as_str())?;
    let stat = fstat(file.as_fd()).map_err(|error| Error::io(rel.as_str(), error))?;
    Ok(written_from(&stat))
}

/// Write `bytes` to a temporary file in `rel`'s parent and fsync it, and
/// do not rename it onto `rel`. The destination is left as it was.
#[cfg(test)]
pub(crate) fn stage_without_publish(
    root: BorrowedFd<'_>,
    rel: &RelPath,
    bytes: &[u8],
) -> Result<String, Error> {
    let (parent, _) = parent_of(root, rel, true)?;
    let temp = temp_name();
    let file = create_exclusive(&parent, &temp, rel.as_str())?;
    write_synced(&file, bytes, rel.as_str())?;
    fsync_dir(&parent, rel.as_str())?;
    Ok(temp)
}

fn parent_of(
    root: BorrowedFd<'_>,
    rel: &RelPath,
    create: bool,
) -> Result<(OwnedFd, String), Error> {
    let mut dir = root
        .try_clone_to_owned()
        .map_err(|error| Error::io(rel.as_str(), error))?;
    let names: Vec<&str> = rel.components().collect();
    let Some((name, dirs)) = names.split_last() else {
        return Err(Error::invalid(
            rel.as_str(),
            "is not a path inside this directory",
        ));
    };
    for component in dirs {
        dir = if create {
            ensure_dir(&dir, component, rel.as_str())?
        } else {
            open_existing_dir(&dir, component, rel.as_str())?
        };
    }
    Ok((dir, (*name).to_owned()))
}

fn open_existing_dir(parent: &OwnedFd, name: &str, path: &str) -> Result<OwnedFd, Error> {
    let c_name = c_name(name, path)?;
    openat(parent, &c_name, DIR_FLAGS)
        .map_err(|error| classify_missing(parent, &c_name, path, error))
}

/// The parent directory of `rel`, which must already exist, and the last component.
///
/// # Errors
///
/// [`Error::NotFound`] when a parent component is missing, [`Error::Symlink`]
/// when one is a link, and [`Error::Io`] otherwise.
pub fn open_parent(root: BorrowedFd<'_>, rel: &RelPath) -> Result<(OwnedFd, String), Error> {
    parent_of(root, rel, false)
}

/// The parent directory of `rel`, creating missing directories, and the last component.
///
/// # Errors
///
/// The same as [`open_parent`], or [`Error::Io`] when a directory cannot be created.
pub fn ensure_parent(root: BorrowedFd<'_>, rel: &RelPath) -> Result<(OwnedFd, String), Error> {
    parent_of(root, rel, true)
}

/// A temporary file in the destination's parent directory, not yet renamed.
///
/// Dropping it unlinks the temporary name. [`StagedWrite::publish`] renames
/// it onto the destination and then does not unlink.
#[derive(Debug)]
pub struct StagedWrite {
    parent: OwnedFd,
    file: OwnedFd,
    temp: String,
    path: String,
    keep: bool,
}

impl StagedWrite {
    /// Write `bytes` at `offset`, which must be the current end.
    ///
    /// The call does not read or copy the bytes already in the file, so a
    /// later chunk costs only its own length. A short write is truncated
    /// back to `offset` before the error is returned. [`Self::publish`]
    /// fsyncs the file and renames it.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] when `offset` is not the end or the write fails.
    pub fn append_at(&self, offset: u64, bytes: &[u8]) -> Result<(), Error> {
        let end = file_len(self.file.as_fd(), &self.path)?;
        if offset != end {
            return Err(Error::io(
                &self.path,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a staged chunk must extend the temporary file",
                ),
            ));
        }
        if let Err(error) = pwrite_all(self.file.as_fd(), offset, bytes, &self.path) {
            let _ = truncate_to(&self.file, offset);
            return Err(error);
        }
        Ok(())
    }

    /// Fsync the temporary file and rename it onto `dest` in the same directory.
    ///
    /// # Errors
    ///
    /// [`Error::Exists`] when `if_absent` and `dest` is taken,
    /// [`Error::HardLink`] or [`Error::Symlink`] when the destination is not
    /// a regular file with one name, and [`Error::Io`] otherwise.
    pub fn publish(mut self, dest: &str, if_absent: bool) -> Result<Written, Error> {
        let written = self.finish(dest, if_absent);
        if written.is_ok() {
            self.keep = true;
        }
        written
    }

    fn finish(&self, dest: &str, if_absent: bool) -> Result<Written, Error> {
        if let Some(stat) = existing(&self.parent, dest, &self.path)? {
            if if_absent {
                return Err(Error::exists(&self.path));
            }
            refuse_destination(&stat, &self.path)?;
        }
        let file = File::from(
            self.file
                .try_clone()
                .map_err(|error| Error::io(&self.path, error))?,
        );
        file.sync_all()
            .map_err(|error| Error::io(&self.path, error))?;
        if nlink(&fstat(self.file.as_fd()).map_err(|error| Error::io(&self.path, error))?) > 1 {
            return Err(Error::hard_link(&self.path));
        }
        publish(&self.parent, &self.temp, dest, if_absent, &self.path)?;
        fsync_dir(&self.parent, &self.path)?;
        let stat = fstat(self.file.as_fd()).map_err(|error| Error::io(&self.path, error))?;
        Ok(written_from(&stat))
    }
}

impl Drop for StagedWrite {
    fn drop(&mut self) {
        if !self.keep {
            let _ = unlink_at(&self.parent, &self.temp);
        }
    }
}

/// Create an exclusive temporary file in `rel`'s parent directory.
///
/// The destination is not modified. Missing parent directories are created.
///
/// # Errors
///
/// The same as [`write_file`] for a path that cannot be opened.
pub fn stage_in_parent(root: BorrowedFd<'_>, rel: &RelPath) -> Result<StagedWrite, Error> {
    let (parent, _) = parent_of(root, rel, true)?;
    let temp = temp_name();
    let file = create_exclusive(&parent, &temp, rel.as_str())?;
    Ok(StagedWrite {
        parent,
        file,
        temp,
        path: rel.as_str().to_owned(),
        keep: false,
    })
}

/// `renameat` from one directory descriptor to another. Neither final
/// component is followed.
///
/// # Errors
///
/// [`Error::Io`] when the rename fails. [`Error::Exists`] is not produced:
/// an existing destination is replaced.
pub fn rename_at(
    from_dir: BorrowedFd<'_>,
    from: &str,
    to_dir: BorrowedFd<'_>,
    to: &str,
    path: &str,
) -> Result<(), Error> {
    let from_c = c_name(from, path)?;
    let to_c = c_name(to, path)?;
    // SAFETY: both names are NUL-terminated and both descriptors are open
    // directories. `renameat` does not follow a final symlink.
    let rc = unsafe {
        libc::renameat(
            from_dir.as_raw_fd(),
            from_c.as_ptr(),
            to_dir.as_raw_fd(),
            to_c.as_ptr(),
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(Error::io(path, io::Error::last_os_error()))
    }
}

/// Remove the name `name` from `dir`. A symlink is removed, not followed.
///
/// # Errors
///
/// [`Error::Io`] when `unlinkat` fails, including when `name` is a directory.
pub fn unlink_name(dir: BorrowedFd<'_>, name: &str) -> Result<(), Error> {
    let c_name = c_name(name, name)?;
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    // The flag is zero, so a symlink is removed and not followed.
    let rc = unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(Error::io(name, io::Error::last_os_error()))
    }
}

fn ensure_dir(parent: &OwnedFd, name: &str, path: &str) -> Result<OwnedFd, Error> {
    let c_name = c_name(name, path)?;
    match openat(parent, &c_name, DIR_FLAGS) {
        Ok(fd) => Ok(fd),
        Err(error) => match classify_missing(parent, &c_name, path, error) {
            Error::NotFound { .. } => {
                // SAFETY: `c_name` is NUL-terminated and `parent` is an open
                // directory descriptor.
                let rc = unsafe { libc::mkdirat(parent.as_raw_fd(), c_name.as_ptr(), 0o755) };
                if rc != 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::AlreadyExists {
                        return Err(Error::io(path, error));
                    }
                }
                openat(parent, &c_name, DIR_FLAGS)
                    .map_err(|error| classify_missing(parent, &c_name, path, error))
            }
            other => Err(other),
        },
    }
}

fn classify_missing(parent: &OwnedFd, name: &CString, path: &str, error: io::Error) -> Error {
    match lstat_at(parent, name) {
        Ok(stat) if stat.st_mode & libc::S_IFMT == libc::S_IFLNK => Error::symlink(path),
        Err(missing) if missing.kind() == io::ErrorKind::NotFound => Error::not_found(path),
        _ if error.kind() == io::ErrorKind::NotFound => Error::not_found(path),
        _ => Error::io(path, error),
    }
}

fn existing(parent: &OwnedFd, name: &str, path: &str) -> Result<Option<libc::stat>, Error> {
    let c_name = c_name(name, path)?;
    match lstat_at(parent, &c_name) {
        Ok(stat) => Ok(Some(stat)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(path, error)),
    }
}

fn refuse_destination(stat: &libc::stat, path: &str) -> Result<(), Error> {
    let kind = stat.st_mode & libc::S_IFMT;
    if kind == libc::S_IFLNK {
        return Err(Error::symlink(path));
    }
    if kind != libc::S_IFREG {
        return Err(Error::invalid(path, "is not a regular file"));
    }
    if nlink(stat) > 1 {
        return Err(Error::hard_link(path));
    }
    Ok(())
}

fn create_exclusive(parent: &OwnedFd, name: &str, path: &str) -> Result<OwnedFd, Error> {
    let c_name = c_name(name, path)?;
    let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `c_name` is NUL-terminated, `parent` is an open directory, and
    // `O_CREAT` is paired with a mode.
    let fd = unsafe { libc::openat(parent.as_raw_fd(), c_name.as_ptr(), flags, 0o600) };
    if fd < 0 {
        return Err(Error::io(path, io::Error::last_os_error()));
    }
    // SAFETY: `openat` returned a fresh descriptor this process owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn write_synced(fd: &OwnedFd, bytes: &[u8], path: &str) -> Result<(), Error> {
    let mut file = File::from(fd.try_clone().map_err(|error| Error::io(path, error))?);
    file.write_all(bytes)
        .map_err(|error| Error::io(path, error))?;
    file.sync_all().map_err(|error| Error::io(path, error))?;
    Ok(())
}

fn publish(
    parent: &OwnedFd,
    temp: &str,
    dest: &str,
    if_absent: bool,
    path: &str,
) -> Result<(), Error> {
    let from = c_name(temp, path)?;
    let to = c_name(dest, path)?;
    let rc = if if_absent {
        rename_exclusive(parent, &from, &to)
    } else {
        // SAFETY: both names are NUL-terminated and `parent` is an open
        // directory. Both paths are in that directory.
        unsafe {
            libc::renameat(
                parent.as_raw_fd(),
                from.as_ptr(),
                parent.as_raw_fd(),
                to.as_ptr(),
            )
        }
    };
    if rc == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::AlreadyExists {
        return Err(Error::exists(path));
    }
    Err(Error::io(path, error))
}

/// Linux: `renameat2(RENAME_NOREPLACE)`. macOS: `renameatx_np(RENAME_EXCL)`.
/// Elsewhere the caller's lock is the only exclusion.
fn rename_exclusive(parent: &OwnedFd, from: &CString, to: &CString) -> libc::c_int {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: names are NUL-terminated and `parent` is an open directory.
        unsafe {
            libc::renameat2(
                parent.as_raw_fd(),
                from.as_ptr(),
                parent.as_raw_fd(),
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        }
    }
    #[cfg(target_os = "macos")]
    {
        // SAFETY: names are NUL-terminated and `parent` is an open directory.
        unsafe {
            libc::renameatx_np(
                parent.as_raw_fd(),
                from.as_ptr(),
                parent.as_raw_fd(),
                to.as_ptr(),
                libc::RENAME_EXCL,
            )
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        // No exclusive rename on this Unix. The share lock is the guarantee.
        // SAFETY: names are NUL-terminated and `parent` is an open directory.
        unsafe {
            libc::renameat(
                parent.as_raw_fd(),
                from.as_ptr(),
                parent.as_raw_fd(),
                to.as_ptr(),
            )
        }
    }
}

fn fsync_dir(dir: &OwnedFd, path: &str) -> Result<(), Error> {
    // SAFETY: `dir` is an open directory descriptor.
    let rc = unsafe { libc::fsync(dir.as_raw_fd()) };
    if rc == 0 {
        Ok(())
    } else {
        Err(Error::io(path, io::Error::last_os_error()))
    }
}

fn file_len(fd: BorrowedFd<'_>, path: &str) -> Result<u64, Error> {
    let stat = fstat(fd).map_err(|error| Error::io(path, error))?;
    u64::try_from(stat.st_size).map_err(|_| {
        Error::io(
            path,
            io::Error::new(io::ErrorKind::InvalidData, "staged file length"),
        )
    })
}

fn pwrite_all(
    fd: BorrowedFd<'_>,
    mut offset: u64,
    mut bytes: &[u8],
    path: &str,
) -> Result<(), Error> {
    while !bytes.is_empty() {
        let at = i64::try_from(offset).map_err(|_| {
            Error::io(
                path,
                io::Error::new(io::ErrorKind::InvalidInput, "offset does not fit in off_t"),
            )
        })?;
        // SAFETY: `fd` is open, `bytes` is readable for this call, and
        // `pwrite` does not keep the pointer. The offset is not moved.
        let n = unsafe { libc::pwrite(fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), at) };
        if n < 0 {
            return Err(Error::io(path, io::Error::last_os_error()));
        }
        let n = usize::try_from(n).unwrap_or(0);
        if n == 0 {
            return Err(Error::io(
                path,
                io::Error::new(io::ErrorKind::WriteZero, "staged write made no progress"),
            ));
        }
        offset = offset.saturating_add(u64::try_from(n).unwrap_or(0));
        bytes = &bytes[n..];
    }
    Ok(())
}

fn truncate_to(fd: &OwnedFd, len: u64) -> io::Result<()> {
    let Ok(len) = libc::off_t::try_from(len) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "offset does not fit in off_t",
        ));
    };
    // SAFETY: `fd` is the staged temporary file this process owns.
    let rc = unsafe { libc::ftruncate(fd.as_raw_fd(), len) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unlink_at(dir: &OwnedFd, name: &str) -> io::Result<()> {
    let Ok(c_name) = CString::new(name) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in name"));
    };
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    let rc = unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn temp_name() -> String {
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(".phux-tmp-{}-{n}", std::process::id())
}

fn nlink(stat: &libc::stat) -> u64 {
    // `nlink_t` is `u64` here and `u32` on macOS and some aarch64 ABIs.
    #[allow(
        clippy::useless_conversion,
        reason = "nlink_t is not u64 on every Unix"
    )]
    {
        u64::from(stat.st_nlink)
    }
}

fn written_from(stat: &libc::stat) -> Written {
    Written {
        size: u64::try_from(stat.st_size).unwrap_or(0),
        mtime: stat.st_mtime,
        mtime_nsec: super::mtime_nsec(stat),
        ino: super::ino_of(stat),
    }
}
