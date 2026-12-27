//! `openat(O_NOFOLLOW)` from a directory descriptor. Unix only.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use phux_protocol::share::path::{RelPath, is_dotgit};

use crate::error::Error;

mod stage;
mod sweep;
mod write;

pub use stage::{StagedWrite, stage_in_parent};
pub use sweep::{share_root_walks, sweep_orphan_temps, sweep_share_root, with_share_io};
pub use write::{
    Written, ensure_parent, open_parent, private_dir, remove_dir, rename_at, rename_new_at,
    unlink_name, write_file,
};

#[cfg(test)]
mod tests;

pub(super) const DIR_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
/// `O_NONBLOCK` so a FIFO opens instead of waiting for a writer. The caller
/// then refuses anything but a regular file.
const FILE_FLAGS: libc::c_int =
    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

/// Open `rel` beneath `root`, one component at a time, without following a
/// symlink. `last` is the flag set for the final component.
///
/// # Errors
///
/// [`Error::Symlink`] when a component is a symbolic link, [`Error::NotFound`]
/// when one is missing, and [`Error::Io`] otherwise.
pub fn walk(root: BorrowedFd<'_>, rel: &RelPath, last: libc::c_int) -> Result<OwnedFd, Error> {
    let mut dir = dup_fd(root, rel.as_str())?;
    let names: Vec<&str> = rel.components().collect();
    for (index, name) in names.iter().enumerate() {
        let flags = if index + 1 == names.len() {
            last
        } else {
            DIR_FLAGS
        };
        let c_name = c_name(name, rel.as_str())?;
        dir = openat(&dir, &c_name, flags)
            .map_err(|error| classify(&dir, &c_name, rel.as_str(), error))?;
    }
    Ok(dir)
}

/// Open the regular-file candidate `rel` beneath the directory `root`.
///
/// # Errors
///
/// The same as [`walk`]. A FIFO opens and returns; the caller checks the
/// file type.
pub fn open_file(root: &Path, rel: &RelPath) -> Result<File, Error> {
    let root_fd = open_directory(root)?;
    walk(root_fd.as_fd(), rel, FILE_FLAGS).map(File::from)
}

/// Open the directory `rel` beneath `root`. `None` is `root` itself.
///
/// # Errors
///
/// The same as [`walk`], or [`Error::Io`] when `root` cannot be opened.
pub fn open_dir(root: &Path, rel: Option<&RelPath>) -> Result<OwnedFd, Error> {
    let root_fd = open_directory(root)?;
    match rel {
        None => Ok(root_fd),
        Some(rel) => walk(root_fd.as_fd(), rel, DIR_FLAGS),
    }
}

/// Open `path` from `/`, one component at a time, with `O_NOFOLLOW`.
///
/// A symlink anywhere in `path` is refused. The caller holds the returned
/// descriptor for as long as it uses the directory.
///
/// # Errors
///
/// [`Error::Symlink`], [`Error::NotFound`], or [`Error::Io`].
pub fn open_nofollow_absolute(path: &Path) -> Result<OwnedFd, Error> {
    let text = path.to_string_lossy();
    let mut dir = open_directory(Path::new("/"))?;
    for component in path.components() {
        let std::path::Component::Normal(name) = component else {
            continue;
        };
        let Some(name) = name.to_str() else {
            return Err(Error::invalid(text, "is not UTF-8"));
        };
        let c_name = c_name(name, &text)?;
        dir = openat(&dir, &c_name, DIR_FLAGS)
            .map_err(|error| classify(&dir, &c_name, &text, error))?;
    }
    Ok(dir)
}

/// The target of the symlink `rel`, read through its parent's descriptor.
/// A component before it that is a symlink stops the walk.
///
/// # Errors
///
/// [`Error::NotFound`] when `rel` has no name, [`Error::Symlink`] when a
/// parent component is a link, and [`Error::Io`] otherwise.
pub fn read_link(root: &Path, rel: &RelPath) -> Result<Vec<u8>, Error> {
    let name = c_name(rel.file_name(), rel.as_str())?;
    let dir = open_dir(root, rel.parent().as_ref())?;
    let mut target = vec![0_u8; phux_protocol::share::path::MAX_PATH_BYTES];
    // SAFETY: `name` is NUL-terminated, `dir` is open, and `target` has the
    // length passed.
    let len = unsafe {
        libc::readlinkat(
            dir.as_raw_fd(),
            name.as_ptr(),
            target.as_mut_ptr().cast(),
            target.len(),
        )
    };
    let len =
        usize::try_from(len).map_err(|_| Error::io(rel.as_str(), io::Error::last_os_error()))?;
    target.truncate(len);
    Ok(target)
}

