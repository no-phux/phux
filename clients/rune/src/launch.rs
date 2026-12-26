//! Command line, the installed CLI, and the server socket.
//!
//! The client starts or reuses the server through `phux server --ensure`,
//! then asks the CLI which socket that server listens on. Those calls can block for seconds, so [`resolve`] only
//! reads flags and the disk; [`Resolved::ensured`] runs on a worker.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub(crate) const USAGE: &str =
    "usage: phux-rune [--socket PATH] [--session NAME] [--phux PATH] [--phone] [CONNECT-LINK]";

/// The line that installs the CLI, for the window that can't find one.
pub(crate) const INSTALL: &str = "curl -fsSL https://phux.sh/install | sh";

/// Installs the app that speaks 2.0, as docs/blood-desktop.md has it on its channel.
pub(crate) const INSTALL_NEW_APP: &str = "curl -fsSL --retry 3 \
     https://raw.githubusercontent.com/no-phux/phux/BLOOD/scripts/install.sh \
     | sh -s -- --app --channel blood";

/// The script `INSTALL` downloads, as this build was made with.
const INSTALLER: &str = include_str!("../../../scripts/install.sh");

/// Install the CLI, and on macOS phux Server.app, the way `INSTALL` would:
/// the same verified download, `~/.local/bin`, and shell profile line.
/// Blocks for as long as the download takes.
pub(crate) fn install() -> Result<(), String> {
    run_installer(INSTALLER)
}

/// Run `script` as `sh -c` and, when it fails, say why in its last words.
fn run_installer(script: &str) -> Result<(), String> {
    let out = Command::new("/bin/sh")
        // No terminal to ask for sudo on: never the apt or dnf repository.
        .args(["-c", script, "install.sh", "--no-repo"])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not run the installer: {error}"))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let last = stderr.lines().rfind(|line| !line.trim().is_empty());
    Err(last.map_or_else(
        || format!("The installer stopped ({}).", out.status),
        |line| line.trim_start_matches("phux: error: ").trim().to_owned(),
    ))
}

#[derive(Debug, Default)]
pub(crate) struct Options {
    pub socket: Option<PathBuf>,
    pub session: Option<String>,
    pub phux: Option<PathBuf>,
    /// The phone form: a phone-sized window with a drawn keyboard.
    pub phone: bool,
    /// Links to pair from (`phux://connect?...`) or to show a pane, session,
    /// tab or folder (`desk/reveal.rs`), as a desktop entry's `%u` passes them.
    pub links: Vec<crate::machines::Secret>,
    /// `--check-applescript REPORT`: the app scripts itself, writes what
    /// it heard to REPORT, and quits (`cargo xtask qualify`). macOS only,
    /// and only against the server `--socket` names.
    pub check_applescript: Option<PathBuf>,
}

impl Options {
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| format!("{name} needs a value\n{USAGE}"))
            };
            match arg.as_str() {
                "--socket" => options.socket = Some(value("--socket")?.into()),
                "--session" => options.session = Some(value("--session")?),
                "--phux" => options.phux = Some(value("--phux")?.into()),
                "--phone" => options.phone = true,
                "--check-applescript" => {
                    options.check_applescript = Some(value("--check-applescript")?.into());
                }
                // macOS passes a process serial number to apps Finder opens.
                arg if arg.starts_with("-psn_") => {}
                "-h" | "--help" => return Err(USAGE.to_owned()),
                link if crate::connect::is_link(link) => {
                    options.links.push(crate::machines::Secret(link.to_owned()));
                }
                other => {
                    let other = phux_protocol::text::quoted(other);
                    return Err(format!("unknown argument {other}\n{USAGE}"));
                }
            }
        }
        if let Some(report) = &options.check_applescript {
            check_report(report, options.socket.is_some())?;
        }
        Ok(options)
    }
}

