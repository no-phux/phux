//! One-shot coordinator startup with real, isolated sockets and daemon cleanup.

use crate::common;

use std::io::Read as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Fixture {
    server: common::AutoSpawnedServer,
    socket: PathBuf,
    dir: tempfile::TempDir,
}

/// The `--ensure` deadline the two blocked-startup cases below run under, and
/// the `{Duration:?}` rendering the error carries at that value. One constant
/// so the two can never disagree.
///
/// Opt-in per test, NOT set on every `Fixture::command()`: the rest of this
/// file needs a real coordinator to actually come up, and 1s is not enough for
/// that. Applying it globally failed `cancellation_cleans_up_descendants_...`
/// for exactly that reason.
const ENSURE_TIMEOUT_SECS: &str = "1";
const ENSURE_TIMEOUT_RENDERED: &str = "within 1s";

/// Hang guard for fixture events that wait on a spawned helper: `helper.pid`
/// appearing, ensure exiting after cancel or the shipped deadline, a
/// cancelled descendant being reaped.
///
/// The idle path is milliseconds. A starved host has been observed past 5s
/// while the same 17 tests pass alone. Matches `bounded_output`:
/// the assertions are cleanup and reap, not speed, so the ceiling only
/// elapses if the helper never starts or ensure never exits. The helper
/// fixtures keep the shipped 10s `--ensure` ceiling — a 3s override raced
/// spawn under load, so the helper never wrote `helper.pid` before the
/// watchdog fired.
const HANG_GUARD: Duration = Duration::from_secs(15);

/// What a server says in its log when it is there.
const STARTED: &str = "phux: info: server: phux 2.0";

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("isolated environment");
        let socket = dir.path().join("phux-ensure/phux2.sock");
        std::fs::create_dir_all(socket.parent().expect("socket parent")).expect("runtime dir");
        std::fs::create_dir_all(dir.path().join("phux")).expect("config dir");
        Self {
            server: common::AutoSpawnedServer::new(crate::runner::phux_bin(), socket.clone()),
            socket,
            dir,
        }
    }

    fn command(&self) -> Command {
        let mut cmd = common::phux_cmd(crate::runner::phux_bin());
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("XDG_CONFIG_HOME", self.dir.path())
            .env("XDG_CONFIG_DIRS", self.dir.path())
            .env("XDG_STATE_HOME", self.dir.path())
            .env("XDG_RUNTIME_DIR", self.dir.path())
            .env("PHUX_PROFILE", "ensure")
            .env(common::NO_UPDATE_CHECK_ENV, common::NO_UPDATE_CHECK_VALUE)
            .env("PHUX_NO_AUTO_LISTEN", "1")
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .env("RUST_LOG", "off")
            .env(phux::AUTO_SPAWN_IDLE_ENV, "30")
            .current_dir(self.dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn config(&self, body: &str) {
        std::fs::write(self.dir.path().join("phux/config.toml"), body).expect("config");
    }

    /// `phux server --ensure` under the shortened deadline, for the cases
    /// that block startup on purpose and assert the bound fires.
    fn ensure_blocked(&self) -> Output {
        bounded_output(
            self.command()
                .env(phux::ENSURE_TIMEOUT_ENV, ENSURE_TIMEOUT_SECS)
                .args(["server", "--ensure"]),
        )
    }

    fn ensure(&mut self) -> Output {
        let output = bounded_output(self.command().args(["server", "--ensure"]));
        if output.status.success() {
            self.server.capture_pid();
        }
        output
    }

    fn ensure_json(&mut self) -> (Output, serde_json::Value) {
        let output = bounded_output(self.command().args(["server", "--ensure", "--json"]));
        if output.status.success() {
            self.server.capture_pid();
        }
        let document = serde_json::from_slice(&output.stdout).expect("ensure document");
        (output, document)
    }

    fn status(&self) -> serde_json::Value {
        let output = bounded_output(self.command().args(["status", "--json"]));
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).expect("status document")
    }

    /// The names of the sessions with something in them. The server has one
    /// more from the start, for what comes without a session.
    fn sessions(&self) -> Vec<String> {
        let status = self.status();
        let rows = status["sessions"].as_array().expect("sessions");
        let used = rows.iter().filter(|row| row["blocks"] != 0);
        used.map(|row| row["name"].as_str().expect("a name").to_owned())
            .collect()
    }

    fn assert_cleaned_up(&self) {
        self.server.cleanup().expect("stop isolated daemon");
        assert!(!self.socket.exists(), "daemon socket must be removed");
    }
}

