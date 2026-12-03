//! Remove publish temporaries left behind by a crash.
//!
//! A live temporary is `.phux-tmp-{pid}-{seq}` in the destination's parent.
//! The same ASCII-case and HFS-ignorable fold used for `.phux-share` matches
//! the name. A temporary this process is still writing, or one whose pid is
//! another live process, is left in place.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};
use std::sync::{LazyLock, Mutex};

use phux_protocol::share::path::{component_key, is_temp_component};

use super::{DIR_FLAGS, c_name, fstat, lstat_at, openat};

static LOCK: Mutex<()> = Mutex::new(());
thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}
static IN_FLIGHT: LazyLock<Mutex<HashSet<(u64, String)>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));
// Device IDs are opaque native values; Apple's dev_t is signed.
type SweepStamp = (libc::dev_t, u64, i64, i64);

static SWEPT: LazyLock<Mutex<HashSet<SweepStamp>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static WALKS: LazyLock<Mutex<HashMap<u64, u64>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

struct Release;

impl Drop for Release {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Run `body` while this thread holds the share filesystem lock.
///
/// A call from inside another [`with_share_io`] on the same thread does not
/// take the lock again. The lock is what keeps a sweep from unlinking a
/// temporary the same process is publishing.
pub fn with_share_io<T>(body: impl FnOnce() -> T) -> T {
    let nested = DEPTH.with(|depth| {
        let now = depth.get();
        depth.set(now.saturating_add(1));
        now > 0
    });
    let _release = Release;
    let _guard = if nested {
        None
    } else {
        Some(
            LOCK.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    };
    body()
}

/// A temporary `write_file` has created and not yet renamed or unlinked.
#[derive(Debug)]
pub(super) struct InFlight {
    ino: u64,
    key: String,
}

impl InFlight {
    /// Directory inode this temporary is held under.
    pub(super) const fn directory_ino(&self) -> u64 {
        self.ino
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if let Ok(mut set) = IN_FLIGHT.lock() {
            set.remove(&(self.ino, self.key.clone()));
        }
    }
}

/// Remember `name` in `dir` until the guard drops.
pub(super) fn hold(dir: &OwnedFd, name: &str) -> InFlight {
    let ino = fstat(dir.as_fd()).map_or(0, |stat| stat.st_ino);
    let key = component_key(name);
    if let Ok(mut set) = IN_FLIGHT.lock() {
        set.insert((ino, key.clone()));
    }
    InFlight { ino, key }
}

/// How many full-tree sweeps this process has done for `ino`.
#[must_use]
pub fn share_root_walks(ino: u64) -> u64 {
    WALKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&ino)
        .copied()
        .unwrap_or(0)
}

/// Sweep orphaned temps under `root` once per directory inode.
///
/// A later open of the same root does not walk the tree. A publish still
/// sweeps only the destination's parent directory.
///
/// # Errors
///
/// [`io::Error`] when `root` cannot be statted or swept.
pub fn sweep_share_root(root: BorrowedFd<'_>) -> io::Result<()> {
    let stat = fstat(root)?;
    // A deleted directory can reuse an inode. The change time distinguishes
    // that new directory from the one already swept.
    let stamp = (
        stat.st_dev,
        stat.st_ino as u64,
        stat.st_ctime,
        stat.st_ctime_nsec,
    );
    {
        let mut swept = SWEPT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !swept.insert(stamp) {
            return Ok(());
        }
    }
    let ino = stat.st_ino;
    if let Ok(mut walks) = WALKS.lock() {
        *walks.entry(ino).or_insert(0) += 1;
    }
    sweep_orphan_temps(root)
}

/// Delete orphaned `.phux-tmp-*` names under `root`.
///
/// Names are matched after the share's case and HFS fold. A temporary this
/// process still holds, or one whose pid is another live process, stays.
///
/// # Errors
///
/// [`io::Error`] when `root` cannot be duplicated. A directory that cannot
/// be read is skipped.
pub fn sweep_orphan_temps(root: BorrowedFd<'_>) -> io::Result<()> {
    with_share_io(|| {
        let dir = root.try_clone_to_owned()?;
        sweep_tree(&dir);
        Ok(())
    })
}

/// Delete orphaned temporaries in `dir` only, not in its children.
///
/// The caller holds [`with_share_io`].
pub(super) fn sweep_parent(dir: &OwnedFd) {
    let _ = sweep_one(dir, false);
}

fn sweep_tree(dir: &OwnedFd) {
    let _ = sweep_one(dir, true);
}

fn sweep_one(dir: &OwnedFd, recurse: bool) -> io::Result<()> {
    let ino = fstat(dir.as_fd()).map_or(0, |stat| stat.st_ino);
    let entries = read_dir(dir)?;
    let mut children = Vec::new();
    for (name, directory, symlink) in entries {
        if should_unlink(&name, ino) {
            let _ = unlink_at(dir, &name);
        } else if recurse && directory && !symlink {
            children.push(name);
        }
    }
    for name in children {
        let Ok(c_name) = c_name(&name, &name) else {
            continue;
        };
        if let Ok(child) = openat(dir, &c_name, DIR_FLAGS) {
            sweep_tree(&child);
        }
    }
    Ok(())
}

fn should_unlink(name: &str, dir_ino: u64) -> bool {
    if !is_temp_component(name) {
        return false;
    }
    let key = component_key(name);
    if in_flight(dir_ino, &key) {
        return false;
    }
    match temp_pid(name) {
        Some(pid) if pid == std::process::id() => true,
        Some(pid) if pid_alive(pid) => false,
        _ => true,
    }
}

fn in_flight(dir_ino: u64, key: &str) -> bool {
    IN_FLIGHT
        .lock()
        .is_ok_and(|set| set.contains(&(dir_ino, key.to_owned())))
}

fn temp_pid(name: &str) -> Option<u32> {
    let rest = component_key(name).strip_prefix(".phux-tmp-")?.to_owned();
    rest.split('-').next()?.parse().ok()
}

fn pid_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 does not send a signal. It asks whether `pid` exists.
    let rc = unsafe { libc::kill(pid, 0) };
    if rc == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn read_dir(dir: &OwnedFd) -> io::Result<Vec<(String, bool, bool)>> {
    // `openat(".")` is a new file description at offset 0. `dup` would share
    // the directory offset, and `fdopendir` would then see an empty stream.
    let fresh = openat(dir, c".", DIR_FLAGS)?;
    let raw = fresh.into_raw_fd();
    // SAFETY: `raw` is an open directory descriptor. Ownership passes to
    // the stream; `closedir` releases it.
    let stream = unsafe { libc::fdopendir(raw) };
    if stream.is_null() {
        let error = io::Error::last_os_error();
        // SAFETY: `fdopendir` failed, so `raw` is still ours.
        unsafe { libc::close(raw) };
        return Err(error);
    }
    let mut found = Vec::new();
    loop {
        // SAFETY: `stream` is a live directory stream.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: `readdir` returned a valid entry whose name is
        // NUL-terminated; it is copied before the next call.
        let c_name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_owned();
        let bytes = c_name.to_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        let Ok(stat) = lstat_at(dir, &c_name) else {
            continue;
        };
        let kind = stat.st_mode & libc::S_IFMT;
        found.push((
            text.to_owned(),
            kind == libc::S_IFDIR,
            kind == libc::S_IFLNK,
        ));
    }
    // SAFETY: `stream` is live and closed exactly once.
    unsafe { libc::closedir(stream) };
    Ok(found)
}

fn unlink_at(dir: &OwnedFd, name: &str) -> io::Result<()> {
    let Ok(c_name) = std::ffi::CString::new(name) else {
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
