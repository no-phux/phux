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

/// What went wrong, in words for the test that asked.
pub type Failure = Box<dyn std::error::Error + Send + Sync>;
/// What was asked for, or what went wrong.
pub type Result<T> = std::result::Result<T, Failure>;

/// The program that `bun tools/main.ts old-phux` downloaded.
///
/// # Errors
///
/// When it is not there.
pub fn program() -> Result<PathBuf> {
    let pin: Value = serde_json::from_str(include_str!("../../../.config/old-phux.json"))?;
    let version = pin["version"].as_str().ok_or("the pin has no version")?;
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-gnu"
    };
    let named = std::env::var_os("XDG_CACHE_HOME").filter(|dir| !dir.is_empty());
    let cache = match named {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME").ok_or("no HOME")?).join(".cache"),
    };
    let release = format!("{version}-{}-{system}", std::env::consts::ARCH);
    let program = cache.join("phux/old").join(release).join("phux");
    if !program.exists() {
        let program = program.display();
        return Err(format!("no {program}; run `bun tools/main.ts old-phux` once").into());
    }
    Ok(program)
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
        self.config.push_str(toml);
        self.config.push('\n');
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
    /// # Errors
    ///
    /// When it ends before it serves.
    pub fn start(self) -> Result<OldServer> {
        self.start_in(TempDir::new()?)
    }

    /// Starts it in `tmp`, which may hold what an earlier one left.
    ///
    /// # Errors
    ///
    /// When it ends before it serves.
    pub fn start_in(self, tmp: TempDir) -> Result<OldServer> {
        let home = tmp.path().join("home");
        let folders = [tmp.path().join("run"), home.join(".config/phux")];
        for folder in &folders {
            std::fs::create_dir_all(folder)?;
        }
        // The server refuses a socket where others could swap it, and a test
        // may have made this directory with any umask.
        for private in [tmp.path(), &folders[0]] {
            std::fs::set_permissions(private, std::fs::Permissions::from_mode(0o700))?;
        }
        let seed = tmp.path().join("seed");
        std::fs::write(
            &seed,
            format!("#!/bin/sh\nexec {}\n", shell_words(&self.seed)),
        )?;
        std::fs::set_permissions(&seed, std::fs::Permissions::from_mode(0o700))?;
        let mut config = format!(
            "[defaults]\nshell = \"{}\"\n{}",
            seed.display(),
            self.config
        );
        if self.websocket.is_some() {
            config.push_str("[policy]\nmode = \"paired\"\n");
        }
        std::fs::write(folders[1].join("config.toml"), config)?;

        let mut server = OldServer {
            socket: tmp.path().join("old.sock"),
            dir: tmp.path().to_owned(),
            tmp: Some(tmp),
            child: None,
        };
        let mut command = server.command(&["server", "--session", &self.session])?;
        if let Some(addr) = self.websocket {
            command.args(["--quic", "127.0.0.1:0", "--listen", &addr.to_string()]);
        }
        let mut child = command.stderr(Stdio::piped()).spawn()?;
        let stderr = child.stderr.take();
        server.child = Some(child);
        let mut said = BufReader::new(stderr.ok_or("it has no stderr")?).lines();
        loop {
            let line = said.next().ok_or("the old phux ended before it served")??;
            log(&line);
            if line.contains("server listening on") {
                break;
            }
        }
        // It must never wait for somebody to read what it says.
        std::thread::spawn(move || {
            said.map_while(std::result::Result::ok)
                .for_each(|line| log(&line));
        });
        Ok(server)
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
    dir: PathBuf,
    /// Taken only by [`Self::stop_for_restart`].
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
    ///
    /// # Errors
    ///
    /// When it ends before it serves.
    pub fn start() -> Result<Self> {
        Self::setup().start()
    }

    /// The directory that holds all it has.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Its process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// Nothing of the caller's own phux gets through: not its variables, and
    /// not its folders.
    fn command(&self, args: &[&str]) -> Result<Command> {
        let home = self.dir().join("home");
        let mut command = Command::new(program()?);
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
        Ok(command)
    }

    /// What its own command `phux ARGS` prints.
    ///
    /// # Errors
    ///
    /// When it fails.
    pub fn phux(&self, args: &[&str]) -> Result<String> {
        let mut command = self.command(args)?;
        let command = command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let ran = command.output()?;
        if !ran.status.success() {
            let said = String::from_utf8_lossy(&ran.stderr);
            return Err(format!("phux {args:?} failed: {said}").into());
        }
        Ok(String::from_utf8(ran.stdout)?)
    }

    /// Pairs one device with a server that listens.
    ///
    /// # Errors
    ///
    /// When it does not.
    pub fn pair(&self) -> Result<Pairing> {
        let said: Value = serde_json::from_str(&self.phux(&["pair", "--json", "--enroll"])?)?;
        let text = |field: &str| {
            let value = said[field].as_str().map(str::to_owned);
            value.ok_or_else(|| format!("`phux pair` says no {field}"))
        };
        Ok(Pairing {
            quic: text("quic_addr")?.parse()?,
            websocket: text("ws_addr")?.parse()?,
            leaf: text("cert_fingerprint")?,
            authority: text("ca_fingerprint")?,
            ticket: text("enrollment_ticket")?,
            token: text("token")?,
        })
    }

    /// Enrolls a device that may do what `scopes` say, such as `observe@global`.
    ///
    /// # Errors
    ///
    /// When it refuses the scopes.
    pub fn device(&self, scopes: &[&str]) -> Result<Device> {
        let folder = tempfile::Builder::new()
            .prefix("device-")
            .tempdir_in(self.dir())?
            .keep();
        let [request, certificate, private_key] =
            ["request.pem", "certificate.pem", "key.pem"].map(|name| folder.join(name));
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)?;
        let asked = rcgen::CertificateParams::new(Vec::<String>::new())?.serialize_request(&key)?;
        std::fs::write(&request, asked.pem()?)?;
        std::fs::write(&private_key, key.serialize_pem())?;
        std::fs::set_permissions(&private_key, std::fs::Permissions::from_mode(0o600))?;
        let named = |path: &Path| {
            let path = path.to_str().map(str::to_owned);
            path.ok_or("a folder whose name is no text")
        };
        let (request, wanted) = (named(&request)?, named(&certificate)?);
        let mut args = vec!["workload", "add-key"];
        args.extend(["--file", &request, "--cert-out", &wanted]);
        for scope in scopes {
            args.extend(["--scope", scope]);
        }
        self.phux(&args)?;
        Ok(Device {
            certificate,
            private_key,
        })
    }

    /// Takes back every device it enrolled.
    ///
    /// # Errors
    ///
    /// When it fails.
    pub fn revoke_devices(&self) -> Result<()> {
        let list: Value = serde_json::from_str(&self.phux(&["workload", "--json", "list"])?)?;
        let devices = list["credentials"]
            .as_array()
            .ok_or("it lists no devices")?;
        for device in devices {
            let id = device["credential_id"]
                .as_str()
                .ok_or("a device has no id")?;
            self.phux(&["workload", "revoke", id])?;
        }
        Ok(())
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
    /// # Errors
    ///
    /// When it does not end well.
    pub async fn stop(self) -> Result<()> {
        self.stop_for_restart().await.map(drop)
    }

    /// Stops it, and keeps its directory for [`Setup::start_in`].
    ///
    /// # Errors
    ///
    /// When it does not end well.
    pub async fn stop_for_restart(mut self) -> Result<TempDir> {
        self.end();
        let mut child = self.child.take().ok_or("it has ended")?;
        // The test's own programs and clients go on meanwhile.
        let ended = tokio::task::spawn_blocking(move || child.wait());
        let ended = ended.await??;
        if !ended.success() {
            return Err(format!("the old phux ended with {ended}").into());
        }
        if self.socket.exists() {
            return Err("it left its socket".into());
        }
        self.tmp.take().ok_or_else(|| "it has no directory".into())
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
