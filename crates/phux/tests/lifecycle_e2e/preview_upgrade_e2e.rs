//! `phux preview-upgrade` as a person runs it: from a folder 2.0 was unpacked
//! in, beside a 1.x server that goes on working.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::common::{self, Out, ServerGuard};

const DEADLINE: Duration = Duration::from_secs(20);

/// The binary, unpacked and not installed.
fn unpacked(into: &Path) -> PathBuf {
    let phux = into.join("phux-v2.0.0/phux");
    fs::create_dir(phux.parent().expect("a folder")).expect("mkdir");
    fs::copy(crate::runner::phux_bin(), &phux).expect("unpack");
    phux
}

/// Every file under `dir`, with its bytes and the times of its last changes.
fn trace(dir: &Path) -> Vec<(PathBuf, Vec<u8>, [i64; 4])> {
    let mut found = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(path) = todo.pop() {
        let m = fs::symlink_metadata(&path).expect("stat");
        let mut bytes = Vec::new();
        if m.is_dir() {
            for entry in fs::read_dir(&path).expect("list") {
                todo.push(entry.expect("entry").path());
            }
        } else if m.is_file() {
            bytes = fs::read(&path).expect("read");
        }
        // Memory the server writes to. macOS notes the time of that later.
        let times = if path.to_string_lossy().ends_with("-shm") {
            [0; 4]
        } else {
            [m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()]
        };
        found.push((path, bytes, times));
    }
    found.sort();
    found
}

fn is_empty(dir: &Path) -> bool {
    fs::read_dir(dir).expect("list").next().is_none()
}

#[test]
#[ignore = "spins a real server; run by `just e2e`"]
fn an_uninstalled_2_0_checks_beside_a_running_1x_server_and_changes_nothing() {
    let server = ServerGuard::builder("preview").isolated_home().start();
    server.success(&["new", "--empty", "--json", "-s", "second"]);
    let download = tempfile::tempdir().expect("tempdir");
    let phux = unpacked(download.path());
    let temp = download.path().join("tmp");
    fs::create_dir(&temp).expect("mkdir");
    let look = |args: &[&str]| {
        let mut cmd = common::phux_cmd(&phux);
        cmd.envs(server.isolated_home().env())
            .env("TMPDIR", &temp)
            .arg("preview-upgrade")
            .arg("--socket")
            .arg(&server.socket)
            .args(args);
        Out::of(&mut cmd)
    };

    let home = server.isolated_home().root();
    // The server writes its log and what it says of its plugins when it likes.
    let its_own = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.contains(".log") || name == "plugin-activation.json" || name == "phux-dev"
    };
    let quiet = || {
        let mut all = trace(home);
        all.retain(|(path, ..)| !its_own(path));
        all
    };
    // It may still be busy with the session it just made.
    let settled = common::until(DEADLINE, || {
        let now = quiet();
        std::thread::sleep(Duration::from_secs(1));
        (quiet() == now).then_some(now)
    });
    let before = settled.expect("the server never rests");
    let text = look(&[]).ok();
    let json = look(&["--json"]).json();
    let after = quiet();
    let changed: Vec<_> = (before.iter().filter(|file| !after.contains(file)))
        .chain(after.iter().filter(|file| !before.contains(file)))
        .map(|(path, ..)| path)
        .collect();
    assert!(changed.is_empty(), "{changed:#?}");
    assert!(is_empty(&temp));

    assert!(
        text.contains("Your server is running and was left alone."),
        "{text}"
    );
    assert_eq!(json["schema_version"], 1);
    assert_eq!(
        (&json["server"], &json["outcome"]),
        (&"running".into(), &"clear".into())
    );
    assert!(
        json["report"]["before"]["sessions"].as_u64() >= Some(2),
        "{json}"
    );
    assert_eq!(json["report"]["before"], json["report"]["after"]);

    // It is the server it was, and can still write.
    server.success(&["new", "--empty", "--json", "-s", "third"]);
    assert_eq!(server.json(&["status", "--json"])["pid"], server.pid());
    let json = look(&["--json"]).json();
    assert!(
        json["report"]["before"]["sessions"].as_u64() >= Some(3),
        "{json}"
    );
}

/// A state directory whose store takes for ever to copy: its second file is a
/// pipe nobody writes to.
struct Stuck {
    dir: tempfile::TempDir,
}

