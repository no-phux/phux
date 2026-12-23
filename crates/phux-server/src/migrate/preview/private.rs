//! A folder nobody else can look into, gone when it is no longer needed.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

const PREFIX: &str = "phux-preview-";

/// Characters after it.
const RANDOM: usize = 24;

/// The folder. It is locked for as long as it is used, so that the next run
/// can tell one that a killed run left from one that is in use.
#[derive(Debug)]
pub struct Private {
    path: PathBuf,
    /// The folder itself, locked.
    _lock: File,
}

impl Private {
    /// Make one in `temp`, and remove what killed runs left there.
    ///
    /// # Errors
    ///
    /// When it can't be made.
    pub fn create(temp: &Path) -> io::Result<Self> {
        loop {
            let path = tempfile::Builder::new()
                .prefix(PREFIX)
                .rand_bytes(RANDOM)
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(temp)?
                .keep();
            // Another run may take it for a leftover until it is locked.
            if let Some(lock) = lock_leftover(&path)? {
                let mine = Self { path, _lock: lock };
                mine.sweep(temp);
                return Ok(mine);
            }
        }
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Remove it, though somebody may still be writing into it. For the end
    /// of the process only.
    pub fn remove(&self) {
        // A file made meanwhile keeps the folder from going.
        for _ in 0..100 {
            match fs::remove_dir_all(&self.path) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                _ => return,
            }
        }
    }

    /// Best effort: what can't be removed is not this user's, or in use.
    fn sweep(&self, temp: &Path) {
        let Ok(me) = fs::metadata(&self.path).map(|own| own.uid()) else {
            return;
        };
        for entry in fs::read_dir(temp).into_iter().flatten().flatten() {
            let path = entry.path();
            let is_ours = entry.file_name().to_str().is_some_and(is_named)
                && fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && m.uid() == me);
            // The lock is held until the folder is gone.
            if is_ours && let Ok(Some(_lock)) = lock_leftover(&path) {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        self.remove();
    }
}

fn is_named(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|id| id.len() == RANDOM && id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The folder at `path`, locked. None when a run uses it or it is gone.
fn lock_leftover(path: &Path) -> io::Result<Option<File>> {
    let dir = match File::open(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        dir => dir?,
    };
    match dir.try_lock() {
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error),
        Ok(()) => {}
    }
    // Whoever had the lock before may have removed it.
    let is_there = fs::metadata(path).is_ok_and(|there| {
        dir.metadata()
            .is_ok_and(|dir| (dir.dev(), dir.ino()) == (there.dev(), there.ino()))
    });
    Ok(is_there.then_some(dir))
}
