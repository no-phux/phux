//! The last words of a terminal UI that runs beside phux and crashed. On the
//! screen they are gone with the next command.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// How a record starts.
pub(super) const START: &str = "blood client ended at ";
/// The most the file holds: some crashes, each of at most 64 KiB.
const MOST: usize = 256 << 10;

pub(super) fn path_in(state: &Path) -> PathBuf {
    state.join("client-crash.log")
}

/// Keep what the client said as it ended, and answer where.
///
/// # Errors
///
/// The state directory cannot be written.
pub(crate) fn keep_client_crash(ended: &str, version: &str, words: &str) -> io::Result<PathBuf> {
    let state = phux_config::instance::state_dir();
    keep_in(&state, ended, version, words)
}

fn keep_in(state: &Path, ended: &str, version: &str, words: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(state)?;
    let path = path_in(state);
    let mut all = fs::read(&path).unwrap_or_default();
    let at = super::iso8601_now();
    let words = words.trim_end();
    all.extend(format!("{START}{at}: {ended} (phux {version})\n{words}\n").bytes());
    let over = all.len().saturating_sub(MOST);
    if over > 0 {
        let line = all[over..].iter().position(|byte| *byte == b'\n');
        all.drain(..line.map_or(over, |at| over + at + 1));
    }
    // Another client may be read or crash at the same time.
    let new = state.join(format!(".client-crash.{}", std::process::id()));
    super::write_owner_only(&new, &all)?;
    fs::rename(&new, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::{MOST, keep_in};

    #[test]
    fn crashes_are_kept_for_the_owner_and_the_oldest_go() -> std::io::Result<()> {
        let state = tempfile::tempdir()?;
        let long = "word\n".repeat(12 << 10);
        for n in 0..6 {
            keep_in(state.path(), &format!("crash {n}"), "1", &long)?;
        }
        let path = keep_in(
            state.path(),
            "exited with status 101",
            "1",
            "blood trap: x\n",
        )?;
        let kept = std::fs::read_to_string(&path)?;
        assert!(kept.len() <= MOST && !kept.contains("crash 0") && kept.contains("crash 5"));
        assert!(kept.ends_with("exited with status 101 (phux 1)\nblood trap: x\n"));
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(state.path())?.count(), 1);
        Ok(())
    }
}