/// `--check-applescript`'s report: macOS, a temp server, and a new file.
fn check_report(report: &Path, socket: bool) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("--check-applescript is for macOS".to_owned());
    }
    if !socket {
        return Err("--check-applescript needs --socket: it creates sessions".to_owned());
    }
    if !report.is_absolute() || report.exists() {
        return Err("--check-applescript needs an absolute path to a new file".to_owned());
    }
    Ok(())
}

/// Where the window connects, or why it can't.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The server's socket once known, else why not.
    pub socket: Result<PathBuf, String>,
    pub session: Option<String>,
    /// The CLI, for its registry and its updater.
    pub phux: Option<PathBuf>,
    /// A flag or the environment chose the server: this run belongs to
    /// development, so it neither updates phux nor reopens a remembered
    /// machine.
    pub aimed: bool,
    /// phux is 2.0 here, and `socket` is the 1.x server that still runs
    /// beside it.
    pub leftover: bool,
    /// The socket a flag or the environment named. `socket` holds the last
    /// answer, which may be a failure; this never stops being the address.
    pinned: Option<PathBuf>,
    /// `--phux`, kept for searching again.
    named_phux: Option<PathBuf>,
    embedded: bool,
}

impl Resolved {
    /// A run with no server, for tests that only want a window's state.
    #[cfg(test)]
    pub(crate) fn offline(why: &str) -> Self {
        Self {
            socket: Err(why.to_owned()),
            session: None,
            phux: None,
            aimed: true,
            leftover: false,
            pinned: None,
            named_phux: None,
            embedded: false,
        }
    }

    /// `--socket` alone means "that server, as it is": only a CLI named
    /// beside it may start one there.
    pub const fn can_ensure(&self) -> bool {
        !self.embedded && (self.pinned.is_none() || self.named_phux.is_some())
    }

    /// Whether the window has nothing to run `phux server --ensure` with.
    pub const fn missing_cli(&self) -> bool {
        self.phux.is_none() && self.can_ensure()
    }

    /// Search for the CLI again, then start or reuse the server. Blocks.
    pub fn ensured(mut self) -> Self {
        if self.embedded {
            return self;
        }
        let phux = locate(self.named_phux.as_deref());
        self.phux = phux.as_ref().ok().cloned();
        if self.can_ensure() {
            let pinned = self.pinned.as_deref();
            let found = phux.and_then(|phux| ensure_server(&phux, pinned));
            self.leftover = matches!(found, Ok((_, true)));
            self.socket = found.map(|(socket, _)| socket);
        }
        self
    }

    /// A platform embedder supplies its remote target directly, without a
    /// local CLI, process spawning, registry discovery or self-update.
    pub fn embedded(session: Option<String>) -> Self {
        Self {
            socket: Err("Native mobile connects directly to a remote host.".into()),
            session,
            phux: None,
            aimed: true,
            leftover: false,
            pinned: None,
            named_phux: None,
            embedded: true,
        }
    }
}

/// What this launch was told, and the CLI if one is on disk. Never runs it.
pub(crate) fn resolve(options: &Options) -> Resolved {
    let session = options
        .session
        .clone()
        .or_else(|| std::env::var("PHUX_SESSION").ok().filter(|s| !s.is_empty()));
    let explicit = options
        .socket
        .clone()
        .or_else(|| std::env::var_os("PHUX_SOCKET").map(PathBuf::from));
    let phux = locate(options.phux.as_deref());
    let aimed = explicit.is_some()
        || options.phux.is_some()
        || ["PHUX_BIN", "PHUX_PROFILE"]
            .iter()
            .any(|key| std::env::var_os(key).is_some());
    let pinned = explicit.clone();
    let socket = explicit.map_or_else(
        || {
            phux.clone()
                .and_then(|_| Err("The server hasn't been asked yet.".to_owned()))
        },
        Ok,
    );
    Resolved {
        socket,
        session,
        phux: phux.ok(),
        aimed,
        leftover: false,
        pinned,
        named_phux: options.phux.clone(),
        embedded: false,
    }
}

