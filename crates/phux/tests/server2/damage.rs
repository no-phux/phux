//! A store that can't be used any more, and the ways back.

use std::path::{Path, PathBuf};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tempfile::TempDir;

use crate::cli::{Said, phux_at};
use crate::server::{runs, until};

/// A person's phux, which starts its own server.
struct Person(TempDir);

impl Person {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn says(&self, args: &[&str]) -> Said {
        phux_at(self.0.path(), &self.0.path().join("phux2.sock"), args)
    }

    #[track_caller]
    fn does(&self, args: &[&str]) -> String {
        let said = self.says(args);
        assert_eq!(said.code, Some(0), "{args:?}: {said:?}");
        said.out
    }

    /// The server is gone at once, as when the power goes.
    fn dies(&self) {
        let pid = self.says(&["status", "--json"]).json()["pid"].clone();
        let pid = u32::try_from(pid.as_u64().unwrap()).unwrap();
        assert!(pid > 1);
        kill(Pid::from_raw(pid.cast_signed()), Signal::SIGKILL).unwrap();
        until("its end", || (!runs(pid)).then_some(()));
    }

    fn sessions(&self) -> Vec<String> {
        let host = self.says(&["ls", "--json"]).json();
        let sessions = host["sessions"].as_array().unwrap().iter();
        sessions
            .map(|session| session["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The folder of the server's store.
    fn dir(&self) -> PathBuf {
        let state = std::fs::read_dir(self.0.path().join(".local/state")).unwrap();
        // A build of a checkout has a state of its own, with another name.
        let two = state
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|end| end == "two"));
        let mut found = std::fs::read_dir(two.unwrap().join("sockets")).unwrap();
        found.next().unwrap().unwrap().path()
    }

    fn backup(&self) -> PathBuf {
        let backups = self.dir().join("backups/v2.sqlite3");
        until("a backup", || {
            let mut found = std::fs::read_dir(&backups).ok()?.flatten();
            let copy =
                found.find(|file| file.path().extension().is_some_and(|end| end == "sqlite3"));
            Some(copy?.path())
        })
    }

    /// Cut the store's main file short. What it did last is beside it, in the
    /// file that belongs to it.
    fn cut(&self) {
        let store = self.dir().join("v2.sqlite3");
        assert!(self.dir().join("v2.sqlite3-wal").metadata().unwrap().len() > 0);
        let store = std::fs::File::options().write(true).open(store).unwrap();
        let size = store.metadata().unwrap().len();
        store.set_len(size * 3 / 5).unwrap();
    }

    fn replaced(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.dir()).unwrap().flatten();
        let names = files.map(|file| file.file_name().into_string().unwrap());
        names.filter(|name| name.contains(".replaced-")).collect()
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        self.says(&["server", "stop", "--yes"]);
    }
}

/// Start, die, start: a server that comes back copies what it finds.
fn damaged() -> Person {
    let person = Person::new();
    person.does(&["new", "--json", "-s", "early"]);
    person.dies();
    person.does(&["new", "--json", "-s", "again"]);
    person.backup();
    person.does(&["new", "--json", "-s", "late"]);
    assert!(person.sessions().contains(&"late".to_owned()));
    let running = person.says(&["server", "restore", "--yes"]);
    assert!(running.err.contains("held by another"), "{running:?}");
    person.dies();
    person.cut();

    let refused = person.says(&["new", "--json", "-s", "more"]);
    assert_ne!(refused.code, Some(0));
    let restore = format!("phux server restore --socket {}", person.0.path().display());
    for part in ["is damaged", &restore, "--empty` begins with no sessions"] {
        assert!(refused.err.contains(part), "{part}: {}", refused.err);
    }
    assert_eq!(person.replaced(), Vec::<String>::new());
    person
}

/// The kernel may let a dead server's lock go after its address.
#[test]
fn a_server_starts_beside_the_lock_of_one_that_is_dying() {
    let person = Person::new();
    person.does(&["new", "--json", "-s", "early"]);
    person.dies();
    let lock = std::fs::File::open(person.0.path().join("phux2.sock.lock")).unwrap();
    until("the lock", || lock.try_lock().ok());
    // Its input is the lock, which goes when it ends. Nothing else keeps it.
    let holds = std::process::Command::new("sleep")
        .arg("0.3")
        .stdin(lock)
        .spawn();
    person.does(&["new", "--json", "-s", "more"]);
    holds.unwrap().wait().unwrap();
    assert!(person.sessions().contains(&"more".to_owned()));
}

/// A server that is dying may still accept, and then hangs up.
#[test]
fn a_server_starts_after_one_that_hangs_up() {
    let person = Person::new();
    let socket = person.0.path().join("phux2.sock");
    let dying = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let ends = std::thread::spawn(move || dying.incoming().take(4).for_each(drop));
    person.does(&["new", "--json", "-s", "more"]);
    ends.join().unwrap();
    assert!(person.sessions().contains(&"more".to_owned()));
}

/// An app connects next, and has to find a server that stays.
#[test]
fn ensure_does_not_count_one_that_hangs_up() {
    let person = Person::new();
    let socket = person.0.path().join("phux2.sock");
    let dying = std::os::unix::net::UnixListener::bind(socket).unwrap();
    let ends = std::thread::spawn(move || dying.incoming().take(4).for_each(drop));
    let said = person.does(&["server", "--ensure", "--no-seed", "--json"]);
    ends.join().unwrap();
    assert!(said.contains("daemon_started"), "{said}");
    person.sessions();
}

fn has(files: &[String], end: &str) -> bool {
    files
        .iter()
        .any(|name| Path::new(name).to_str().unwrap().ends_with(end))
}

#[test]
fn a_backup_takes_the_place_of_a_damaged_store() {
    let person = damaged();
    // Nobody is there to ask.
    assert_ne!(person.says(&["server", "restore"]).code, Some(0));
    assert_eq!(person.replaced(), Vec::<String>::new());

    let said = person.does(&["server", "restore", "--yes"]);
    assert!(said.contains("the sessions are back as of"), "{said}");
    let kept = person.replaced();
    assert!(has(&kept, "-wal"), "{kept:?}");
    person.does(&["new", "--json", "-s", "more"]);
    let sessions = person.sessions();
    assert!(sessions.contains(&"early".to_owned()), "{sessions:?}");
    // It stands in the damaged store's write-ahead file alone.
    assert!(!sessions.contains(&"late".to_owned()), "{sessions:?}");
}

#[test]
fn a_server_begins_anew_beside_a_damaged_store() {
    let person = damaged();
    let said = person.does(&["server", "restore", "--empty", "--yes"]);
    assert!(said.contains("begins with no sessions"), "{said}");
    assert!(has(&person.replaced(), "-wal"));
    person.does(&["new", "--json", "-s", "more"]);
    let sessions = person.sessions();
    assert!(sessions.contains(&"more".to_owned()), "{sessions:?}");
    assert!(!sessions.contains(&"early".to_owned()), "{sessions:?}");

    // And back to the old one after all.
    let old = person.backup();
    assert_eq!(person.says(&["server", "stop", "--yes"]).code, Some(0));
    let newest = person.says(&["server", "restore", "--yes"]);
    assert!(newest.err.contains("another host"), "{newest:?}");
    let old = old.to_str().unwrap();
    person.does(&["server", "restore", "--yes", "--from", old]);
    person.does(&["new", "--json", "-s", "again too"]);
    let sessions = person.sessions();
    assert!(sessions.contains(&"early".to_owned()), "{sessions:?}");
}