fn bounded_output(cmd: &mut Command) -> Output {
    let child = cmd.spawn().expect("spawn CLI with no terminal");
    let mut guard = common::ServerProcess::from_child(child, PathBuf::new());
    assert!(guard.wait_for_exit(Duration::from_secs(15)).is_some());
    let child = guard.child_mut();
    let status = child.try_wait().expect("wait").expect("exited");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_end(&mut stdout)
        .expect("read stdout");
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_end(&mut stderr)
        .expect("read stderr");
    Output {
        status,
        stdout,
        stderr,
    }
}

fn assert_success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
    assert!(
        output.stdout.is_empty(),
        "no TUI or stdout payload: {output:?}"
    );
    assert!(!output.stderr.contains(&0x1b), "no terminal escapes");
}

#[test]
fn cold_profile_start_obeys_seed_policy_and_reuses_the_same_coordinator() {
    let mut fixture = Fixture::new();
    fixture.config("[defaults]\nsession-name-template = 'bootstrap-seed'\nspawn-on-attach = 'printf seeded > seed-marker; exec /bin/sh'\n");
    assert_success(&fixture.ensure());
    UnixStream::connect(&fixture.socket).expect("accepting immediately after ensure exits");
    let first = fixture.status();
    assert_eq!(fixture.sessions(), ["bootstrap-seed"]);
    let deadline = Instant::now() + Duration::from_secs(3);
    while !fixture.dir.path().join("seed-marker").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_success(&fixture.ensure());
    let second = fixture.status();
    assert_eq!(first["pid"], second["pid"]);
    assert_eq!(fixture.sessions().len(), 1);
    fixture.assert_cleaned_up();
}

#[test]
fn the_seed_pane_starts_in_the_launching_directory() {
    let mut fixture = Fixture::new();
    let project = fixture.dir.path().join("work/myapp");
    std::fs::create_dir_all(&project).expect("project dir");
    let marker = fixture.dir.path().join("seed-cwd");
    fixture.config(&format!(
        "[defaults]\nspawn-on-attach = 'pwd -P > {}; exec /bin/sh'\n",
        marker.display()
    ));
    let output = bounded_output(
        fixture
            .command()
            .current_dir(&project)
            .args(["server", "--ensure"]),
    );
    assert_success(&output);
    fixture.server.capture_pid();
    let deadline = Instant::now() + Duration::from_secs(5);
    let seen = loop {
        if let Ok(seen) = std::fs::read_to_string(&marker)
            && !seen.is_empty()
        {
            break seen;
        }
        assert!(Instant::now() < deadline, "the seed command never ran");
        std::thread::sleep(Duration::from_millis(25));
    };
    assert_eq!(
        std::path::Path::new(seen.trim()),
        project.canonicalize().expect("canonical project"),
    );
    fixture.assert_cleaned_up();
}

#[test]
fn json_contract_reports_cold_owner_then_exact_socket_reuse() {
    let mut fixture = Fixture::new();
    let (cold, cold_doc) = fixture.ensure_json();
    assert!(cold.status.success(), "{cold:?}");
    assert!(cold.stderr.is_empty(), "{cold:?}");
    assert_eq!(cold_doc["schema_version"], 1);
    assert_eq!(cold_doc["running"], true);
    assert_eq!(cold_doc["socket"], fixture.socket.display().to_string());
    assert_eq!(cold_doc["disposition"], "daemon_started");
    assert!(cold_doc["cli_version"].is_string());
    assert!(cold_doc["server_log"].is_string());

    let (warm, warm_doc) = fixture.ensure_json();
    assert!(warm.status.success(), "{warm:?}");
    assert!(warm.stderr.is_empty(), "{warm:?}");
    assert_eq!(warm_doc["socket"], cold_doc["socket"]);
    assert_eq!(warm_doc["disposition"], "reused");
    assert_eq!(fixture.sessions().len(), 1);
    fixture.assert_cleaned_up();
}