/// `--phux`, else `PHUX_BIN`, else the usual install locations, else `PATH`.
/// Finder launches with a minimal `PATH`, so the fixed locations come first.
fn locate(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = explicit
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("PHUX_BIN").map(PathBuf::from))
    {
        return Ok(path);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let fixed = [
        home.as_ref().map(|h| h.join(".local/bin/phux")),
        Some(PathBuf::from("/opt/homebrew/bin/phux")),
        Some(PathBuf::from("/usr/local/bin/phux")),
        home.as_ref().map(|h| h.join(".cargo/bin/phux")),
    ];
    if let Some(found) = fixed.into_iter().flatten().find(|p| p.is_file()) {
        return Ok(found);
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join("phux"))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "phux is not installed. Install it with `curl -fsSL https://phux.sh/install | sh`, \
             or pass --phux PATH."
                .to_owned()
        })
}

/// How long a CLI call may take before the window shows the failure.
const CLI_TIMEOUT: Duration = Duration::from_secs(30);

/// The most a CLI answer may print.
const MAX_OUTPUT: u64 = 16 << 20;

/// How long a finished CLI's pipes get to reach their end.
const DRAIN_GRACE: Duration = Duration::from_secs(1);

fn run(phux: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    run_for(phux, args, CLI_TIMEOUT)
}

pub(crate) fn run_for(phux: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, String> {
    let mut child = Command::new(phux)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run {}: {error}", phux.display()))?;
    // Drain both pipes on threads so a chatty CLI can't block on a full pipe
    // while this waits for it. Past the limit the pipe closes, and the writer
    // gets SIGPIPE instead of this window's memory.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        let (done, bytes) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
            }
            let _ = done.send(bytes);
        });
        bytes
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "`phux {}` did not finish in {} s; your sessions were not changed.",
                    args.join(" "),
                    timeout.as_secs()
                ));
            }
            Err(error) => return Err(format!("waiting for {}: {error}", phux.display())),
        }
    };
    // A daemon the CLI left behind (an ssh master, say) can hold a pipe open
    // long after the CLI is gone, so its end of file can't be waited for.
    let stdout = stdout.recv_timeout(DRAIN_GRACE).unwrap_or_default();
    let stderr = stderr.recv_timeout(DRAIN_GRACE).unwrap_or_default();
    if stdout.len() as u64 > MAX_OUTPUT {
        return Err(format!(
            "`phux {}` printed more than {} MB.",
            args.join(" "),
            MAX_OUTPUT >> 20
        ));
    }
    if status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "`phux {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&stderr).trim()
        ))
    }
}

/// `socket` keeps a named server named; without it the CLI picks its own.
/// A 2.0 server is none for this app: when the CLI picked it, a 1.x one beside
/// it that still has sessions is taken instead, and the answer says so.
fn ensure_server(phux: &Path, socket: Option<&Path>) -> Result<(PathBuf, bool), String> {
    let at: Vec<&str> = match socket {
        Some(socket) => vec![
            "--socket",
            socket.to_str().ok_or("socket path isn't UTF-8")?,
        ],
        None => Vec::new(),
    };
    let call = |args: &[&'static str]| run(phux, &[at.as_slice(), args].concat());
    // The window picks its own session (README: it never creates one), so a
    // server started here seeds none. A CLI older than `--no-seed` refuses
    // the word; it seeds as it always did.
    if let Err(error) = call(&["server", "--ensure", "--no-seed"]) {
        if !error.contains("unexpected argument '--no-seed'") {
            return Err(error);
        }
        call(&["server", "--ensure"])?;
    }
    let status: serde_json::Value = serde_json::from_slice(&call(&["status", "--json"])?)
        .map_err(|error| format!("`phux status --json` printed no JSON: {error}"))?;
    let old = &status["old_server"];
    // A count that couldn't be read is null: something may be there.
    let kept = socket.is_none() && old["sessions"] != 0;
    let old = old["socket"].as_str().filter(|_| kept);
    old.or_else(|| status["socket"].as_str())
        .map(|socket| (PathBuf::from(socket), old.is_some()))
        .ok_or_else(|| "no running phux server after `phux server --ensure`".to_owned())
}

#[cfg(test)]
mod tests;
