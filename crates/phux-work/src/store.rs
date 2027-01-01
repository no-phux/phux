//! The SQLite store: one writer.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, Transaction, params};
use serde::Serialize;

use crate::error::Error;
use crate::id::OperationId;
use crate::lock::{self, FileLock};
use crate::schema;

mod claims;
mod mail;

/// Tables of mail and claims. Additive: they do not change `user_version`, so
/// a binary that predates them still opens the store and ignores them.
pub(crate) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS mail (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    thread TEXT NOT NULL,
    sender TEXT NOT NULL,
    sender_key TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS mail_thread ON mail (thread);
CREATE TABLE IF NOT EXISTS mail_delivery (
    mail_id BLOB NOT NULL REFERENCES mail(id),
    recipient TEXT NOT NULL,
    recipient_key TEXT NOT NULL,
    read_at TEXT,
    acked_at TEXT,
    PRIMARY KEY (mail_id, recipient_key)
);
CREATE INDEX IF NOT EXISTS mail_delivery_recipient ON mail_delivery (recipient_key, read_at);
CREATE TABLE IF NOT EXISTS mail_injected (
    mail_id BLOB NOT NULL,
    recipient_key TEXT NOT NULL,
    injected_at TEXT NOT NULL,
    PRIMARY KEY (mail_id, recipient_key),
    FOREIGN KEY (mail_id, recipient_key) REFERENCES mail_delivery (mail_id, recipient_key)
);
CREATE TABLE IF NOT EXISTS mail_lease (
    mail_id BLOB NOT NULL,
    recipient_key TEXT NOT NULL,
    receipt BLOB NOT NULL CHECK (length(receipt) = 16),
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (mail_id, recipient_key),
    FOREIGN KEY (mail_id, recipient_key) REFERENCES mail_delivery (mail_id, recipient_key)
);
CREATE INDEX IF NOT EXISTS mail_lease_receipt ON mail_lease (recipient_key, receipt);
CREATE TABLE IF NOT EXISTS claim (
    path TEXT NOT NULL,
    holder TEXT NOT NULL,
    holder_key TEXT NOT NULL,
    exclusive INTEGER NOT NULL CHECK (exclusive IN (0, 1)),
    fence INTEGER NOT NULL CHECK (fence >= 1),
    note TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (path, holder_key)
);
CREATE TABLE IF NOT EXISTS claim_fence (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    next INTEGER NOT NULL CHECK (next >= 1)
);
";

/// Open SQLite store. The lock is held until drop.
///
/// The keeper ([`crate::run_keeper`]) is the only process that opens a host's
/// store; everything else goes through [`crate::Client`].
#[derive(Debug)]
pub struct Store {
    pub(crate) conn: Connection,
    /// `None` when the caller already holds the lock, as the keeper does.
    _lock: Option<FileLock>,
}

impl Store {
    /// Open `path`, creating the schema when the file is new.
    ///
    /// Blocks while another process holds the writer lock.
    ///
    /// # Errors
    ///
    /// [`Error::UnsupportedSchema`] when `user_version` is newer than this
    /// binary, and [`Error::Io`] or [`Error::Sqlite`] when the file cannot be opened.
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::open_locking(path, true)
    }

    /// Like [`Store::open`], but returns [`Error::Busy`] immediately when
    /// another writer holds the lock.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when the lock is held, plus the errors of [`Store::open`].
    pub fn try_open(path: &Path) -> Result<Self, Error> {
        Self::open_locking(path, false)
    }

    #[cfg(test)]
    pub(crate) fn user_version(&self) -> Result<i64, Error> {
        schema::user_version(&self.conn)
    }

    #[cfg(test)]
    pub(crate) fn durability(&self) -> Result<(String, i64), Error> {
        let journal: String = self
            .conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
        let synchronous: i64 = self
            .conn
            .query_row("PRAGMA synchronous", [], |row| row.get(0))?;
        Ok((journal, synchronous))
    }

    fn open_locking(path: &Path, block: bool) -> Result<Self, Error> {
        Self::open_locking_version(path, block, schema::USER_VERSION)
    }

    fn open_locking_version(path: &Path, block: bool, supported: i64) -> Result<Self, Error> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
            lock::set_private_dir(parent)?;
        }
        let lock = lock::acquire(&lock_path(path), block)?;
        let Self { conn, .. } = Self::open_held_version(path, supported)?;
        Ok(Self {
            conn,
            _lock: Some(lock),
        })
    }

    /// Open `path` as a binary whose newest readable version is `supported`.
    #[cfg(test)]
    fn open_as(path: &Path, supported: i64) -> Result<Self, Error> {
        Self::open_locking_version(path, true, supported)
    }

    /// Open `path` while the caller holds the lock at [`lock_path`].
    pub(crate) fn open_held(path: &Path) -> Result<Self, Error> {
        Self::open_held_version(path, schema::USER_VERSION)
    }

    fn open_held_version(path: &Path, supported: i64) -> Result<Self, Error> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
            lock::set_private_dir(parent)?;
        }
        let _file = lock::create_private(path)?;
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        schema::prepare_supported(&conn, supported)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(Self { conn, _lock: None })
    }
}

