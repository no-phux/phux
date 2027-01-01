//! Shared `PHUX_*` scrub for binaries that spawn `CARGO_BIN_EXE_phux`.
//! `common/mod.rs` re-exports it, so the full server-process
//! harness scrubs too.

#![allow(
    dead_code,
    reason = "shared integration-test helpers are used per test binary"
)]
#![allow(unreachable_pub, reason = "shared by sibling integration-test crates")]
#![allow(clippy::expect_used, clippy::panic, reason = "test harness")]

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// Keys a live pane of the production server exports, kept as the named
/// floor of [`ambient_phux_keys`]: a child spawned from `CARGO_BIN_EXE_phux`
/// inherits them unless they are removed, and they override per-test XDG
/// tempdirs, including minting into the operator token store.
pub const AMBIENT_PHUX_KEYS: &[&str] = &[
    "PHUX_SOCKET",
    "PHUX_WS_ADDR",
    "PHUX_WS_SECURE",
    "PHUX_WS_TOKENS",
    "PHUX_WS_TLS_CERT",
    "PHUX_WS_TLS_KEY",
    "PHUX_QUIC_ADDR",
    "PHUX_SERVICE_MANAGED",
    "PHUX_TAILSCALE",
    "PHUX_LOG",
];

/// Non-empty value disables the TUI release check and its toast.
///
/// Any non-empty value is an opt-out (`phux update notice`). The
/// harness sets [`NO_UPDATE_CHECK_VALUE`] on every spawned `phux` so a
/// published release cannot paint over a scripted attach and consume the
/// next key.
pub const NO_UPDATE_CHECK_ENV: &str = "PHUX_NO_UPDATE_CHECK";

pub const NO_AUTO_LISTEN_ENV: &str = "PHUX_NO_AUTO_LISTEN";

pub const NO_UPDATE_CHECK_VALUE: &str = "1";

/// `PHUX_*` keys the test harness itself sets for every child (`just e2e`'s
/// auto-spawn idle backstop, and the release-check opt-out), which must
/// survive the scrub.
pub const HARNESS_PHUX_KEYS: &[&str] = &["PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE", NO_UPDATE_CHECK_ENV];

/// Whether an inherited variable is phux process state. Every `PHUX_*` key
/// but the harness's own is, so a path variable added later (workload
/// material, upload and install dirs, `PHUX_PROFILE`, `PHUX_TERMINAL_ID`) is
/// scrubbed without anyone remembering to list it.
pub fn is_ambient_phux_key(key: &OsStr) -> bool {
    key.as_encoded_bytes().starts_with(b"PHUX_")
        && !HARNESS_PHUX_KEYS.iter().any(|harness| key == *harness)
}

