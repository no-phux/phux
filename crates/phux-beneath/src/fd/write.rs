//! Publish a file by renaming it into place inside its parent directory.

#[cfg(test)]
use std::cell::Cell;
use std::ffi::CString;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

use super::sweep::{self, with_share_io};
use super::{DIR_FLAGS, c_name, fstat, lstat_at, openat, os_result};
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

#[cfg(test)]
thread_local! {
    static FAIL_DIR_FSYNC: Cell<bool> = const { Cell::new(false) };
    static FAIL_FILE_FSYNC: Cell<bool> = const { Cell::new(false) };
}

/// Make the next directory fsync fail. The file fsync before `renameat`
/// is unchanged. A failure after a successful rename does not fail
/// [`write_file`]; [`stage_without_publish`] still returns it.
#[cfg(test)]
pub(super) fn fail_dir_fsync(on: bool) {
    FAIL_DIR_FSYNC.set(on);
}

/// Make the next file fsync fail. That failure still fails the write,
/// and the destination is left as it was.
#[cfg(test)]
pub(super) fn fail_file_fsync(on: bool) {
    FAIL_FILE_FSYNC.set(on);
}

/// Write `bytes` to `rel` beneath `root`.
///
/// The temporary file is created in the destination's parent directory
/// (`O_EXCL`), so the publish is a `renameat` on that one descriptor and
/// cannot cross devices. The file is fsynced before the rename. The
/// directory is fsynced after it; a failure of that fsync does not fail
/// the write, because the name is already published. Replacing an existing
/// file keeps that file's permission bits (`st_mode & 0o7777`). A new file
/// is created `0o600`. `if_absent` uses `renameat2(RENAME_NOREPLACE)` on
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
    with_share_io(|| write_locked(root, rel, bytes, if_absent))
}

fn write_locked(
    root: BorrowedFd<'_>,
    rel: &RelPath,
    bytes: &[u8],
    if_absent: bool,
) -> Result<Written, Error> {
    let (parent, name) = parent_of(root, rel, true)?;
    sweep::sweep_parent(&parent);
    let replace_mode = if let Some(stat) = existing(&parent, &name, rel.as_str())? {
        if if_absent {
            return Err(Error::exists(rel.as_str()));
        }
        refuse_destination(&stat, rel.as_str())?;
        Some(mode_bits(&stat))
    } else {
        None
    };
    let temp = temp_name();
    let file = create_exclusive(&parent, &temp, rel.as_str())?;
    let _flight = sweep::hold(&parent, &temp);
    if let Some(mode) = replace_mode
        && let Err(error) = copy_mode(&file, mode, rel.as_str())
    {
        let _ = unlink_at(&parent, &temp);
        return Err(error);
    }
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
    // The name is published. A directory fsync can still fail (a full
    // disk, a network filesystem); that must not report the write as
    // failed, because a reader can already see the new bytes.
    let _ = fsync_dir(&parent, rel.as_str());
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
    with_share_io(|| {
        let (parent, _) = parent_of(root, rel, true)?;
        let temp = temp_name();
        let file = create_exclusive(&parent, &temp, rel.as_str())?;
        write_synced(&file, bytes, rel.as_str())?;
        // Still a hard error: the temporary is not the published file.
        fsync_dir(&parent, rel.as_str())?;
        Ok(temp)
    })
}

pub(super) fn parent_of(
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
    os_result(rc).map_err(|error| Error::io(path, error))
}

/// The same, but never onto a name that is taken.
///
/// # Errors
///
/// [`Error::Exists`] when `to` is taken, and [`Error::Io`] otherwise.
pub fn rename_new_at(
    from_dir: BorrowedFd<'_>,
    from: &str,
    to_dir: BorrowedFd<'_>,
    to: &str,
    path: &str,
) -> Result<(), Error> {
    let (from, to) = (c_name(from, path)?, c_name(to, path)?);
    if rename_exclusive(from_dir, &from, to_dir, &to) == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::AlreadyExists {
        return Err(Error::exists(path));
    }
    Err(Error::io(path, error))
}

/// The directory `name` in `dir`, made for its owner alone when it is missing.
///
/// # Errors
///
/// [`Error::Symlink`] when it is a link, and [`Error::Io`] otherwise.
pub fn private_dir(dir: BorrowedFd<'_>, name: &str) -> Result<OwnedFd, Error> {
    let c_name = c_name(name, name)?;
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), c_name.as_ptr(), 0o700) };
    if let Err(error) = os_result(rc)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(Error::io(name, error));
    }
    super::open_child(dir, name, DIR_FLAGS)
}

/// Remove the empty directory `name` from `dir`.
///
/// # Errors
///
/// [`Error::Io`] when it is not one, or not empty.
pub fn remove_dir(dir: BorrowedFd<'_>, name: &str) -> Result<(), Error> {
    let c_name = c_name(name, name)?;
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    let rc = unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), libc::AT_REMOVEDIR) };
    os_result(rc).map_err(|error| Error::io(name, error))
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
    os_result(rc).map_err(|error| Error::io(name, error))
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

