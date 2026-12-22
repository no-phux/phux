//! What core's test host takes from its own support file, and files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use phux_core::SessionKey;
use phux_core::block::{EndsWith, Facts, HostKey};
use rusqlite::Connection;

pub const HOST: HostKey = HostKey::from_bytes([0xaa; 16]);
pub const FAR: HostKey = HostKey::from_bytes([0xbb; 16]);
pub const INTAKE: SessionKey = SessionKey::from_bytes([0; 16]);
pub const FACTS: Facts = Facts {
    placeable: true,
    needs_binding: false,
    can_be_bound_to: true,
    can_run_again: true,
    controllable: true,
    ends_with: EndsWith::Server,
    holds_server: true,
    converses: true,
};

/// Every file under `dir` and what it holds.
pub fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

/// What a crash right now would leave of the store at `path`: its file and
/// its write-ahead file.
pub fn crashed(path: &Path, to: &Path) -> PathBuf {
    std::fs::create_dir_all(to).unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    for end in ["", "-wal", "-shm"] {
        let (from, to) = (
            path.with_file_name(format!("{name}{end}")),
            to.join(format!("{name}{end}")),
        );
        match std::fs::copy(&from, &to) {
            Ok(_) => {}
            Err(_) => drop(std::fs::remove_file(&to)),
        }
    }
    to.join(name)
}

/// SQLite on the file itself, past the store.
pub fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}
