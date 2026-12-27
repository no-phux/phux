//! Crash-safe workspace autosave (ADR-0150).
//!
//! `phux server --autosave PATH` keeps an archive at `PATH` that a crash,
//! `SIGKILL` or power loss cannot leave missing, torn, or minutes stale. The
//! server thread probes `ServerState::workspace_revision` once a second (in
//! memory, no I/O); a saver thread restores `PATH` once on a cold start, then
//! debounces revision changes ([`Debounce`]) into [`write_atomic`] saves, with
//! a periodic floor for drift the revision does not cover. The archive format
//! is the embedder's [`WorkspaceArchiver`], so it cannot drift from
//! `phux workspace save`; the saver dials the server's own socket like any
//! client.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A change is saved once the revision has held still this long.
pub const QUIET: Duration = Duration::from_secs(2);

/// The sibling temp file an autosave writes before the rename. Fixed (one
/// server per archive), so an interrupted write is overwritten, not leaked.
#[must_use]
pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".autosave.tmp");
    path.with_file_name(name)
}

/// Replace `path` with `bytes`, crash- and power-loss-safe.
///
/// Writes a `0600` sibling temp file, `fsync`s it, renames it over `path`,
/// then `fsync`s the directory so the rename itself is durable: any instant
/// leaves either the old file or the new one, never a torn one.
///
/// # Errors
///
/// Any I/O failure; the previous `path` is then untouched.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;
    let tmp = temp_path(path);
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600).custom_flags(nix::libc::O_NOFOLLOW);
    }
    let written = options.open(&tmp).and_then(|mut file| {
        // `mode` applies only on create; a leftover temp keeps its own.
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()
    });
    if let Err(err) = written.and_then(|()| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, secs: u64) -> Instant {
        base + Duration::from_secs(secs)
    }

    /// A policy that has saved `revision` at `now`, with the floor armed.
    fn armed(now: Instant, revision: u64) -> Debounce {
        let mut debounce = Debounce::unsaved(now, revision);
        debounce.saved(now, revision);
        debounce
    }

    /// Fresh or restored: saved after [`QUIET`]. Unchanged: waits for the
    /// floor, which a failed restore disarms.
    #[test]
    fn an_unchanged_workspace_saves_by_quiet_floor_or_never() {
        let t0 = Instant::now();
        assert_eq!(Debounce::unsaved(t0, 7).deadline(), Some(t0 + QUIET));
        let debounce = armed(t0, 7);
        assert_eq!(debounce.deadline(), Some(t0 + FLOOR));
        assert!(!debounce.due(at(t0, 59)) && debounce.due(at(t0, 60)));
        assert_eq!(Debounce::saved_at(t0, 7).deadline(), None);
    }

    #[test]
    fn a_change_saves_after_the_quiet_period() {
        let t0 = Instant::now();
        let mut debounce = armed(t0, 1);
        debounce.observe(at(t0, 5), 2);
        assert_eq!(debounce.deadline(), Some(at(t0, 5) + QUIET));
        // Another change restarts the quiet period.
        debounce.observe(at(t0, 6), 3);
        assert!(!debounce.due(at(t0, 7)));
        assert!(debounce.due(at(t0, 8)));
    }

    #[test]
    fn a_workspace_that_never_settles_still_saves_by_the_max_delay() {
        let t0 = Instant::now();
        let mut debounce = armed(t0, 0);
        for second in 1..=20 {
            debounce.observe(at(t0, second), second);
            if debounce.due(at(t0, second)) {
                assert_eq!(second, 1 + MAX_DELAY.as_secs());
                return;
            }
        }
        panic!("a constantly changing workspace was never saved");
    }

    #[test]
    fn changing_back_to_the_saved_revision_is_clean() {
        let t0 = Instant::now();
        let mut debounce = Debounce::saved_at(t0, 1);
        debounce.observe(at(t0, 1), 2);
        debounce.observe(at(t0, 2), 1);
        assert_eq!(debounce.deadline(), None);
    }

    #[test]
    fn a_change_during_the_capture_stays_dirty() {
        let t0 = Instant::now();
        let mut debounce = armed(t0, 1);
        debounce.observe(at(t0, 1), 2);
        let captured = debounce.latest();
        debounce.observe(at(t0, 4), 3);
        debounce.saved(at(t0, 4), captured);
        assert!(debounce.deadline().unwrap() <= at(t0, 4) + QUIET);
        debounce.saved(at(t0, 7), 3);
        assert_eq!(debounce.deadline(), Some(at(t0, 7) + FLOOR));
    }

    #[test]
    fn a_failed_save_retries_after_quiet_and_a_success_arms_the_floor() {
        let t0 = Instant::now();
        let mut debounce = Debounce::saved_at(t0, 1);
        debounce.observe(at(t0, 1), 2);
        debounce.failed(at(t0, 3));
        assert_eq!(debounce.deadline(), Some(at(t0, 3) + QUIET));
        debounce.saved(at(t0, 5), 2);
        assert_eq!(debounce.deadline(), Some(at(t0, 5) + FLOOR));
    }

    #[test]
    fn write_atomic_replaces_owner_only_and_a_failure_keeps_the_previous() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("workspace.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert!(!temp_path(&path).exists());
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // A save killed mid-write leaves its temp file: the next save
        // truncates and renames it, so none of it survives, not its mode.
        assert!(fs::write(temp_path(&path), b"a longer, torn save").is_ok());
        let loose = fs::Permissions::from_mode(0o644);
        assert!(fs::set_permissions(temp_path(&path), loose).is_ok());
        assert!(write_atomic(&path, b"two").is_ok());
        assert_eq!(fs::read(&path).ok().as_deref(), Some(&b"two"[..]));
        assert!(!temp_path(&path).exists());
        let mode = fs::metadata(&path).map(|meta| meta.permissions().mode());
        assert_eq!(mode.ok().map(|mode| mode & 0o777), Some(0o600));
        // A directory squatting on the temp path makes the open fail.
        fs::create_dir(temp_path(&path)).unwrap();
        assert!(write_atomic(&path, b"torn").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"two");
    }
}
