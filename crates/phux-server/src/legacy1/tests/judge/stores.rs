//! Records that were really stored: every frozen sample, and a copy of a
//! store someone allowed to be looked at.

use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use phux_core::block::read_row;
use phux_core::org::Authority;
use phux_core::{AuthorityId, InstanceId, Org, SessionKey};
use rusqlite::{Connection, OpenFlags};
use serde::de::DeserializeOwned;

use super::histories::read;
use super::judge;
use crate::upgrade::blob::OrgBlob;

fn fixtures(folder: &str) -> Result<Vec<PathBuf>, String> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(|why| why.to_string())?;
    let folder = Path::new(&root).join("tests/fixtures").join(folder);
    let files = std::fs::read_dir(&folder).map_err(|why| format!("{folder:?}: {why}"))?;
    let mut files: Vec<_> = files.filter_map(|file| Some(file.ok()?.path())).collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("{folder:?} has no samples"));
    }
    Ok(files)
}

/// Judge one server's records. What it says has no name in it.
fn check(org: &Org) -> Result<String, String> {
    let kept = read(org).map_err(|rules| format!("no model: {rules}"))?;
    let model = kept.model().map_err(|_| "no model")?;
    let report = judge(org, model);
    let size = format!(
        "{} sessions, {} panes, {} tabs",
        org.sessions().count(),
        org.resources().count(),
        model.tabs().count()
    );
    if report.is_empty() {
        return Ok(size);
    }
    Err(format!("{size}: {report}"))
}

fn restore(stored: OrgBlob) -> Result<Org, String> {
    let restored = Org::restore(
        stored.authority,
        InstanceId::from_bytes([1; 16]),
        stored.sessions,
        stored.resources,
        stored.arrangements,
        [],
    );
    // What is wrong would name it.
    restored.map_err(|_| "1.x would not open these records".to_owned())
}

/// What a running server hands to the one that takes over from it.
#[test]
fn every_frozen_handoff_is_what_it_means() -> Result<(), String> {
    let mut judged = 0;
    for file in fixtures("upgrade-blob")? {
        let text = std::fs::read_to_string(&file).map_err(|why| why.to_string())?;
        let mut blob: serde_json::Value =
            serde_json::from_str(&text).map_err(|why| why.to_string())?;
        // The oldest had no records to hand over.
        let org = blob["org"].take();
        if org.is_null() {
            continue;
        }
        let stored = serde_json::from_value(org).map_err(|why| format!("{file:?}: {why}"))?;
        check(&restore(stored)?).map_err(|why| format!("{file:?}: {why}"))?;
        judged += 1;
    }
    if judged == 0 {
        return Err("no sample holds any records".to_owned());
    }
    Ok(())
}

/// The samples come with `test/freeze-1x-formats`.
#[test]
#[ignore = "until the frozen organization stores are on this branch"]
fn every_frozen_store_is_what_it_means() -> Result<(), String> {
    for file in fixtures("frozen/org-store")? {
        let sql = std::fs::read_to_string(&file).map_err(|why| why.to_string())?;
        let store = Connection::open_in_memory().map_err(|why| why.to_string())?;
        store.execute_batch(&sql).map_err(|why| why.to_string())?;
        let org = restore(stored(&store)?)?;
        check(&org).map_err(|why| format!("{file:?}: {why}"))?;
    }
    Ok(())
}

fn rows<T: DeserializeOwned>(store: &Connection, table: &str) -> Result<Vec<T>, String> {
    let unread = |_| format!("the {table} can't be read");
    let sql = format!("SELECT record FROM {table}");
    let mut rows = store.prepare(&sql).map_err(unread)?;
    let rows = rows.query_map([], |row| row.get::<_, String>(0));
    let rows = rows.map_err(unread)?;
    rows.map(|text| {
        let text = text.map_err(unread)?;
        // Why not would quote the row.
        read_row(&text).map_err(|_| format!("one of the {table} can't be read"))
    })
    .collect()
}

fn stored(store: &Connection) -> Result<OrgBlob, String> {
    let key = |name: &str| -> Result<[u8; 16], String> {
        let sql = "SELECT v FROM meta WHERE k = ?1";
        let bytes: Vec<u8> = store
            .query_row(sql, [name], |row| row.get(0))
            .map_err(|_| format!("no {name}"))?;
        bytes.try_into().map_err(|_| format!("{name} is no key"))
    };
    Ok(OrgBlob {
        authority: Authority {
            id: AuthorityId::from_bytes(key("authority")?),
            inbox_session: SessionKey::from_bytes(key("inbox_session")?),
        },
        sessions: rows(store, "sessions")?,
        resources: rows(store, "resources")?,
        arrangements: rows(store, "arrangements")?,
    })
}

