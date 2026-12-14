//! Rendering clients in the run: a headless Phux Rune window (`--with-rune`,
//! and the phone form with `--with-rune-phone`) and headless Chrome running
//! the web client (`--with-browser`). Each is a child process in its own
//! process group, started once the server announces.
//!
//! A rendering client cannot see byte gaps (the wire fleet checks those);
//! it reports what it shows. Rune rewrites `RUNE_SOAK_JSON` every second
//! (`clients/rune/src/perf/soak.rs`); the browser prints a `phux-soak` JSON
//! line every second (`clients/phux-web/tests/e2e_soak.rs`). Each sample
//! then checks that the newest `SQ` token on screen never falls, grew within
//! the idle limit, is no older than the fleet's front a convergence period
//! ago, and that the report itself is fresh, and bounds the client's memory.
//! A participant that exits, or never shows output, fails the run.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::fleet::RssTrack;
use crate::serve::{Announce, SESSION, ServerChild};
use crate::{Limits, RunConfig};

/// What each participant reports, at least once a second.
#[derive(Debug, Clone, Copy, Deserialize)]
struct Report {
    /// The participant's own clock.
    elapsed_ms: u64,
    /// The newest token on screen now.
    high: u64,
    /// When `high` last grew, on the same clock.
    advanced_ms: u64,
}

/// Time to the first token on screen: a cold browser compiles its test.
const STARTUP: Duration = Duration::from_mins(10);
const BROWSER_LINE: &str = "phux-soak ";

#[derive(Debug)]
enum Source {
    File(PathBuf),
    Lines(Arc<Mutex<Option<Report>>>),
}

#[derive(Debug)]
pub(crate) struct Participant {
    label: &'static str,
    child: Child,
    /// Which of the group's processes count toward its memory.
    measured: &'static str,
    source: Source,
    log: PathBuf,
    started: Instant,
    last: Option<Report>,
    /// When `last.elapsed_ms` last moved, on the harness clock.
    fresh_at: Instant,
    rss: RssTrack,
}

/// Start every participant the flags ask for against the local server
/// (none with `--connect`), whose state dir is `runtime_dir`.
pub(crate) fn launch(
    cfg: &RunConfig,
    server: Option<&ServerChild>,
    runtime_dir: &Path,
) -> Result<Vec<Participant>, String> {
    let mut all = Vec::new();
    let Some(server) = server else {
        return Ok(all);
    };
    let a = &server.announce;
    let dir = &fs::canonicalize(runtime_dir).map_err(|e| e.to_string())?;
    if let Some(bin) = &cfg.rune {
        all.push(rune(cfg, a, dir, bin, false)?);
        if cfg.rune_phone {
            all.push(rune(cfg, a, dir, bin, true)?);
        }
    }
    if cfg.browser {
        all.push(browser(cfg, a, dir)?);
    }
    Ok(all)
}

/// Seconds a participant may outlive the run before it stops by itself.
const fn lifetime(cfg: &RunConfig) -> u64 {
    cfg.duration.as_secs() + 1800
}

