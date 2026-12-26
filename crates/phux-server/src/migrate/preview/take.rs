//! A copy of a store that is only read, whether or not somebody has it open.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phux_work::snapshot::{snapshot, snapshot_in_use};

use super::Failure;

/// How often a store that changes meanwhile is copied anew.
const ATTEMPTS: u32 = 8;

/// How long to wait before that: a server that starts or stops needs a moment.
const PAUSE: Duration = Duration::from_millis(150);

/// How long a store may be kept from a server that wants to start. It waits
/// three seconds for the lock.
const PATIENCE: Duration = Duration::from_secs(2);

/// Room asked for beyond what the files take.
const HEADROOM: u64 = 1024 * 1024;

/// A copy that [`crate::migrate::Old::read`] takes.
#[derive(Debug)]
pub(in crate::migrate) struct Taken {
    pub(in crate::migrate) copy: PathBuf,
    /// Whether a phux had the store open.
    pub(in crate::migrate) in_use: bool,
}

/// Copy `store` into the private folder `into`, as a file that starts with
/// `label`.
pub(in crate::migrate) fn take(store: &Path, into: &Path, label: &str) -> Result<Taken, Failure> {
    take_with(store, into, label, PATIENCE, &mut || ())
}

/// [`take`], keeping the lock for `patience`, and calling `copied` between
/// copying the files and looking whether they are still the same.
pub(in crate::migrate) fn take_with(
    store: &Path,
    into: &Path,
    label: &str,
    patience: Duration,
    copied: &mut dyn FnMut(),
) -> Result<Taken, Failure> {
    let mut last = Failure::Changing;
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(PAUSE);
        }
        let (result, in_use) = match lock(store) {
            Lock::Taken => (
                snapshot_in_use(store, into, label).map_err(Failure::from),
                true,
            ),
            Lock::Free(lock) => (
                files(
                    store,
                    into,
                    lock.map(|lock| (lock, patience)),
                    copied,
                    free_bytes(into)?,
                )
                .and_then(|files| Ok(snapshot(&files, into, label)?)),
                false,
            ),
        };
        match result {
            Ok(copy) => return Ok(Taken { copy, in_use }),
            // Waiting makes no room.
            Err(full @ Failure::NoSpace { .. }) => return Err(full),
            // Nobody has it open, and it was still while it was copied.
            Err(bad @ Failure::Damaged(_)) if !in_use => return Err(bad),
            Err(error) => last = error,
        }
    }
    Err(last)
}

enum Lock {
    /// A phux has the store open.
    Taken,
    /// None does, nor can one while this is kept. An old store may have no
    /// file to lock, and none is made for it.
    Free(Option<File>),
}

fn lock(store: &Path) -> Lock {
    let Ok(file) = File::open(phux_config::socket::server_lock_path(store)) else {
        return Lock::Free(None);
    };
    // Shared, so that two of these don't take each other for a server.
    match file.try_lock_shared() {
        Ok(()) => Lock::Free(Some(file)),
        Err(TryLockError::WouldBlock) => Lock::Taken,
        // A filesystem without locks, where a server runs without one too.
        Err(TryLockError::Error(_)) => Lock::Free(None),
    }
}

/// The files of a store that say something. The third one SQLite keeps, with
/// `-shm`, is only an index.
const PARTS: [&str; 3] = ["", "-wal", "-journal"];

/// What changes when somebody writes to a file. None when it isn't there.
type Stamp = Option<(u64, u64, u64, [i64; 4])>;

fn stamp(path: &Path) -> io::Result<Stamp> {
    match fs::metadata(path) {
        Ok(m) => {
            let times = [m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()];
            Ok(Some((m.dev(), m.ino(), m.len(), times)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn beside(store: &Path, part: &str) -> PathBuf {
    let mut path = store.as_os_str().to_owned();
    path.push(part);
    path.into()
}

/// Copy the files of a store nobody has open, as they are. They count only
/// when none changed from the first look to the last. Until then `lock` is
/// kept, but no longer than a server would wait for it.
pub(in crate::migrate) fn files(
    store: &Path,
    into: &Path,
    lock: Option<(File, Duration)>,
    copied: &mut dyn FnMut(),
    available: u64,
) -> Result<PathBuf, Failure> {
    let reading = |source| Failure::Io {
        doing: "reading",
        path: store.to_owned(),
        source,
    };
    let stamps = || -> io::Result<Vec<Stamp>> {
        let parts = PARTS.iter();
        parts.map(|part| stamp(&beside(store, part))).collect()
    };
    let before = stamps().map_err(reading)?;
    // Count the raw files and the snapshot. Never read past this budget,
    // even if a writer grows the store after the space check.
    let needed = before
        .iter()
        .flatten()
        .fold(HEADROOM, |total, (_, _, len, _)| {
            total.saturating_add(len.saturating_mul(2))
        });
    if available < needed {
        return Err(Failure::NoSpace {
            dir: into.to_owned(),
            needed,
            available,
        });
    }
    let dir = into.join("files");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).map_err(reading)?;
    let copy = dir.join("store.sqlite3");
    let mut lock = lock.map(|(lock, patience)| (lock, Instant::now() + patience));
    for (part, there) in PARTS.iter().zip(&before) {
        if let Some((_, _, len, _)) = there {
            copy_file(&beside(store, part), &beside(&copy, part), *len, &mut lock)
                .map_err(reading)?;
        }
    }
    copied();
    if stamps().map_err(reading)? != before {
        return Err(Failure::Changing);
    }
    Ok(copy)
}

fn copy_file(
    from: &Path,
    to: &Path,
    len: u64,
    lock: &mut Option<(File, Instant)>,
) -> io::Result<()> {
    let mut from = File::open(from)?.take(len);
    let mut to = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(to)?;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        lock.take_if(|(_, until)| Instant::now() >= *until);
        match from.read(&mut buffer)? {
            0 => return Ok(()),
            read => to.write_all(&buffer[..read])?,
        }
    }
}

fn free_bytes(dir: &Path) -> Result<u64, Failure> {
    let failed = |source| Failure::Io {
        doing: "checking free space in",
        path: dir.to_owned(),
        source,
    };
    let stat = rustix::fs::statvfs(dir).map_err(|error| failed(error.into()))?;
    if stat.f_blocks == 0 || stat.f_frsize == 0 || stat.f_bavail > stat.f_blocks {
        return Err(failed(io::Error::other("unknown filesystem capacity")));
    }
    stat.f_bavail
        .checked_mul(stat.f_frsize)
        .ok_or_else(|| failed(io::Error::other("free space overflow")))
}
