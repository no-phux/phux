//! A released phux 1.x, for the tests of the 1.x client that the iPhone app
//! still uses. This tree has no 1.x server to run inside a test, so a test
//! starts the program that was released.
//!
//! `bun tools/main.ts old-phux` downloads it once; no test downloads anything.
//! Each server has a home, a socket and loopback ports of its own, and is
//! stopped by its process id. It serves the socket's owner in full, and
//! everybody else as [`OldServer::device`] or a ticket lets them.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test support: whatever goes wrong here fails the test that asked"
)]

use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;
use tempfile::TempDir;

mod wire;
pub use wire::*;

/// The program that `bun tools/main.ts old-phux` downloaded.
///
/// # Panics
///
/// When it is not there.
#[must_use]
pub fn program() -> PathBuf {
    let pin: Value = serde_json::from_str(include_str!("../../../.config/old-phux.json")).unwrap();
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-gnu"
    };
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|dir| !dir.is_empty())
        .map_or_else(
            || PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(".cache"),
            PathBuf::from,
        );
    let release = format!(
        "{}-{}-{system}",
        pin["version"].as_str().unwrap(),
        std::env::consts::ARCH
    );
    let program = cache.join("phux/old").join(release).join("phux");
    assert!(
        program.exists(),
        "no {}; run `bun tools/main.ts old-phux` once",
        program.display()
    );
    program
}

/// How to start an [`OldServer`].
#[derive(Debug)]
#[must_use = "this starts nothing until `start` or `start_in`"]
pub struct Setup {
    session: String,
    seed: Vec<String>,
    config: String,
    websocket: Option<SocketAddr>,
}

impl Setup {
    /// Its first session, `main` without this.
    pub fn session(mut self, name: &str) -> Self {
        name.clone_into(&mut self.session);
        self
    }

    /// What a pane runs that names no command, the session's first one too:
    /// `/bin/cat` without this.
    pub fn seed(mut self, command: &[&str]) -> Self {
        self.seed = command.iter().map(|&word| word.to_owned()).collect();
        self
    }

    /// More of its `config.toml`: whole tables.
    pub fn config(mut self, toml: &str) -> Self {
        writeln!(self.config, "{toml}").unwrap();
        self
    }

