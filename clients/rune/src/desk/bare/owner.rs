//! Which running app a recorded session belongs to.
//!
//! The records are in the settings file every process of the app shares,
//! so "no window of this process is in it" does not make a session a
//! leftover: another process may be showing it right now. Each record
//! names the process that made it, and that process keeps a mark locked
//! beside the settings file for as long as it runs. The system drops the
//! lock however the process ends, so a mark nobody holds is a dead owner's.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// The folder of marks, beside the settings file.
const DIR: &str = "bare-owners";
/// How old a mark nobody holds must be before it is cleared away: one just
/// made is about to be locked by the process starting up.
const STALE: Duration = Duration::from_secs(60);

/// This process, as its records name it: its id and when it started, so a
/// later process given the same id is never taken for it.
pub(super) fn me() -> &'static str {
    static ME: OnceLock<String> = OnceLock::new();
    ME.get_or_init(|| {
        let started = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        format!("{}-{started}", std::process::id())
    })
}

/// Where `owner`'s mark is under `dir`. None for a name this app never
/// writes: the name comes from a file, and is used as a path.
fn mark_path(dir: &Path, owner: &str) -> Option<PathBuf> {
    let plain = !owner.is_empty() && owner.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    plain.then(|| dir.join(DIR).join(owner))
}

/// Hold this process's mark under `dir` until it exits.
pub(super) fn mark(dir: &Path) {
    static MARK: OnceLock<Option<File>> = OnceLock::new();
    MARK.get_or_init(|| {
        let held = hold(dir, me());
        clear_stale(dir);
        held
    });
}

/// Make `owner`'s mark under `dir` and lock it. The mark is held for as
/// long as the returned file lives.
pub(super) fn hold(dir: &Path, owner: &str) -> Option<File> {
    let path = mark_path(dir, owner)?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let file = File::create(&path).ok()?;
    // Another process may be testing it this instant: wait that out.
    file.lock().ok()?;
    Some(file)
}

/// Whether the process that wrote `owner` still runs: its mark is locked.
pub(super) fn alive(dir: &Path, owner: &str) -> bool {
    let file = mark_path(dir, owner).and_then(|path| File::open(path).ok());
    file.is_some_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Clear away the marks of processes long gone.
fn clear_stale(dir: &Path) {
    let Ok(marks) = std::fs::read_dir(dir.join(DIR)) else {
        return;
    };
    for mark in marks.filter_map(Result::ok) {
        let old = (mark.metadata().and_then(|meta| meta.modified()).ok())
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= STALE);
        let unheld = || File::open(mark.path()).is_ok_and(|file| file.try_lock().is_ok());
        if old && unheld() {
            let _ = std::fs::remove_file(mark.path());
        }
    }
}
