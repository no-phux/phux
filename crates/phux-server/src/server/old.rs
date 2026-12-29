//! A 1.x server that still runs beside this one. Its programs stay in it: they
//! are not carried over, and nobody ends them but the person.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use phux_config::socket::LINE_ONE_SOCKET;
use rusqlite::Connection;
use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};

use crate::org_store::store_in;
use crate::runtime::First;

/// A 1.x server that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Old {
    /// Where it listens.
    pub socket: PathBuf,
    /// How many panes it keeps, and in how many sessions. `None` when its
    /// store can't be read.
    pub kept: Option<(u32, u32)>,
}

impl Old {
    /// Whether one runs beside the server on `socket`. This waits for nothing,
    /// also where the old one is frozen and has more callers than it can hold.
    pub(crate) fn is_beside(socket: &Path) -> bool {
        use rustix::io::Errno;
        let calls = || {
            let at = SocketAddrUnix::new(socket.with_file_name(LINE_ONE_SOCKET))?;
            let caller = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
            rustix::io::ioctl_fionbio(&caller, true)?;
            net::connect(&caller, &at)
        };
        matches!(calls(), Ok(()) | Err(Errno::AGAIN | Errno::INPROGRESS))
    }

    /// What is there of one beside the server on `socket`. One that is stopped
    /// takes its socket away, and one that breaks down leaves it.
    pub(crate) fn looked_for(socket: &Path) -> First {
        if Self::is_beside(socket) {
            First::Runs
        } else if socket.with_file_name(LINE_ONE_SOCKET).exists() {
            First::Broke
        } else {
            First::Gone
        }
    }

    /// The one beside the 2.0 server on `socket`, while it runs.
    #[must_use]
    pub fn beside(socket: &Path) -> Option<Self> {
        let socket = socket.with_file_name(LINE_ONE_SOCKET);
        if !Self::is_beside(&socket) {
            return None;
        }
        let store = store_in(&phux_config::instance::state_dir(), &socket);
        let kept = kept(&store)
            .inspect_err(|why| tracing::debug!(%why, "the store of the 1.x server"))
            .ok();
        Some(Self { socket, kept })
    }
}

/// The names of the sessions in a 2.0 store, which its server may have open.
pub(super) fn names(store: &Path) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    look(store, |open| {
        let mut names = open.prepare("SELECT name FROM sessions")?;
        names.query_map([], |row| row.get(0))?.collect()
    })
}

fn kept(store: &Path) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    // What an agent says of itself is no pane of its own.
    let sql =
        "SELECT COUNT(*), COUNT(DISTINCT session) FROM resources WHERE kind <> 'agent-session'";
    look(store, |open| {
        open.query_row(sql, [], |row| Ok((row.get(0)?, row.get(1)?)))
    })
}

/// Read a store that its server has open, without changing it.
fn look<T>(
    store: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, Box<dyn std::error::Error>> {
    // Opening the store itself could fold its journal into it.
    let dir = tempfile::tempdir()?;
    let copy = dir.path().join("store");
    std::fs::copy(store, &copy)?;
    let journal = |at: &Path| {
        let mut name = at.as_os_str().to_owned();
        name.push("-wal");
        PathBuf::from(name)
    };
    if journal(store).is_file() {
        std::fs::copy(journal(store), journal(&copy))?;
    }
    Ok(read(&Connection::open(&copy)?)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    #[test]
    fn one_that_is_frozen_is_seen_without_waiting_for_it() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let new = dir.path().join("phux2.sock");
        assert_eq!(Old::looked_for(&new), First::Gone);
        let old = UnixListener::bind(dir.path().join(LINE_ONE_SOCKET))?;
        net::listen(&old, 1)?;
        // Nobody takes these in. One that waits would never end on Linux, and
        // a Mac turns the later ones away.
        let seen: Vec<bool> = (0..8).map(|_| Old::is_beside(&new)).collect();
        assert!(seen[0], "{seen:?}");
        drop(old);
        assert_eq!(Old::looked_for(&new), First::Broke);
        Ok(())
    }

    #[test]
    fn a_count_changes_nothing_and_never_guesses() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let store = dir.path().join("v1.sqlite3");
        kept(&store).unwrap_err();
        let open = Connection::open(&store)?;
        open.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE resources (key BLOB, session BLOB, kind TEXT);
             INSERT INTO resources VALUES (x'01', x'aa', 'terminal');
             INSERT INTO resources VALUES (x'02', x'aa', 'document');
             INSERT INTO resources VALUES (x'03', x'bb', 'agent-session');",
        )?;
        let files = || -> std::io::Result<Vec<(std::ffi::OsString, Vec<u8>)>> {
            let mut files = Vec::new();
            for entry in std::fs::read_dir(dir.path())? {
                let entry = entry?;
                files.push((entry.file_name(), std::fs::read(entry.path())?));
            }
            files.sort();
            Ok(files)
        };
        let before = files()?;
        assert_eq!(kept(&store)?, (2, 1));
        assert_eq!(files()?, before);
        drop(open);

        std::fs::write(&store, b"no store")?;
        kept(&store).unwrap_err();
        Ok(())
    }
}