#[test]
fn stale_socket_is_recovered_and_explicit_socket_overrides_environment() {
    let mut fixture = Fixture::new();
    drop(UnixListener::bind(&fixture.socket).expect("stale socket"));
    // Closing a UDS listener can briefly leave a connectable backlog on macOS.
    let deadline = Instant::now() + Duration::from_secs(3);
    while UnixStream::connect(&fixture.socket).is_ok() {
        assert!(Instant::now() < deadline, "fixture must stop accepting");
        std::thread::sleep(Duration::from_millis(25));
    }
    let other = fixture.dir.path().join("unused.sock");
    let output = bounded_output(
        fixture
            .command()
            .env("PHUX_SOCKET", &other)
            .arg("--socket")
            .arg(&fixture.socket)
            .args(["server", "--ensure"]),
    );
    fixture.server.capture_pid();
    assert_success(&output);
    UnixStream::connect(&fixture.socket).expect("recovered listener");
    assert!(!other.exists());
    fixture.assert_cleaned_up();
}

#[test]
fn server_log_from_an_auto_spawned_server_has_no_ansi_escapes() {
    let mut fixture = Fixture::new();
    let output = bounded_output(
        fixture
            .command()
            .env("RUST_LOG", "phux=info")
            .args(["server", "--ensure"]),
    );
    assert_success(&output);
    fixture.server.capture_pid();
    let log = std::fs::read_to_string(fixture.dir.path().join("phux-ensure/server.log"))
        .expect("server log");
    assert!(log.contains("phux server started"), "{log}");
    assert!(
        !log.contains('\u{1b}'),
        "ANSI escapes in the log file:\n{log}"
    );
    fixture.assert_cleaned_up();
}

/// A 1.x server beside it says there which version it is.
#[test]
fn what_another_server_wrote_of_its_start_is_not_taken_for_this_one() {
    let mut fixture = Fixture::new();
    let state = fixture.dir.path().join("phux-ensure");
    let history = state.join("server-starts.log");
    let theirs = "1 1 0.0.1\n";
    std::fs::write(&history, theirs).expect("history of a 1.x server");
    assert_success(&fixture.ensure());
    let first = fixture.status();
    let written = std::fs::read_to_string(&history).expect("history");
    assert_eq!(written, theirs);
    // This one looks whether the server is older.
    let output = bounded_output(fixture.command().args(["new", "--empty"]));
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("upgrad"),
        "{output:?}"
    );
    assert_eq!(fixture.status()["pid"], first["pid"]);
    let log = std::fs::read_to_string(state.join("server.log")).expect("log");
    assert_eq!(log.matches(STARTED).count(), 1);
    fixture.assert_cleaned_up();
}

#[test]
fn socket_environment_selects_the_coordinator_without_a_flag() {
    let mut fixture = Fixture::new();
    let profile_socket = fixture.socket.clone();
    fixture.socket = fixture.dir.path().join("environment/phux2.sock");
    std::fs::create_dir(fixture.dir.path().join("environment")).expect("socket directory");
    fixture.server =
        common::AutoSpawnedServer::new(crate::runner::phux_bin(), fixture.socket.clone());
    let output = bounded_output(
        fixture
            .command()
            .env("PHUX_SOCKET", &fixture.socket)
            .args(["server", "--ensure"]),
    );
    fixture.server.capture_pid();
    assert_success(&output);
    UnixStream::connect(&fixture.socket).expect("environment-selected coordinator");
    assert!(!profile_socket.exists());
    fixture.assert_cleaned_up();
}

#[test]
fn impossible_socket_path_fails_before_startup() {
    let fixture = Fixture::new();
    let socket = fixture.dir.path().join("x".repeat(200));
    let output = bounded_output(
        fixture
            .command()
            .args(["server", "--ensure", "--socket"])
            .arg(&socket),
    );
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(!socket.exists());
    assert!(!fixture.socket.exists());
}

#[test]
fn unbindable_socket_fails_fast_with_the_bind_error() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new();
    let locked = fixture.dir.path().join("locked");
    std::fs::create_dir(&locked).expect("locked dir");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let socket = locked.join("phux2.sock");
    let output = bounded_output(
        fixture
            .command()
            .args(["server", "--ensure", "--socket"])
            .arg(&socket),
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Only who saw the server end says so; who waits for the socket until the
    // time is up says "did not accept".
    assert!(stderr.contains("the server didn't start: "), "{stderr}");
    assert!(stderr.contains("Permission denied"), "{stderr}");
    assert!(stderr.contains("server.log"), "{stderr}");
    assert!(!socket.exists());
    // The banner prints only once the socket is bound, so a failed bind
    // never logs "listening".
    let log = std::fs::read_to_string(fixture.dir.path().join("phux-ensure/server.log"))
        .expect("server log");
    assert!(log.contains("Permission denied"), "{log}");
    assert!(!log.contains("listening"), "{log}");
}