/// A finished copy, opened so that nothing can be written to it or beside
/// it. Never a store a server may have open.
fn open_copy(path: &Path) -> Result<Connection, String> {
    let path = path.canonicalize().map_err(|_| "no such copy")?;
    let text = path.to_str().ok_or("not a path sqlite takes")?;
    if text.contains("/.local/state/") || text.contains("/phux/org/") {
        return Err("that is where servers keep their stores: judge a copy".to_owned());
    }
    // Made with VACUUM INTO, it is one file. More means it was open.
    if ["-wal", "-shm", "-journal"]
        .iter()
        .any(|end| Path::new(&format!("{text}{end}")).exists())
    {
        return Err("that is not a finished copy: make one with VACUUM INTO".to_owned());
    }
    let escaped = text
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    let uri = format!("file:{escaped}?mode=ro&immutable=1");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    Connection::open_with_flags(uri, flags).map_err(|_| "that is no database".to_owned())
}

/// Judge a copy, and say only counts and kinds, whatever goes wrong.
fn judge_copy(path: &Path) -> Result<String, String> {
    let loud = panic::take_hook();
    // A panic may quote what it met.
    panic::set_hook(Box::new(|_| {}));
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        check(&restore(stored(&open_copy(path)?)?)?)
    }));
    panic::set_hook(loud);
    result.unwrap_or_else(|_| Err("it stopped half way".to_owned()))
}

/// ```sh
/// PHUX_TEST_STORE_COPY=/path/to/copy.sqlite3 cargo nextest run -p phux-server \
///     --run-ignored only --no-capture a_copy_of_a_real_store
/// ```
#[test]
#[ignore = "judges the copy PHUX_TEST_STORE_COPY names, with its owner's leave"]
#[expect(clippy::print_stdout, reason = "the counts are the result")]
fn a_copy_of_a_real_store_is_what_it_means() -> Result<(), String> {
    let path = std::env::var_os("PHUX_TEST_STORE_COPY").ok_or("PHUX_TEST_STORE_COPY is not set")?;
    println!("{}", judge_copy(Path::new(&path))?);
    Ok(())
}

const SECRET: &str = "hunter2";

/// A store whose every text is a secret, and one that can't be read at all.
#[test]
fn nothing_about_a_copy_is_said_but_counts() -> Result<(), String> {
    let folder = tempfile::tempdir().map_err(|why| why.to_string())?;
    let sample = super::cases::sample()?;
    for spoil in ["", "not json hunter2", "{\"key\":\"hunter2\"}"] {
        let path = folder.path().join(format!("copy{}.sqlite3", spoil.len()));
        write(&path, &sample, spoil)?;
        let said = match judge_copy(&path) {
            Ok(said) | Err(said) => said,
        };
        assert!(!said.contains(SECRET), "{said}");
        assert_eq!(spoil.is_empty(), said.contains("sessions,"), "{said}");
    }
    let open = folder.path().join("copy0.sqlite3");
    std::fs::write(folder.path().join("copy0.sqlite3-wal"), "").map_err(|why| why.to_string())?;
    assert!(judge_copy(&open).is_err_and(|why| why.contains("finished copy")));
    Ok(())
}

fn write(path: &Path, org: &Org, spoil: &str) -> Result<(), String> {
    let failed = |why: rusqlite::Error| why.to_string();
    let store = Connection::open(path).map_err(failed)?;
    let tables = "CREATE TABLE meta (k TEXT, v BLOB); CREATE TABLE sessions (record TEXT);
        CREATE TABLE resources (record TEXT); CREATE TABLE arrangements (record TEXT);";
    store.execute_batch(tables).map_err(failed)?;
    let authority = org.authority();
    for (name, key) in [
        ("authority", authority.id.as_bytes()),
        ("inbox_session", authority.inbox_session.as_bytes()),
    ] {
        let sql = "INSERT INTO meta VALUES (?1, ?2)";
        store
            .execute(sql, rusqlite::params![name, key.as_slice()])
            .map_err(failed)?;
    }
    let mut all: Vec<(&str, String)> = Vec::new();
    for row in org.sessions() {
        all.push(("sessions", text(row)?));
    }
    for row in org.resources() {
        let mut row = row.clone();
        row.name = Some(SECRET.to_owned());
        all.push(("resources", text(&row)?));
    }
    for row in org.arrangements() {
        all.push(("arrangements", text(row)?));
    }
    if !spoil.is_empty() {
        all.push(("resources", spoil.to_owned()));
    }
    for (table, record) in all {
        let sql = format!("INSERT INTO {table} VALUES (?1)");
        store.execute(&sql, [record]).map_err(failed)?;
    }
    Ok(())
}

/// A record of any kind as it is stored.
fn text<T: serde::Serialize>(row: &T) -> Result<String, String> {
    serde_json::to_string(row).map_err(|why| why.to_string())
}