pub(crate) fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_os_string();
    name.push(".lock");
    db.with_file_name(name)
}

pub(crate) fn timestamp() -> String {
    format!("{:.0}", jiff::Timestamp::now())
}

pub(crate) fn digest(kind: &str, body: &serde_json::Value) -> Result<String, Error> {
    Ok(serde_json::to_string(&serde_json::json!({
        "body": body,
        "kind": kind,
    }))?)
}

/// Claim lifecycle changes are conditioned on their acquisition fence, not
/// replayed by a client operation id. Each committed audit event gets its own id.
fn append_event(
    tx: &Transaction<'_>,
    actor: &str,
    kind: &str,
    body: &impl Serialize,
) -> Result<(), Error> {
    let operation = OperationId::generate()?;
    tx.execute(
        "INSERT INTO event (ts, actor, objective_id, operation_id, kind, json)
         VALUES (?1, ?2, NULL, ?3, ?4, ?5)",
        params![
            timestamp(),
            actor,
            operation.as_slice(),
            kind,
            serde_json::to_string(body)?
        ],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "schema_migration_tests.rs"]
mod schema_migration;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::process::Command;

    use super::Store;
    use crate::error::Error;
    use crate::{OperationId, ReadMail, SendMail};

    fn send(store: &mut Store, body: &str, operation_id: OperationId) {
        let mail = SendMail {
            thread: "tests".to_owned(),
            from: "tester".to_owned(),
            to: vec!["@7".to_owned()],
            body: body.to_owned(),
            operation_id,
        };
        store.send_mail(&mail).expect("send");
    }

    /// What was said to `@7`.
    fn said(store: &mut Store) -> Vec<String> {
        let all = ReadMail {
            reader: "@7".to_owned(),
            thread: None,
            all: true,
            mark_read: false,
            limit: 0,
        };
        let mail = store.read_mail(&all).expect("read");
        mail.into_iter().map(|mail| mail.body).collect()
    }

    #[test]
    fn schema_is_created_at_user_version_three_and_mode_0600() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("work-v1.sqlite");
        let store = Store::open(&path).expect("open");
        assert_eq!(store.user_version().expect("version"), 3);
        let (journal, synchronous) = store.durability().expect("pragmas");
        assert_eq!(journal.to_ascii_lowercase(), "wal");
        assert_eq!(synchronous, 2);
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(dir.path()), 0o700);
        let lock = {
            let mut name = path.as_os_str().to_os_string();
            name.push(".lock");
            path.with_file_name(name)
        };
        assert_eq!(mode(&lock), 0o600);
        drop(store);
        let again = Store::open(&path).expect("reopen");
        assert_eq!(again.user_version().expect("version"), 3);
    }

    #[test]
    fn an_unknown_user_version_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("work-v1.sqlite");
        {
            let conn = rusqlite::Connection::open(&path).expect("sqlite");
            conn.pragma_update(None, "user_version", 4_i64)
                .expect("version");
        }
        match Store::open(&path) {
            Err(Error::UnsupportedSchema {
                found: 4,
                supported: 3,
            }) => {}
            other => panic!("expected unsupported schema, got {other:?}"),
        }
        let conn = rusqlite::Connection::open(&path).expect("sqlite");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, 4);
    }

    #[test]
    fn a_version_1_reader_refuses_a_version_2_store_at_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("work-v1.sqlite");
        drop(Store::open_as(&path, 2).expect("open v2"));
        match Store::open_as(&path, 1) {
            Err(Error::UnsupportedSchema {
                found: 2,
                supported: 1,
            }) => {}
            other => panic!("a version-1 reader should refuse at open, got {other:?}"),
        }
        let again = Store::open(&path).expect("current binary still opens");
        assert_eq!(again.user_version().expect("version"), 3);
    }

    #[test]
    fn concurrent_writers_lose_no_mail() {
        if std::env::var_os("PHUX_WORK_TEST_CHILD").is_some() {
            let path = std::env::var("PHUX_WORK_TEST_PATH").expect("path");
            let title = std::env::var("PHUX_WORK_TEST_TITLE").expect("title");
            let operation = std::env::var("PHUX_WORK_TEST_OP").expect("op");
            let mut store = Store::open(Path::new(&path)).expect("child open");
            send(
                &mut store,
                &title,
                OperationId::parse(&operation).expect("op"),
            );
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("work-v1.sqlite");
        let mut children = Vec::new();
        for index in 0..4 {
            let operation = format!("{:032x}", index + 1);
            children.push(spawn_self(
                &[
                    ("PHUX_WORK_TEST_CHILD", "1"),
                    ("PHUX_WORK_TEST_TITLE", &format!("task-{index}")),
                    ("PHUX_WORK_TEST_OP", &operation),
                ],
                &path,
            ));
        }
        for child in children {
            let output = child.wait_with_output().expect("wait");
            assert!(
                output.status.success(),
                "child failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let mut store = Store::open(&path).expect("open");
        let said = said(&mut store);
        assert_eq!(said.len(), 4, "{said:?}");
        let said: BTreeSet<_> = said.iter().map(String::as_str).collect();
        assert_eq!(
            said,
            ["task-0", "task-1", "task-2", "task-3"]
                .into_iter()
                .collect()
        );
    }

    #[test]
    fn a_second_writer_fails_clearly_without_losing_the_mail() {
        if std::env::var_os("PHUX_WORK_TEST_EXPECT_BUSY").is_some() {
            let path = std::env::var("PHUX_WORK_TEST_PATH").expect("path");
            match Store::try_open(Path::new(&path)) {
                Err(err @ Error::Busy) => {
                    assert_eq!(
                        err.to_string(),
                        "another process holds the work store; try again"
                    );
                    return;
                }
                other => panic!("expected a busy lock, got {other:?}"),
            }
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("work-v1.sqlite");
        let mut store = Store::open(&path).expect("open");
        let operation = OperationId::generate().expect("operation");
        send(&mut store, "kept", operation);
        let child = spawn_self(&[("PHUX_WORK_TEST_EXPECT_BUSY", "1")], &path);
        let output = child.wait_with_output().expect("wait");
        assert!(
            output.status.success(),
            "child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(said(&mut store), ["kept"]);
    }

    fn spawn_self(env: &[(&str, &str)], path: &Path) -> std::process::Child {
        let name = std::thread::current()
            .name()
            .expect("the test harness names the test thread")
            .to_owned();
        let mut command = Command::new(std::env::current_exe().expect("exe"));
        command
            .args(["--exact", &name, "--test-threads=1"])
            .env("PHUX_WORK_TEST_PATH", path);
        for (key, value) in env {
            command.env(key, value);
        }
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn")
    }

    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777
    }
}