pub(super) fn existing(
    parent: &OwnedFd,
    name: &str,
    path: &str,
) -> Result<Option<libc::stat>, Error> {
    let c_name = c_name(name, path)?;
    match lstat_at(parent, &c_name) {
        Ok(stat) => Ok(Some(stat)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(path, error)),
    }
}

pub(super) fn refuse_destination(stat: &libc::stat, path: &str) -> Result<(), Error> {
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

pub(super) fn create_exclusive(parent: &OwnedFd, name: &str, path: &str) -> Result<OwnedFd, Error> {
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

fn copy_mode(fd: &OwnedFd, mode: libc::mode_t, path: &str) -> Result<(), Error> {
    // SAFETY: `fd` is an open file this process owns.
    let rc = unsafe { libc::fchmod(fd.as_raw_fd(), mode) };
    os_result(rc).map_err(|error| Error::io(path, error))
}

const fn mode_bits(stat: &libc::stat) -> libc::mode_t {
    // Drop setuid, setgid, and sticky. The remaining bits are the mode.
    stat.st_mode & 0o777
}

fn write_synced(fd: &OwnedFd, bytes: &[u8], path: &str) -> Result<(), Error> {
    let mut file = File::from(fd.try_clone().map_err(|error| Error::io(path, error))?);
    file.write_all(bytes)
        .map_err(|error| Error::io(path, error))?;
    file.sync_all().map_err(|error| Error::io(path, error))?;
    #[cfg(test)]
    if FAIL_FILE_FSYNC.get() {
        return Err(Error::io(path, io::Error::other("file fsync failed")));
    }
    Ok(())
}

pub(super) fn publish(
    parent: &OwnedFd,
    temp: &str,
    dest: &str,
    if_absent: bool,
    path: &str,
) -> Result<(), Error> {
    let from = c_name(temp, path)?;
    let to = c_name(dest, path)?;
    let rc = if if_absent {
        rename_exclusive(parent.as_fd(), &from, parent.as_fd(), &to)
    } else {
        rename_within(parent, &from, &to)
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

/// `renameat` from one name in `parent` to another, replacing `to`.
fn rename_within(parent: &OwnedFd, from: &CString, to: &CString) -> libc::c_int {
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
}

/// Linux: `renameat2(RENAME_NOREPLACE)`. macOS: `renameatx_np(RENAME_EXCL)`.
/// Elsewhere the caller's lock is the only exclusion.
fn rename_exclusive(
    from_dir: BorrowedFd<'_>,
    from: &CString,
    to_dir: BorrowedFd<'_>,
    to: &CString,
) -> libc::c_int {
    let (from_dir, to_dir) = (from_dir.as_raw_fd(), to_dir.as_raw_fd());
    let (from, to) = (from.as_ptr(), to.as_ptr());
    // SAFETY: both names are NUL-terminated and both descriptors are open
    // directories. None of these follows a final symlink.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::renameat2(from_dir, from, to_dir, to, libc::RENAME_NOREPLACE)
    }
    // SAFETY: as above.
    #[cfg(target_os = "macos")]
    unsafe {
        libc::renameatx_np(from_dir, from, to_dir, to, libc::RENAME_EXCL)
    }
    // SAFETY: as above. No exclusive rename on this Unix.
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    unsafe {
        libc::renameat(from_dir, from, to_dir, to)
    }
}

pub(super) fn fsync_dir(dir: &OwnedFd, path: &str) -> Result<(), Error> {
    #[cfg(test)]
    if FAIL_DIR_FSYNC.get() {
        return Err(Error::io(path, io::Error::other("directory fsync failed")));
    }
    // SAFETY: `dir` is an open directory descriptor.
    let rc = unsafe { libc::fsync(dir.as_raw_fd()) };
    os_result(rc).map_err(|error| Error::io(path, error))
}

pub(super) fn unlink_at(dir: &OwnedFd, name: &str) -> io::Result<()> {
    let Ok(c_name) = CString::new(name) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in name"));
    };
    // SAFETY: `c_name` is NUL-terminated and `dir` is an open directory.
    os_result(unsafe { libc::unlinkat(dir.as_raw_fd(), c_name.as_ptr(), 0) })
}

pub(super) fn temp_name() -> String {
    let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(".phux-tmp-{}-{n}", std::process::id())
}

pub(super) fn nlink(stat: &libc::stat) -> u64 {
    // `nlink_t` is `u64` here and `u32` on macOS and some aarch64 ABIs.
    #[allow(
        clippy::useless_conversion,
        reason = "nlink_t is not u64 on every Unix"
    )]
    {
        u64::from(stat.st_nlink)
    }
}

pub(super) fn written_from(stat: &libc::stat) -> Written {
    Written {
        size: u64::try_from(stat.st_size).unwrap_or(0),
        mtime: stat.st_mtime,
        mtime_nsec: super::mtime_nsec(stat),
        ino: super::ino_of(stat),
    }
}