/// Inherit nothing of this machine's phux: no `PHUX_*` at all.
fn scrubbed(mut cmd: Command) -> Command {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("PHUX_") {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// A headless Rune window on the server's socket, in a home of its own.
fn rune(
    cfg: &RunConfig,
    a: &Announce,
    dir: &Path,
    bin: &Path,
    phone: bool,
) -> Result<Participant, String> {
    let label = if phone { "rune-phone" } else { "rune" };
    let root = dir.join(label);
    for sub in ["home", "prefs"] {
        fs::create_dir_all(root.join(sub)).map_err(|e| e.to_string())?;
    }
    let report = cfg.artifacts.join(format!("{label}.json"));
    let mut cmd = Command::new(bin);
    // Built from nothing, as `cargo xtask qualify` launches it, plus what a
    // software Vulkan needs to be found.
    cmd.env_clear()
        .env("HOME", root.join("home"))
        .env("RUNE_PREFS_DIR", root.join("prefs"))
        .env("TMPDIR", &root)
        .env("PATH", "/usr/bin:/bin")
        .env("SHELL", "/bin/sh")
        .env("TERM", "dumb")
        .env("RUNE_SOAK_JSON", &report);
    for key in [
        "LD_LIBRARY_PATH",
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
        "WGPU_BACKEND",
        "XDG_DATA_DIRS",
        "FONTCONFIG_FILE",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    if phone {
        cmd.arg("--phone");
    }
    let size = if phone { "393x852" } else { "1100x720" };
    cmd.arg("--socket")
        .arg(&a.socket)
        .args(["--session", SESSION, "--snap"])
        .arg(cfg.artifacts.join(format!("{label}.png")))
        .args(["--realtime", "--at", &lifetime(cfg).to_string(), "--size", size])
        // A headless window draws every frame. On lavapipe at 60 fps and
        // scale 2 the desktop window took 8.3 cores and the phone 3.7. The
        // producer writes 20 times a second, so 20 fps at scale 1 still
        // draws every change, for 1.05 and 0.34 cores.
        .args(["--fps", "20", "--scale", "1"]);
    let log = cfg.artifacts.join(format!("{label}.log"));
    let child = spawn(cmd, &log, None)?;
    Ok(Participant::new(
        label,
        child,
        "phux-rune",
        Source::File(report),
        log,
    ))
}

/// Headless Chrome running `e2e_soak` over WebTransport, the certificate
/// pinned by its key and the bearer in the session URL as the shipped page
/// offers it. Its WebSocket fallback is a closed port, so the page can only
/// pass over WebTransport. With `--loopback-posture` it attaches over
/// `ws://` instead, after a WebTransport attempt that fails.
fn browser(cfg: &RunConfig, a: &Announce, dir: &Path) -> Result<Participant, String> {
    let missing = |what: &str| format!("--with-browser: the server announced no {what}");
    let ws = a.ws.ok_or_else(|| missing("WebSocket listener"))?;
    let quic = a.quic.ok_or_else(|| missing("QUIC listener"))?;
    let token = a.token.as_deref().ok_or_else(|| missing("bearer"))?;
    let (webtransport, websocket) = if a.loopback {
        // The QUIC listener speaks no HTTP/3, so the attempt fails. No token:
        // the page would offer it on the upgrade, which `ws://` never answers.
        (
            format!("https://127.0.0.1:{}/", quic.port()),
            format!("ws://{ws}/"),
        )
    } else {
        let wt = a.wt.ok_or_else(|| missing("WebTransport listener"))?;
        (
            format!("https://127.0.0.1:{}/?token={token}", wt.port()),
            "wss://127.0.0.1:9/".to_owned(),
        )
    };
    let spki = spki_sha256(&dir.join("creds/cert.pem"))?;
    // Chrome's QUIC also demands a publicly rooted certificate; developer
    // mode lifts that for WebTransport, and the pin still applies.
    let mut options = json!({
        "args": [
            format!("--ignore-certificate-errors-spki-list={spki}"),
            "--webtransport-developer-mode",
        ],
    });
    if let Some(chrome) = std::env::var_os("CHROME") {
        options["binary"] = chrome.to_string_lossy().into();
    }
    let caps = cfg.artifacts.join("webdriver.json");
    fs::write(&caps, json!({"goog:chromeOptions": options}).to_string())
        .map_err(|e| e.to_string())?;
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../clients/phux-web");
    let mut cmd = scrubbed(Command::new("wasm-pack"));
    cmd.current_dir(&web)
        .args(["test", "--headless", "--chrome"]);
    if let Some(driver) = std::env::var_os("CHROMEDRIVER") {
        cmd.arg("--chromedriver").arg(driver);
    }
    // wasm-pack's own flags first: from here on, `cargo test`'s.
    // The page cannot read the environment: the routes are compiled in.
    cmd.args(["--locked", "--test", "e2e_soak", "--", "--nocapture"])
        .env("PHUX_TEST_SOAK_WS_URL", websocket)
        .env("PHUX_TEST_SOAK_WT_URL", webtransport)
        .env("WASM_BINDGEN_TEST_TIMEOUT", lifetime(cfg).to_string())
        .env("WASM_BINDGEN_TEST_WEBDRIVER_JSON", &caps);
    let log = cfg.artifacts.join("browser.log");
    let latest = Arc::new(Mutex::new(None));
    let child = spawn(cmd, &log, Some(Arc::clone(&latest)))?;
    // The page's renderer holds the client: its wasm, JS heap and canvas.
    // Chrome's other processes share pages, so a sum would count them twice.
    Ok(Participant::new(
        "browser",
        child,
        "--type=renderer",
        Source::Lines(latest),
        log,
    ))
}

/// What Chrome's `--ignore-certificate-errors-spki-list` pins: the base64
/// SHA-256 of the leaf's `SubjectPublicKeyInfo`.
fn spki_sha256(cert: &Path) -> Result<String, String> {
    use base64::Engine as _;
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject as _;
    use sha2::Digest as _;
    let der =
        CertificateDer::from_pem_file(cert).map_err(|e| format!("{}: {e}", cert.display()))?;
    let (_, parsed) = x509_parser::parse_x509_certificate(der.as_ref())
        .map_err(|e| format!("server cert: {e}"))?;
    let digest = sha2::Sha256::digest(parsed.tbs_certificate.subject_pki.raw);
    Ok(base64::engine::general_purpose::STANDARD.encode(digest))
}

/// Start `cmd` in its own process group with its output in `log`; with
/// `lines`, stdout is also scanned for the browser's report lines.
fn spawn(
    mut cmd: Command,
    log: &Path,
    lines: Option<Arc<Mutex<Option<Report>>>>,
) -> Result<Child, String> {
    let file = File::create(log).map_err(|e| e.to_string())?;
    let stdout = match lines {
        Some(_) => Stdio::piped(),
        None => Stdio::from(file.try_clone().map_err(|e| e.to_string())?),
    };
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(file.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", cmd.get_program().display()))?;
    if let (Some(latest), Some(out)) = (lines, child.stdout.take()) {
        std::thread::spawn(move || {
            let mut file = file;
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let _ = writeln!(file, "{line}");
                if let Some(report) = line
                    .find(BROWSER_LINE)
                    .and_then(|at| serde_json::from_str(&line[at + BROWSER_LINE.len()..]).ok())
                {
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
                }
            }
        });
    }
    Ok(child)
}

impl Participant {
    fn new(
        label: &'static str,
        child: Child,
        measured: &'static str,
        source: Source,
        log: PathBuf,
    ) -> Self {
        let now = Instant::now();
        Self {
            label,
            child,
            measured,
            source,
            log,
            started: now,
            last: None,
            fresh_at: now,
            rss: RssTrack::default(),
        }
    }

    fn latest(&self) -> Option<Report> {
        match &self.source {
            Source::File(path) => fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok()),
            Source::Lines(latest) => *latest.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// One sample's checks; `target` is the fleet's front a convergence
    /// period ago.
    pub(crate) fn check(
        &mut self,
        now: Instant,
        target: Option<u64>,
        warmed: bool,
        l: &Limits,
    ) -> Result<(), String> {
        let who = self.label;
        if let Ok(Some(status)) = self.child.try_wait() {
            return Err(format!(
                "{who} exited early ({status}); see {}",
                self.log.display()
            ));
        }
        let idle = Duration::from_millis(u64::try_from(l.idle_ms).unwrap_or(u64::MAX));
        // Once live, an unreadable report counts as an unchanged one, and a
        // screen with no token at all as going backwards.
        let report = self.latest().or(self.last);
        let Some(r) = report.filter(|r| self.last.is_some() || r.high > 0) else {
            if now - self.started > STARTUP {
                return Err(format!("{who} showed no output within {STARTUP:?}"));
            }
            return Ok(());
        };
        if let Some(prev) = self.last {
            if r.high < prev.high {
                return Err(format!(
                    "{who} went backwards on screen: SQ{} after SQ{}",
                    r.high, prev.high
                ));
            }
            if r.elapsed_ms != prev.elapsed_ms {
                self.fresh_at = now;
            } else if now - self.fresh_at > idle {
                return Err(format!(
                    "{who} stopped reporting for {:?}",
                    now - self.fresh_at
                ));
            }
        }
        self.last = Some(r);
        let quiet = Duration::from_millis(r.elapsed_ms.saturating_sub(r.advanced_ms));
        if quiet > idle {
            return Err(format!(
                "{who} showed no new output for {quiet:?} (at SQ{})",
                r.high
            ));
        }
        if let Some(target) = target.filter(|t| r.high < *t) {
            return Err(format!(
                "{who} failed to converge: showing SQ{} while the fleet was at SQ{target} \
                 {}ms ago",
                r.high, l.convergence_ms
            ));
        }
        let kib = group_rss_kib(self.child.id(), self.measured)?;
        self.rss.push(who, kib, warmed, l.participant_rss_mib, l)
    }

    /// For the end-of-run coverage check.
    pub(crate) fn ever_showed_output(&self) -> Result<(), String> {
        match self.last {
            Some(_) => Ok(()),
            None => Err(format!("{} never showed output", self.label)),
        }
    }

    pub(crate) fn snapshot(&self) -> Value {
        json!({
            "label": self.label,
            "high": self.last.map(|r| r.high),
            "rss": self.rss,
        })
    }
}

/// The summed RSS in KiB of process group `group`'s processes whose
/// command line contains `measured`.
fn group_rss_kib(group: u32, measured: &str) -> Result<u64, String> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pgid=,rss=,args="])
        .output()
        .map_err(|e| format!("ps: {e}"))?;
    let total: u64 = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pgid: u32 = fields.next()?.parse().ok()?;
            let kib: u64 = fields.next()?.parse().ok()?;
            (pgid == group && line.contains(measured)).then_some(kib)
        })
        .sum();
    if total == 0 {
        return Err(format!(
            "no RSS for {measured:?} in process group {group} (exited?)"
        ));
    }
    Ok(total)
}

impl Drop for Participant {
    /// Stop the whole group (Chrome and its driver live under wasm-pack).
    fn drop(&mut self) {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let group = Pid::from_raw(i32::try_from(self.child.id()).unwrap_or(i32::MAX));
        let _ = killpg(group, Signal::SIGTERM);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = killpg(group, Signal::SIGKILL);
        let _ = self.child.wait();
    }
}