#[test]
fn json_new_reports_the_auto_started_servers_bind_error() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new();
    let locked = fixture.dir.path().join("locked");
    std::fs::create_dir(&locked).expect("locked dir");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let socket = locked.join("phux2.sock");
    let output = bounded_output(
        fixture
            .command()
            .args(["new", "--json", "-s", "work", "--socket"])
            .arg(&socket),
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let document: serde_json::Value =
        serde_json::from_slice(&output.stderr).expect("one JSON error document on stderr");
    assert_eq!(document["error"]["code"], "no_server", "{document}");
    let auto_start = document["error"]["auto_start_error"]
        .as_str()
        .unwrap_or_else(|| panic!("no auto_start_error: {document}"));
    assert!(
        auto_start.contains("the server didn't start: "),
        "{document}"
    );
    assert!(auto_start.contains("Permission denied"), "{document}");
    assert!(
        document["remedy"]
            .as_str()
            .is_some_and(|remedy| remedy.contains("auto_start_error")),
        "{document}"
    );
    assert!(!socket.exists());
}

#[test]
fn a_bad_config_value_is_one_plain_sentence() {
    let fixture = Fixture::new();
    std::fs::write(
        fixture.dir.path().join("phux/config.toml"),
        "[chrome]\ndim-unfocused = \"yes\"\n",
    )
    .expect("config");
    let output = bounded_output(fixture.command().args(["server", "--ensure"]));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("chrome.dim-unfocused: must be true or false, not \"yes\""),
        "{stderr}"
    );
    assert!(stderr.contains("phux config check"), "{stderr}");
    assert!(!stderr.contains("ERROR phux::"), "{stderr}");
}

#[test]
fn blocked_config_read_is_bounded_by_the_overall_deadline() -> std::io::Result<()> {
    let fixture = Fixture::new();
    let status = Command::new("mkfifo")
        .arg(fixture.dir.path().join("phux/config.toml"))
        .status()
        .expect("mkfifo");
    assert!(status.success());
    let started = Instant::now();
    let output = fixture.ensure_blocked();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(6));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(ENSURE_TIMEOUT_RENDERED), "{stderr}");
    assert!(!fixture.socket.exists());

    // Once a coordinator accepts, the same unreadable seed must not block reuse.
    let _listener = UnixListener::bind(&fixture.socket)?;
    assert_success(&fixture.ensure_blocked());
    Ok(())
}

#[test]
fn blocked_log_open_is_bounded_by_the_overall_deadline() {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut fixture = Fixture::new();
    let log = fixture.dir.path().join("log-fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&log)
            .status()
            .expect("mkfifo")
            .success()
    );
    let started = Instant::now();
    let output = bounded_output(
        fixture
            .command()
            .env("PHUX_LOG", &log)
            .env(phux::ENSURE_TIMEOUT_ENV, ENSURE_TIMEOUT_SECS)
            .args(["server", "--ensure"]),
    );
    assert!(started.elapsed() < Duration::from_secs(6));
    // One that writes its log beside all else answers in spite of it.
    if output.status.success() {
        assert!(UnixStream::connect(&fixture.socket).is_ok(), "{output:?}");
    } else {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(ENSURE_TIMEOUT_RENDERED), "{stderr}");
    }
    // A server that was started may wait for that log as well. Somebody who
    // reads it lets the server go on, and then it can be stopped.
    let reads = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&log)
        .expect("read the log");
    let connects = || UnixStream::connect(&fixture.socket).is_ok();
    if common::eventually(Duration::from_secs(2), connects) {
        fixture.server.capture_pid();
        fixture.assert_cleaned_up();
    }
    drop(reads);
}

#[test]
fn a_server_start_makes_the_state_dir_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut fixture = Fixture::new();
    let state = fixture.dir.path().join("state");
    let dir = state.join("phux-ensure");
    std::fs::create_dir_all(&dir).expect("state dir");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let output = bounded_output(
        fixture
            .command()
            .env("XDG_STATE_HOME", &state)
            .args(["server", "--ensure"]),
    );
    assert!(output.status.success(), "{output:?}");
    fixture.server.capture_pid();
    let mode = std::fs::metadata(&dir)
        .expect("state dir")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "{mode:o}");
    fixture.assert_cleaned_up();
}

mod adoption;
mod descriptors;