/// One directory entry, read through the directory's descriptor.
#[derive(Debug)]
pub struct Found {
    /// The entry's name. `.`, `..`, `.git`, and non-UTF-8 names are skipped.
    pub name: String,
    /// The entry is a symbolic link. The target was not opened.
    pub symlink: bool,
    /// The entry is a directory.
    pub directory: bool,
    /// `st_size` of the entry. Zero when it does not fit in `u64`.
    pub size: u64,
}

/// Up to `limit` UTF-8-named entries of the open directory `dir`, without
/// `.`, `..`, or `.git`. The flag says more were left unread.
///
/// # Errors
///
/// [`io::Error`] when the directory stream cannot be opened.
pub fn list(dir: OwnedFd, limit: usize) -> io::Result<(Vec<Found>, bool)> {
    list_inner(dir, limit, true)
}

/// Like [`list`], and keeps `.git` and the other share excludes. `.` and
/// `..` are still skipped. Share listings use this so an excluded name is
/// visible and still not opened for a remote read.
///
/// # Errors
///
/// [`io::Error`] when the directory stream cannot be opened.
pub fn list_share(dir: OwnedFd, limit: usize) -> io::Result<(Vec<Found>, bool)> {
    list_inner(dir, limit, false)
}

fn list_inner(dir: OwnedFd, limit: usize, skip_dotgit: bool) -> io::Result<(Vec<Found>, bool)> {
    let stat_dir = dir.try_clone()?;
    // A new file description, so a previous read of `dir` cannot leave this
    // stream at end-of-directory. `dup` would share that offset.
    let fresh = openat(&dir, c".", DIR_FLAGS)?;
    drop(dir);
    let raw = fresh.into_raw_fd();
    // SAFETY: `raw` is an open directory descriptor whose ownership passes
    // to the stream; `closedir` below releases both.
    let stream = unsafe { libc::fdopendir(raw) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: `fdopendir` failed, so `raw` is still ours to close.
        unsafe { libc::close(raw) };
        return Err(error);
    }
    let mut found = Vec::new();
    let mut truncated = false;
    loop {
        // SAFETY: `stream` is a live directory stream.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: `readdir` returned a valid entry whose name is
        // NUL-terminated; it is copied before the next call.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_owned();
        let bytes = name.to_bytes();
        if bytes == b"." || bytes == b".." || (skip_dotgit && is_dotgit_bytes(bytes)) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        if found.len() >= limit {
            truncated = true;
            break;
        }
        let Ok(stat) = lstat_at(&stat_dir, &name) else {
            continue;
        };
        let kind = stat.st_mode & libc::S_IFMT;
        found.push(Found {
            name: text.to_owned(),
            symlink: kind == libc::S_IFLNK,
            directory: kind == libc::S_IFDIR,
            size: u64::try_from(stat.st_size).unwrap_or(0),
        });
    }
    // SAFETY: `stream` is live and closed exactly once.
    unsafe { libc::closedir(stream) };
    Ok((found, truncated))
}

fn is_dotgit_bytes(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(is_dotgit)
}

pub(super) fn open_directory(root: &Path) -> Result<OwnedFd, Error> {
    let text = root.to_string_lossy();
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(root)
        .map(OwnedFd::from)
        .map_err(|error| Error::io(text, error))
}

fn dup_fd(fd: BorrowedFd<'_>, path: &str) -> Result<OwnedFd, Error> {
    fd.try_clone_to_owned()
        .map_err(|error| Error::io(path, error))
}

