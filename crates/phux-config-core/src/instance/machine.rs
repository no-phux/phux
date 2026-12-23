//! Which machine a state directory belongs to.
//!
//! Clusters and lab machines often share one home over a network
//! filesystem, so every host resolves the same state directory. Its SQLite
//! stores run in WAL mode, which needs memory shared between processes on
//! one host: two hosts on one file can corrupt it. The first machine to use
//! a state directory records itself in [`IDENTITY_FILE`]; any other machine
//! keeps its state in `machines/<identity>/` inside it. Nothing is moved: a
//! directory without the file is adopted in place.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file in a state directory naming the machine it belongs to.
pub const IDENTITY_FILE: &str = "machine-id";

/// Where other machines keep their state inside a shared state directory.
const MACHINES_DIR: &str = "machines";

/// Lets one host play several in tests; debug builds only.
const TEST_ENV: &str = "PHUX_TEST_MACHINE_ID";

/// `shared` when it belongs to this machine, or when this machine cannot be
/// identified; otherwise this machine's directory inside it.
pub(super) fn scope(shared: PathBuf) -> PathBuf {
    match identity() {
        Some(me) => scope_for(shared, &me),
        None => shared,
    }
}

/// [`scope`], for a caller that may write nothing: a directory that names
/// nobody is taken as it is and stays unmarked.
pub(super) fn scope_as_found(shared: PathBuf) -> PathBuf {
    let owner = recorded(&shared);
    match identity().zip(owner) {
        Some((me, owner)) if owner != me => shared.join(MACHINES_DIR).join(me),
        _ => shared,
    }
}

/// [`scope`] for the machine `me`.
fn scope_for(shared: PathBuf, me: &str) -> PathBuf {
    match recorded(&shared).or_else(|| adopt(&shared, me)) {
        Some(owner) if owner != me => shared.join(MACHINES_DIR).join(me),
        _ => shared,
    }
}

/// The sentence the server log and `phux doctor` show when `shared` names
/// another machine, so this one keeps its state apart.
pub(super) fn note(shared: &Path) -> Option<String> {
    let me = identity()?;
    let owner = recorded(shared).filter(|owner| *owner != me)?;
    Some(format!(
        "{} belongs to machine {owner}; this machine, {me}, keeps its state in {}. \
         If this is the same machine under a new name, write {me} into {}",
        shared.display(),
        shared.join(MACHINES_DIR).join(&me).display(),
        shared.join(IDENTITY_FILE).display(),
    ))
}

/// Adopt an existing directory after a lookup found no owner. On a collision,
/// read the winner once. An in-progress, empty marker still names nobody.
fn adopt(shared: &Path, me: &str) -> Option<String> {
    if !shared.is_dir() {
        return None;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = match options.open(shared.join(IDENTITY_FILE)) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => return recorded(shared),
        Err(_) => return None,
    };
    file.write_all(format!("{me}\n").as_bytes()).ok()?;
    Some(me.to_owned())
}

/// The machine named in `shared`. An empty file is one being written, and
/// names nobody yet.
fn recorded(shared: &Path) -> Option<String> {
    let text = std::fs::read_to_string(shared.join(IDENTITY_FILE)).ok()?;
    let owner = text.trim();
    (!owner.is_empty()).then(|| owner.to_owned())
}

/// This machine's identity as a path segment, or `None` when it has none.
fn identity() -> Option<String> {
    static IDENTITY: OnceLock<Option<String>> = OnceLock::new();
    if cfg!(debug_assertions)
        && let Some(id) = std::env::var_os(TEST_ENV).filter(|id| !id.is_empty())
    {
        return Some(segment(&id.to_string_lossy()));
    }
    IDENTITY.get_or_init(detect).clone()
}

/// The host name with the machine id: cloned machines can share
/// `/etc/machine-id`, and the host name tells them apart.
#[cfg(target_os = "linux")]
#[allow(
    clippy::unnecessary_wraps,
    reason = "one signature for every platform; macOS can find none"
)]
fn detect() -> Option<String> {
    let host = super::local_host_name();
    let id = ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .iter()
        .find_map(|path| {
            let id = std::fs::read_to_string(path).ok()?;
            let id = id.trim();
            (!id.is_empty()).then(|| id.to_owned())
        });
    Some(segment(
        &id.map_or_else(|| host.clone(), |id| format!("{host}-{id}")),
    ))
}

/// The hardware UUID. Not the host name: a Mac without one set takes
/// whatever name the network hands it, and its state would move with it.
#[cfg(target_os = "macos")]
fn detect() -> Option<String> {
    use sysctl::{Ctl, Sysctl as _};

    let value = Ctl::new("kern.uuid").ok()?.value().ok()?;
    let uuid = value.as_string()?.trim();
    (!uuid.is_empty()).then(|| segment(uuid))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "one signature for every platform; macOS can find none"
)]
fn detect() -> Option<String> {
    Some(segment(&super::local_host_name()))
}

/// `raw` with anything outside `[A-Za-z0-9_-]` as `-`, so it is one path
/// segment.
fn segment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_state_directory_records_its_machine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = dir.path().join("phux");
        // Nothing to adopt yet: no directory, nothing written.
        assert_eq!(scope_for(shared.clone(), "alpha"), shared);
        assert!(!shared.exists());

        std::fs::create_dir(&shared).expect("mkdir");
        assert_eq!(scope_for(shared.clone(), "alpha"), shared);
        assert_eq!(recorded(&shared).as_deref(), Some("alpha"));
    }

    #[test]
    fn a_losing_adopter_reads_the_completed_winner() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        // Both machines saw no marker before alpha finished first.
        assert_eq!(adopt(dir.path(), "alpha").as_deref(), Some("alpha"));
        assert_eq!(adopt(dir.path(), "beta").as_deref(), Some("alpha"));
        assert_eq!(recorded(dir.path()).as_deref(), Some("alpha"));
        Ok(())
    }

    #[test]
    fn the_same_machine_keeps_using_it_in_place() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(IDENTITY_FILE), "alpha\n").expect("write");
        assert_eq!(scope_for(dir.path().to_owned(), "alpha"), dir.path());
    }

    #[test]
    fn another_machine_gets_a_directory_of_its_own() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(IDENTITY_FILE), "alpha\n").expect("write");
        assert_eq!(
            scope_for(dir.path().to_owned(), "beta"),
            dir.path().join("machines").join("beta")
        );
        // The shared directory still names its first machine.
        assert_eq!(recorded(dir.path()).as_deref(), Some("alpha"));
    }

    #[test]
    fn an_existing_store_without_an_identity_is_adopted_in_place() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = dir.path().join("org").join("v1.sqlite3");
        std::fs::create_dir_all(store.parent().expect("parent")).expect("mkdir");
        std::fs::write(&store, b"records").expect("write");

        assert_eq!(scope_for(dir.path().to_owned(), "alpha"), dir.path());
        assert_eq!(recorded(dir.path()).as_deref(), Some("alpha"));
        assert_eq!(std::fs::read(&store).expect("store stays"), b"records");
    }

    #[test]
    fn an_identity_being_written_names_nobody() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(IDENTITY_FILE), "").expect("write");
        assert_eq!(scope_for(dir.path().to_owned(), "beta"), dir.path());
    }

    #[test]
    fn identities_are_one_path_segment() {
        assert_eq!(segment("../a/b.c"), "---a-b-c");
    }

    #[test]
    fn this_machine_has_an_identity() {
        assert!(detect().is_some_and(|id| !id.is_empty()));
    }
}