    /// Also listens on loopback, over QUIC and as a WebSocket, for the
    /// devices it knows.
    pub fn listen(self) -> Self {
        self.listen_ws(SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    /// [`Self::listen`], with the WebSocket at `addr`.
    pub const fn listen_ws(mut self, addr: SocketAddr) -> Self {
        self.websocket = Some(addr);
        self
    }

    /// Starts it in a directory of its own.
    ///
    /// # Panics
    ///
    /// When it ends before it serves.
    #[must_use]
    pub fn start(self) -> OldServer {
        self.start_in(TempDir::new().unwrap())
    }

    /// Starts it in `tmp`, which may hold what an earlier one left.
    ///
    /// # Panics
    ///
    /// When it ends before it serves.
    #[must_use]
    pub fn start_in(self, tmp: TempDir) -> OldServer {
        let home = tmp.path().join("home");
        let folders = [tmp.path().join("run"), home.join(".config/phux")];
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
        }
        // The server refuses a socket where others could swap it, and a test
        // may have made this directory with any umask.
        for private in [tmp.path(), &folders[0]] {
            std::fs::set_permissions(private, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let seed = tmp.path().join("seed");
        std::fs::write(
            &seed,
            format!("#!/bin/sh\nexec {}\n", shell_words(&self.seed)),
        )
        .unwrap();
        std::fs::set_permissions(&seed, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut config = format!(
            "[defaults]\nshell = \"{}\"\n{}",
            seed.display(),
            self.config
        );
        if self.websocket.is_some() {
            config.push_str("[policy]\nmode = \"paired\"\n");
        }
        std::fs::write(folders[1].join("config.toml"), config).unwrap();

        let mut server = OldServer {
            socket: tmp.path().join("old.sock"),
            tmp: Some(tmp),
            child: None,
        };
        let mut command = server.command(&["server", "--session", &self.session]);
        if let Some(addr) = self.websocket {
            command.args(["--quic", "127.0.0.1:0", "--listen", &addr.to_string()]);
        }
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(child.stderr.take().unwrap()).lines();
        server.child = Some(child);
        let is_up = said.by_ref().any(|line| {
            let line = line.unwrap();
            log(&line);
            line.contains("server listening on")
        });
        assert!(is_up, "the old phux ended before it served");
        // It must never wait for somebody to read what it says.
        std::thread::spawn(move || said.map_while(Result::ok).for_each(|line| log(&line)));
        server
    }
}

/// A failing test shows its stderr. If this can't be written, nothing is lost.
fn log(line: &str) {
    let _ = writeln!(std::io::stderr(), "old phux: {line}");
}

fn shell_words(words: &[String]) -> String {
    let quoted = words
        .iter()
        .map(|word| format!("'{}'", word.replace('\'', r"'\''")));
    quoted.collect::<Vec<_>>().join(" ")
}

/// A running phux 1.x; dropping it stops it.
#[derive(Debug)]
pub struct OldServer {
    /// Where its owner connects.
    pub socket: PathBuf,
    tmp: Option<TempDir>,
    child: Option<Child>,
}

/// What a device needs to reach a listening [`OldServer`], as `phux pair` says it.
#[derive(Debug)]
pub struct Pairing {
    /// Its QUIC listener.
    pub quic: SocketAddr,
    /// Its WebSocket listener, which speaks TLS.
    pub websocket: SocketAddr,
    /// The SHA-256 fingerprint of its certificate.
    pub leaf: String,
    /// The fingerprint of the authority that issued it.
    pub authority: String,
    /// Enrolls one device.
    pub ticket: String,
    /// Lets one device in, together with its certificate.
    pub token: String,
}

/// The files of a client certificate and its key.
#[derive(Debug, Clone)]
pub struct Device {
    /// The certificate and the authority's, as PEM.
    pub certificate: PathBuf,
    /// Its private key, as PEM.
    pub private_key: PathBuf,
}

impl OldServer {
    /// A session `main` whose pane runs `/bin/cat`, on the socket only.
    pub fn setup() -> Setup {
        Setup {
            session: "main".to_owned(),
            seed: vec!["/bin/cat".to_owned()],
            config: String::new(),
            websocket: None,
        }
    }

    /// [`Self::setup`], started.
    #[must_use]
    pub fn start() -> Self {
        Self::setup().start()
    }

    /// The directory that holds all it has.
    ///
    /// # Panics
    ///
    /// Never: only [`Self::stop_for_restart`] takes it, with the server.
    #[must_use]
    pub fn dir(&self) -> &Path {
        self.tmp.as_ref().expect("a running server").path()
    }

    /// Its process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// Nothing of the caller's own phux gets through: not its variables, and
    /// not its folders.
    fn command(&self, args: &[&str]) -> Command {
        let home = self.dir().join("home");
        let mut command = Command::new(program());
        command
            .env_clear()
            .env("HOME", home)
            .env("XDG_RUNTIME_DIR", self.dir().join("run"))
            .env("PHUX_SOCKET", &self.socket)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            // Else it takes fixed ports, which are others'.
            .env("PHUX_NO_AUTO_LISTEN", "1")
            .env("PHUX_NO_UPDATE_CHECK", "1")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command
    }

    /// What its own command `phux ARGS` prints.
    ///
    /// # Panics
    ///
    /// When it fails.
    #[must_use]
    pub fn phux(&self, args: &[&str]) -> String {
        let ran = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "phux {args:?} failed: {said}");
        String::from_utf8(ran.stdout).unwrap()
    }

    /// Pairs one device with a server that listens.
    ///
    /// # Panics
    ///
    /// When it does not.
    #[must_use]
    pub fn pair(&self) -> Pairing {
        let said: Value =
            serde_json::from_str(&self.phux(&["pair", "--json", "--enroll"])).unwrap();
        let text = |field: &str| {
            let value = said[field].as_str();
            value
                .unwrap_or_else(|| panic!("`phux pair` says no {field}"))
                .to_owned()
        };
        Pairing {
            quic: text("quic_addr").parse().unwrap(),
            websocket: text("ws_addr").parse().unwrap(),
            leaf: text("cert_fingerprint"),
            authority: text("ca_fingerprint"),
            ticket: text("enrollment_ticket"),
            token: text("token"),
        }
    }

    /// Enrolls a device that may do what `scopes` say, such as `observe@global`.
    ///
    /// # Panics
    ///
    /// When it refuses the scopes.
    #[must_use]
    pub fn device(&self, scopes: &[&str]) -> Device {
        let folder = tempfile::Builder::new()
            .prefix("device-")
            .tempdir_in(self.dir())
            .unwrap()
            .keep();
        let [request, certificate, private_key] =
            ["request.pem", "certificate.pem", "key.pem"].map(|name| folder.join(name));
        let key = rcgen::KeyPair::generate().unwrap();
        let asked = rcgen::CertificateParams::new(Vec::<String>::new())
            .unwrap()
            .serialize_request(&key)
            .unwrap();
        std::fs::write(&request, asked.pem().unwrap()).unwrap();
        std::fs::write(&private_key, key.serialize_pem()).unwrap();
        std::fs::set_permissions(&private_key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut args = vec!["workload", "add-key"];
        args.extend(["--file", request.to_str().unwrap()]);
        args.extend(["--cert-out", certificate.to_str().unwrap()]);
        for scope in scopes {
            args.extend(["--scope", scope]);
        }
        let _ = self.phux(&args);
        Device {
            certificate,
            private_key,
        }
    }

    /// Takes back every device it enrolled.
    ///
    /// # Panics
    ///
    /// When it fails.
    pub fn revoke_devices(&self) {
        let list = self.phux(&["workload", "--json", "list"]);
        let list: Value = serde_json::from_str(&list).unwrap();
        for device in list["credentials"].as_array().unwrap() {
            let id = device["credential_id"].as_str().unwrap();
            let _ = self.phux(&["workload", "revoke", id]);
        }
    }

    /// Tells it to stop, and does not wait.
    pub fn end(&self) {
        if let Some(child) = &self.child {
            // It fails only for a server that has ended.
            let _ = kill_process(Pid::from_child(child), Signal::TERM);
        }
    }

    /// Stops it, with nothing of it left.
    ///
    /// # Panics
    ///
    /// When it does not end well.
    pub async fn stop(self) {
        drop(self.stop_for_restart().await);
    }

    /// Stops it, and keeps its directory for [`Setup::start_in`].
    ///
    /// # Panics
    ///
    /// When it does not end well.
    pub async fn stop_for_restart(mut self) -> TempDir {
        self.end();
        let mut child = self.child.take().unwrap();
        // The test's own programs and clients go on meanwhile.
        let ended = tokio::task::spawn_blocking(move || child.wait());
        let ended = ended.await.unwrap().unwrap();
        assert!(ended.success(), "the old phux ended with {ended}");
        assert!(!self.socket.exists(), "it left its socket");
        self.tmp.take().unwrap()
    }
}

impl Drop for OldServer {
    fn drop(&mut self) {
        self.end();
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}