/// A libc call's `0`-or-`-1` return as a result, with `errno` on failure.
pub(super) fn os_result(rc: libc::c_int) -> io::Result<()> {
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(super) fn c_name(name: &str, path: &str) -> Result<CString, Error> {
    CString::new(name).map_err(|_| Error::invalid(path, "contains NUL"))
}

pub(super) fn openat(dir: &OwnedFd, name: &CStr, flags: libc::c_int) -> io::Result<OwnedFd> {
    // SAFETY: `name` is NUL-terminated and `dir` is an open descriptor.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `openat` returned a fresh descriptor this process owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(super) fn lstat_at(dir: &OwnedFd, name: &CStr) -> io::Result<libc::stat> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `stat` is written by a successful `fstatat` before it is read.
    let status = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fstatat` succeeded and filled `stat`.
    Ok(unsafe { stat.assume_init() })
}

/// What [`stat_fd`] and [`stat_name`] report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    /// Byte length.
    pub size: u64,
    /// Modification time, in seconds since the Unix epoch.
    pub mtime: i64,
    /// Fractional modification time, in nanoseconds.
    pub mtime_nsec: i64,
    /// Inode number.
    pub ino: u64,
    /// File type, from `lstat` when the name was not opened.
    pub kind: NodeKind,
    /// Hard-link count.
    pub nlink: u64,
}

/// The file type [`FileStat`] carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
    /// A symbolic link. The target was not opened.
    Symlink,
    /// A fifo, socket, or device.
    Other,
}

/// `fstat` of an open descriptor.
///
/// # Errors
///
/// [`io::Error`] when `fstat` fails.
pub fn stat_fd(fd: BorrowedFd<'_>) -> io::Result<FileStat> {
    fstat(fd).map(|stat| describe(&stat))
}

/// `fstatat(AT_SYMLINK_NOFOLLOW)` of `name` in `dir`.
///
/// # Errors
///
/// [`Error::NotFound`] when `name` is missing, and [`Error::Io`] otherwise.
pub fn stat_name(dir: BorrowedFd<'_>, name: &str) -> Result<FileStat, Error> {
    let owned = dup_fd(dir, name)?;
    let c_name = c_name(name, name)?;
    match lstat_at(&owned, &c_name) {
        Ok(stat) => Ok(describe(&stat)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(Error::not_found(name)),
        Err(error) => Err(Error::io(name, error)),
    }
}

/// Open `name` in `dir` with `flags`. A symlink is not followed.
///
/// # Errors
///
/// [`Error::Symlink`] when `name` is a symbolic link, [`Error::NotFound`]
/// when it is missing, and [`Error::Io`] otherwise.
pub fn open_child(dir: BorrowedFd<'_>, name: &str, flags: libc::c_int) -> Result<OwnedFd, Error> {
    let owned = dup_fd(dir, name)?;
    let c_name = c_name(name, name)?;
    openat(&owned, &c_name, flags).map_err(|error| classify(&owned, &c_name, name, error))
}

/// Read `buf` from `fd` at `offset`, without moving the file offset.
///
/// # Errors
///
/// [`io::Error`] when `pread` fails or `offset` does not fit in `off_t`.
pub fn read_at(fd: BorrowedFd<'_>, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    let offset = i64::try_from(offset)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "offset does not fit in off_t"))?;
    // SAFETY: `fd` is open, `buf` is writable for `buf.len()` bytes, and
    // `pread` does not retain the pointer.
    let n = unsafe { libc::pread(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), offset) };
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(usize::try_from(n).unwrap_or(0))
    }
}

pub(super) fn describe(stat: &libc::stat) -> FileStat {
    let kind = match stat.st_mode & libc::S_IFMT {
        libc::S_IFREG => NodeKind::File,
        libc::S_IFDIR => NodeKind::Directory,
        libc::S_IFLNK => NodeKind::Symlink,
        _ => NodeKind::Other,
    };
    FileStat {
        size: u64::try_from(stat.st_size).unwrap_or(0),
        mtime: stat.st_mtime,
        mtime_nsec: mtime_nsec(stat),
        ino: ino_of(stat),
        kind,
        nlink: nlink_of(stat),
    }
}

pub(super) const fn mtime_nsec(stat: &libc::stat) -> i64 {
    #[cfg(target_os = "linux")]
    {
        stat.st_mtime_nsec
    }
    #[cfg(not(target_os = "linux"))]
    {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            stat.st_mtime_nsec
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            let _ = stat;
            0
        }
    }
}

pub(super) fn ino_of(stat: &libc::stat) -> u64 {
    #[allow(clippy::useless_conversion, reason = "ino_t is not u64 on every Unix")]
    {
        u64::from(stat.st_ino)
    }
}

fn nlink_of(stat: &libc::stat) -> u64 {
    #[allow(
        clippy::useless_conversion,
        reason = "nlink_t is not u64 on every Unix"
    )]
    {
        u64::from(stat.st_nlink)
    }
}

pub(super) fn fstat(fd: BorrowedFd<'_>) -> io::Result<libc::stat> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `stat` is written by a successful `fstat` before it is read.
    let status = unsafe { libc::fstat(fd.as_raw_fd(), stat.as_mut_ptr()) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fstat` succeeded and filled `stat`.
    Ok(unsafe { stat.assume_init() })
}

/// Name an `openat` failure: a symlink and a missing component read better
/// than `ELOOP` and `ENOENT`.
fn classify(dir: &OwnedFd, name: &CStr, path: &str, error: io::Error) -> Error {
    match lstat_at(dir, name) {
        Ok(stat) if stat.st_mode & libc::S_IFMT == libc::S_IFLNK => Error::symlink(path),
        Err(missing) if missing.kind() == io::ErrorKind::NotFound => Error::not_found(path),
        _ if error.kind() == io::ErrorKind::NotFound => Error::not_found(path),
        _ => Error::io(path, error),
    }
}