/// The `PHUX_*` keys present in this test process's environment, plus the
/// named floor. For spawners without `env_remove` on a `Command`
/// (`portable_pty::CommandBuilder`).
pub fn ambient_phux_keys() -> Vec<OsString> {
    let mut keys: Vec<OsString> = AMBIENT_PHUX_KEYS.iter().map(OsString::from).collect();
    for (key, _) in std::env::vars_os() {
        if is_ambient_phux_key(&key) && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// A server of a test listens where the test says and nowhere else. By itself it
/// would take fixed ports at the tailnet address of this machine, where the
/// server of whoever runs the test listens.
///
/// Set this after `env_clear`. A test of the automatic listener removes it
/// again, in words.
pub fn listen_only_where_told(cmd: &mut Command) {
    cmd.env(NO_AUTO_LISTEN_ENV, "1")
        .env_remove("PHUX_WS_ADDR")
        .env_remove("PHUX_QUIC_ADDR");
}

/// Drop inherited `PHUX_*` process state. Callers then set only the
/// isolation table they mean. `PATH` and XDG are left alone.
pub fn scrub_ambient_phux(cmd: &mut Command) {
    for key in ambient_phux_keys() {
        cmd.env_remove(key);
    }
}

/// `Command::new(bin)` with [`scrub_ambient_phux`] already applied and
/// `XDG_STATE_HOME`, `XDG_CONFIG_HOME` and `XDG_DATA_HOME` pointed at this test process's
/// [`isolated_xdg`] directories. A caller that sets one of them afterwards
/// wins; `env_clear` drops them and drops [`NO_UPDATE_CHECK_ENV`]. Call
/// [`disable_update_check`] and [`listen_only_where_told`] again after `env_clear`.
pub fn phux_cmd(bin: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(bin);
    scrub_ambient_phux(&mut cmd);
    let xdg = isolated_xdg();
    cmd.env("XDG_STATE_HOME", &xdg.state)
        .env("XDG_CONFIG_HOME", &xdg.config)
        .env("XDG_DATA_HOME", xdg.data());
    disable_update_check(&mut cmd);
    listen_only_where_told(&mut cmd);
    cmd
}

/// Turn the TUI release check and its toast off for this child.
///
/// Set this after `env_clear`. A private `XDG_STATE_HOME` is not enough: the
/// attach still looks up the latest release and a cached answer still paints.
pub fn disable_update_check(cmd: &mut Command) {
    cmd.env(NO_UPDATE_CHECK_ENV, NO_UPDATE_CHECK_VALUE);
}

/// A private `XDG_STATE_HOME` and `XDG_CONFIG_HOME` pair under the cargo
/// target's temp directory, so a test's server never opens the developer's
/// organization store or config.
#[derive(Debug, Clone)]
pub struct XdgDirs {
    pub state: PathBuf,
    pub config: PathBuf,
}

impl XdgDirs {
    /// A fresh, empty pair under the target temp directory, named by `tag`.
    ///
    /// `tempfile` picks a random root and creates it exclusively, so the
    /// copies of this module compiled into one test binary (each with its own
    /// statics) never share or delete each other's root. The root is kept:
    /// a test's server may outlive the fixture value.
    pub fn fresh(tag: &str) -> Self {
        let parent = xdg_root();
        std::fs::create_dir_all(&parent).expect("create XDG fixture parent");
        let root = tempfile::Builder::new()
            .prefix(&format!("{tag}-"))
            .tempdir_in(&parent)
            .expect("create isolated XDG root")
            .keep();
        let dirs = Self {
            state: root.join("state"),
            config: root.join("config"),
        };
        std::fs::create_dir_all(&dirs.state).expect("create isolated XDG_STATE_HOME");
        std::fs::create_dir_all(&dirs.config).expect("create isolated XDG_CONFIG_HOME");
        dirs
    }

    /// Where a server puts the plugins that come with it.
    pub fn data(&self) -> PathBuf {
        self.state.with_file_name("data")
    }

    pub fn apply(&self, cmd: &mut Command) {
        cmd.env("XDG_STATE_HOME", &self.state)
            .env("XDG_CONFIG_HOME", &self.config);
    }
}

/// The pair [`phux_cmd`] uses: one per test thread, so tests a raw
/// `cargo test` runs concurrently in one process never share a store (one
/// per process under nextest). An unnamed helper thread shares the first.
pub fn isolated_xdg() -> &'static XdgDirs {
    static DIRS: Mutex<Vec<(Option<String>, &'static XdgDirs)>> = Mutex::new(Vec::new());
    let name = std::thread::current().name().map(str::to_owned);
    let mut dirs = DIRS.lock().expect("isolated XDG table");
    let found = match &name {
        Some(_) => dirs.iter().find(|(key, _)| *key == name),
        None => dirs.first(),
    };
    if let Some((_, dirs)) = found {
        return dirs;
    }
    let fresh: &'static XdgDirs = Box::leak(Box::new(XdgDirs::fresh("proc")));
    dirs.push((name, fresh));
    fresh
}

fn xdg_root() -> PathBuf {
    option_env!("CARGO_TARGET_TMPDIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("phux-test-xdg")
}

/// A current-thread tokio runtime, for a test that blocks on a future.
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime")
}

pub fn write_executable(path: impl AsRef<Path>, body: impl AsRef<[u8]>) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = path.as_ref();
    std::fs::write(path, body).expect("write executable fixture");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .expect("make fixture executable");
}

/// Run the crate's `phux` binary with `args` under `XDG_CONFIG_HOME` and
/// return `(exit_code, stdout, stderr)`.
///
/// Four CLI suites used to copy this helper across three test binaries.
/// Suites that set extra env build on [`phux_in`] instead.
pub fn run_with_xdg(args: &[&str], xdg_config_home: &Path) -> (i32, String, String) {
    phux_in([("XDG_CONFIG_HOME", xdg_config_home)], args).into_parts()
}

/// The result of one finished `phux` invocation: the exit code (`-1` when a
/// signal ended it) and both streams as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl From<std::process::Output> for Out {
    fn from(out: std::process::Output) -> Self {
        Self {
            code: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

impl Out {
    /// Run `cmd` to completion. Unless `cmd` says otherwise, stdin is
    /// closed ([`Command::output`]'s default).
    pub fn of(cmd: &mut Command) -> Self {
        cmd.output().expect("run phux").into()
    }

    pub const fn success(&self) -> bool {
        self.code == 0
    }

    pub fn into_parts(self) -> (i32, String, String) {
        (self.code, self.stdout, self.stderr)
    }

    /// Stdout of a run that must have exited 0.
    pub fn ok(self) -> String {
        assert!(
            self.success(),
            "phux exited {}; stdout={} stderr={}",
            self.code,
            self.stdout,
            self.stderr
        );
        self.stdout
    }

    /// Stdout of a run that must have exited 0, parsed as one JSON document.
    pub fn json(&self) -> serde_json::Value {
        assert!(
            self.success(),
            "phux exited {}; stdout={} stderr={}",
            self.code,
            self.stdout,
            self.stderr
        );
        serde_json::from_str(&self.stdout).unwrap_or_else(|err| {
            panic!(
                "expected one JSON document ({err}): {}{}",
                self.stdout, self.stderr
            )
        })
    }

    /// The `--json` failure document: stdout must be empty and stderr one
    /// JSON line.
    pub fn json_error(&self) -> serde_json::Value {
        assert!(self.stdout.is_empty(), "{self:?}");
        let stderr = &self.stderr;
        serde_json::from_str(stderr.trim())
            .unwrap_or_else(|err| panic!("stderr is not one JSON line ({err}): {stderr}"))
    }

    /// Drop the heap report an `--all-features` build's dhat profiler prints
    /// to stderr on exit: a build diagnostic, not CLI output.
    pub fn without_dhat(mut self) -> Self {
        self.stderr = self
            .stderr
            .lines()
            .filter(|line| !line.starts_with("dhat: "))
            .collect::<Vec<_>>()
            .join("\n");
        self
    }
}

pub fn phux(args: &[&str]) -> Out {
    Out::of(phux_cmd(crate::runner::phux_bin()).args(args))
}

/// Invalid transfer arguments must fail before contacting the missing server.
pub fn reject_before_connect(command: &str, args: &[&str], options: &[&str]) -> Out {
    let socket = format!("/nonexistent/{command}-test/phux2.sock");
    let out = Out::of(
        phux_cmd(crate::runner::phux_bin())
            .args(["--socket", &socket, command])
            .args(args)
            .args(options),
    );
    assert!(!out.success());
    assert!(
        !out.stderr.contains("no server"),
        "connected before validation: {}",
        out.stderr
    );
    out
}

pub fn phux_in<K, V>(env: impl IntoIterator<Item = (K, V)>, args: &[&str]) -> Out
where
    K: AsRef<OsStr>,
    V: AsRef<OsStr>,
{
    Out::of(phux_cmd(crate::runner::phux_bin()).envs(env).args(args))
}

/// Poll `probe` until it yields a value, or `None` once `deadline` has passed.
pub fn until<T>(deadline: std::time::Duration, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    let start = std::time::Instant::now();
    loop {
        if let Some(value) = probe() {
            return Some(value);
        }
        if start.elapsed() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Poll `probe` until it holds; `false` once `deadline` has passed.
pub fn eventually(deadline: std::time::Duration, mut probe: impl FnMut() -> bool) -> bool {
    until(deadline, || probe().then_some(())).is_some()
}

/// Poll `read` until `want` accepts its value. Panics naming `what` and the
/// last reading once `deadline` has passed.
pub fn await_value<T: std::fmt::Debug>(
    what: &str,
    deadline: std::time::Duration,
    mut read: impl FnMut() -> T,
    want: impl Fn(&T) -> bool,
) -> T {
    let start = std::time::Instant::now();
    loop {
        let value = read();
        if want(&value) {
            return value;
        }
        assert!(
            start.elapsed() < deadline,
            "no {what} within {deadline:?}; last: {value:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The first program that `parent` runs for somebody. The edge of a server is a
/// child of it too.
pub fn child_of(parent: u32) -> Option<u32> {
    let out = Command::new("pgrep")
        .args(["-l", "-P", &parent.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.trim().split_once(' '))
        .find(|(_, name)| !name.ends_with("phux-edge"))
        .and_then(|(pid, _)| pid.parse().ok())
}