impl Stuck {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("phux-pu-")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let stuck = Self { dir };
        for name in ["tmp", "home", "run", "state/phux-dev/org"] {
            fs::create_dir_all(stuck.dir.path().join(name)).expect("mkdir");
        }
        fs::write(stuck.store(), "no database\n").expect("write");
        let made = Command::new("mkfifo").arg(stuck.pipe()).status();
        assert!(made.expect("mkfifo").success());
        stuck
    }

    fn store(&self) -> PathBuf {
        self.dir.path().join("state/phux-dev/org/v1.sqlite3")
    }

    fn pipe(&self) -> PathBuf {
        self.store().with_extension("sqlite3-wal")
    }

    fn temp(&self) -> PathBuf {
        self.dir.path().join("tmp")
    }

    fn cmd(&self) -> Command {
        let mut cmd = common::phux_cmd(crate::runner::phux_bin());
        let at = |name| self.dir.path().join(name);
        cmd.env("HOME", at("home"))
            .env("XDG_STATE_HOME", at("state"))
            .env("XDG_CONFIG_HOME", at("home"))
            .env("XDG_RUNTIME_DIR", at("run"))
            .env("TMPDIR", self.temp())
            .args(["preview-upgrade", "--json"]);
        cmd
    }

    /// One that is in the middle of copying, and its private folder. `but`
    /// is a folder that was there before.
    fn copying(&self, but: Option<&Path>) -> (Child, PathBuf) {
        let mut cmd = self.cmd();
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = cmd.spawn().expect("run phux");
        let folder = common::until(DEADLINE, || {
            let entries = fs::read_dir(self.temp()).ok()?.flatten();
            let mut folders = entries.map(|entry| entry.path());
            folders.find(|path| {
                Some(path.as_path()) != but && path.join("files/store.sqlite3").exists()
            })
        });
        (child, folder.expect("it never began to copy"))
    }
}

#[test]
#[ignore = "runs the real binary against signals; run by `just e2e`"]
fn a_preview_that_is_ended_leaves_no_copy() {
    let stuck = Stuck::new();
    for (signal, code) in [
        (libc::SIGINT, 130),
        (libc::SIGTERM, 143),
        (libc::SIGHUP, 129),
    ] {
        let (child, folder) = stuck.copying(None);
        let mode = fs::metadata(&folder).expect("stat").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        common::signal(child.id(), signal).expect("signal");
        let out = Out::from(child.wait_with_output().expect("wait"));
        assert_eq!((out.code, &out.stdout[..]), (code, ""));
        assert!(is_empty(&stuck.temp()));
    }

    // Nothing can be done against this one, so the next run cleans up. A run
    // that still goes on keeps its own.
    let (killed, left) = stuck.copying(None);
    common::signal(killed.id(), libc::SIGKILL).expect("signal");
    let _ = killed.wait_with_output();
    assert!(left.exists());
    let (goes_on, folder) = stuck.copying(Some(&left));
    assert!(!left.exists());
    fs::remove_file(stuck.pipe()).expect("unstick");
    let refused = Out::of(&mut stuck.cmd());
    assert_eq!(refused.code, 1);
    assert_eq!(refused.json_error()["error"]["code"], "store_damaged");
    assert!(folder.exists());
    common::signal(goes_on.id(), libc::SIGINT).expect("signal");
    let _ = goes_on.wait_with_output();
    assert!(is_empty(&stuck.temp()));
}

#[test]
#[ignore = "runs the real binary; run by `just e2e`"]
fn what_can_be_said_without_a_server_is_said_without_asking_one() {
    let stuck = Stuck::new();
    fs::remove_file(stuck.pipe()).expect("unstick");
    fs::remove_file(stuck.store()).expect("remove");
    // Whoever connects is noticed, though no server has the store.
    let socket = stuck.dir.path().join("run/phux-dev/phux2.sock");
    fs::create_dir(socket.parent().expect("a folder")).expect("mkdir");
    let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind");
    listener.set_nonblocking(true).expect("nonblocking");

    let before = trace(&stuck.dir.path().join("state"));
    let refused = Out::of(&mut stuck.cmd());
    assert_eq!(refused.code, 1);
    assert_eq!(refused.json_error()["error"]["code"], "no_store");
    // Not even the mark of whose directory it is.
    assert_eq!(trace(&stuck.dir.path().join("state")), before);
    assert!(listener.accept().is_err(), "it asked a server");
    assert!(is_empty(&stuck.dir.path().join("home")));
}
