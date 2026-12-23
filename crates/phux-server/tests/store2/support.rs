//! What core's test host takes from its own support file, and files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use phux_core::block::{CreatorName, EndsWith, Facts, HostKey, Model};
use phux_core::{SessionKey, Stamp};
use phux_server::org_store::v2::{Opened, Registration, Seed, Store};
use rusqlite::Connection;
use rusqlite::types::Value;
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

use crate::host::Host;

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

/// The checksum of a row as the store writes it, worked out on its own from
/// what `table.rs` says.
fn sum(table: &str, cells: &[(String, Value)]) -> Vec<u8> {
    let mut cells: Vec<_> = cells.iter().filter(|(name, _)| name != "sum").collect();
    cells.sort_by(|a, b| a.0.cmp(&b.0));
    let mut all = Vec::new();
    let mut add = |bytes: &[u8]| {
        all.extend((bytes.len() as u64).to_be_bytes());
        all.extend(bytes);
    };
    add(table.as_bytes());
    for (name, value) in cells {
        let (kind, bytes) = match value {
            Value::Null => continue,
            Value::Integer(n) => ("integer", n.to_be_bytes().to_vec()),
            Value::Real(n) => ("real", n.to_be_bytes().to_vec()),
            Value::Text(text) => ("text", text.clone().into_bytes()),
            Value::Blob(bytes) => ("blob", bytes.clone()),
        };
        add(name.as_bytes());
        add(kind.as_bytes());
        add(&bytes);
    }
    Sha256::digest(&all)[..8].to_vec()
}

/// Give every row of a table the checksum of what it holds, as whoever wrote
/// it on purpose would have.
pub fn reseal(db: &Connection, table: &str) {
    let mut rows = Vec::new();
    {
        let mut all = db
            .prepare(&format!("SELECT rowid AS rowid, * FROM {table}"))
            .unwrap();
        let names: Vec<_> = all.column_names().map(str::to_owned).collect();
        let mut found = all.query([]).unwrap();
        while let Some(row) = found.next().unwrap() {
            let cells: Vec<(String, Value)> = (1..names.len())
                .map(|at| (names[at].clone(), row.get(at).unwrap()))
                .collect();
            rows.push((row.get::<_, i64>(0).unwrap(), sum(table, &cells)));
        }
    }
    for (rowid, sum) in rows {
        let sql = format!("UPDATE {table} SET sum = ?1 WHERE rowid = ?2");
        db.execute(&sql, rusqlite::params![sum, rowid]).unwrap();
    }
}

/// [`crashed`] into a directory of its own.
pub fn copy(from: &Path) -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = crashed(from, dir.path());
    // SQLite makes its index of the write-ahead file anew.
    drop(std::fs::remove_file(end(&path, "-shm")));
    (dir, path)
}

pub fn end(path: &Path, end: &str) -> PathBuf {
    path.with_file_name(format!("v2.sqlite3{end}"))
}

pub fn flip(path: &Path, at: usize) {
    let mut bytes = std::fs::read(path).unwrap();
    bytes[at] ^= 1;
    std::fs::write(path, bytes).unwrap();
}

pub fn empty() -> Seed {
    Seed::new(Host::new().model.into_rows())
}

pub fn work(model: &Model) -> SessionKey {
    model.sessions().find(|s| s.name == "work").unwrap().key
}

pub fn register(
    store: &mut Store,
    creator: &CreatorName,
    proof: u8,
    held: &BTreeSet<phux_core::block::CreatorGeneration>,
) -> u64 {
    let asked = Registration {
        creator,
        declaration: "declared",
        proof_hash: [proof; 32],
        held,
    };
    store.register(&asked, Stamp(1)).unwrap().0
}

/// Whether the next start still has something to mend.
pub fn stays_mended(opened: Opened, path: &Path, now: Stamp) -> bool {
    let (aside, model) = (opened.store.set_aside().unwrap(), opened.model);
    drop(opened.store);
    let again = Store::open(path, now).unwrap();
    assert_eq!(again.model, model);
    again.mended || again.store.set_aside().unwrap() != aside
}
