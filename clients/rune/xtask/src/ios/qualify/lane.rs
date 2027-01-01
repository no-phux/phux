//! The qualification lane: its owned simulator and server, and the bounded,
//! recorded commands it runs against them.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read as _, Seek as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

pub(crate) use super::BUNDLE_ID;

pub(crate) const XCRUN: &str = "/usr/bin/xcrun";
/// Tries of read-only simulator calls.
pub(crate) const QUERY_ATTEMPTS: u32 = 3;
/// How long one step of a tool, or the start of the server, may take. It ends a
/// hang: a loaded runner took 42 s for a start that takes half a second.
pub(crate) const STEP_SECS: u64 = 120;

/// A child's whole environment.
pub(crate) type Env = BTreeMap<OsString, OsString>;
/// Run argv under env within the deadline (seconds), stdout and stderr to
/// the files: whether it succeeded, or [`Stalled`].
pub(crate) type Exec = dyn FnMut(&[String], &Env, u64, File, File) -> Result<bool>;

/// A command outlived its deadline and was killed.
#[derive(Debug)]
pub(crate) struct Stalled(pub String);

impl std::fmt::Display for Stalled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}; see command-*.timing.json", self.0)
    }
}

impl std::error::Error for Stalled {}

/// The lane's monotonic clock, replaceable in tests.
pub(crate) trait Clock {
    fn now(&self) -> f64;
    fn sleep(&self, seconds: f64);
}

impl Clock for Instant {
    fn now(&self) -> f64 {
        self.elapsed().as_secs_f64()
    }

    fn sleep(&self, seconds: f64) {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }
}

/// How the lane runs commands and tells time: the real ones by default.
pub(crate) struct Host {
    pub exec: Box<Exec>,
    pub clock: Box<dyn Clock>,
}

impl Default for Host {
    fn default() -> Self {
        let (exec, clock) = (Box::new(execute), Box::new(Instant::now()));
        Self { exec, clock }
    }
}

/// One owned, disposable qualification: its simulator, server and evidence.
#[derive(Default)]
pub(crate) struct Lane {
    pub transport: String,
    pub app: PathBuf,
    pub phux: PathBuf,
    /// Serve with a 2.0 server.
    pub line_two: bool,
    /// How often the resumed app reopens its connection before the journey's own time.
    pub reopens: u32,
    pub out: PathBuf,
    pub scratch: PathBuf,
    pub bundle_id: String,
    /// Only a simulator this lane created; nothing else is ever deleted.
    pub udid: Option<String>,
    pub server: Option<Child>,
    pub env: Env,
    /// What the server and its commands run with.
    pub server_env: Env,
    pub sequence: u32,
    pub documents: Option<PathBuf>,
    /// The app processes launched: `""`, then `"resume-"`.
    pub diagnostic_prefixes: Vec<&'static str>,
    pub diagnostic_reports: BTreeSet<&'static str>,
    pub diagnostic_receipts: BTreeMap<&'static str, Value>,
    pub diagnostic_pid: Option<u32>,
    pub diagnostic_sealed: BTreeSet<&'static str>,
    pub failure_evidence_requested: bool,
    pub failure_evidence_receipt: Option<Value>,
    pub failure_background_staged: bool,
    pub host: Host,
}

pub(crate) fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn strings<const N: usize>(items: [&str; N]) -> [String; N] {
    items.map(str::to_owned)
}

/// Remove `path` if it exists.
pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Create `path` with `data`: a new `0o600` file, never an overwrite.
pub(crate) fn copy_private(path: &Path, data: &[u8]) -> Result<()> {
    let mut options = File::options();
    options.write(true).create_new(true).mode(0o600);
    Ok(options.open(path)?.write_all(data)?)
}

/// A canonical `8-4-4-4-12` hex UUID, as Swift's `UUID(uuidString:)` takes.
pub(crate) fn is_uuid(value: &str) -> bool {
    let hyphen = |at| matches!(at, 8 | 13 | 18 | 23);
    let hex = |c: char| c == '-' || c.is_ascii_hexdigit();
    let valid = |(at, c): (usize, char)| (c == '-') == hyphen(at) && hex(c);
    value.len() == 36 && value.char_indices().all(valid)
}

pub(crate) fn wait_until(child: &mut Child, seconds: u64) -> std::io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let status = child.try_wait()?;
        if status.is_some() || Instant::now() >= deadline {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The real [`Exec`]: no shell, stdin closed, killed past the deadline.
fn execute(argv: &[String], env: &Env, timeout: u64, out: File, err: File) -> Result<bool> {
    let (program, rest) = argv.split_first().context("empty command")?;
    let mut command = Command::new(program);
    command.args(rest).env_clear().envs(env);
    command.stdin(Stdio::null()).stdout(out).stderr(err);
    let mut child = command.spawn().context(format!("cannot run {program}"))?;
    if let Some(status) = wait_until(&mut child, timeout)? {
        return Ok(status.success());
    }
    let _ = child.kill();
    let _ = child.wait();
    let argv = argv.join(" ");
    Err(Stalled(format!("`{argv}` stalled past {timeout}s")).into())
}

/// The simulator host's environment: never an inherited phux profile, and
/// xcrun must use the real selected Xcode, not a Nix SDK.
pub(crate) fn host_environment(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Env {
    let inherited = |(key, _): &(OsString, OsString)| {
        let key = key.to_string_lossy();
        let child = key.starts_with("PHUX_") || key.starts_with("SIMCTL_CHILD_");
        !child && key != "DEVELOPER_DIR"
    };
    vars.into_iter().filter(inherited).collect()
}

impl Lane {
    pub(crate) fn new(app: &Path, phux: &Path, out: &Path, tmp: &Path, transport: &str) -> Self {
        Self {
            transport: transport.to_owned(),
            app: app.to_path_buf(),
            phux: phux.to_path_buf(),
            // Normalize trusted output like the CLI, including macOS temp aliases.
            out: crate::paths::resolve(out),
            scratch: tmp.to_path_buf(),
            bundle_id: BUNDLE_ID.to_owned(),
            env: host_environment(std::env::vars_os()),
            ..Self::default()
        }
    }

    /// The simulator this lane created.
    pub(crate) fn owned(&self) -> Result<String> {
        self.udid.clone().context("no owned simulator")
    }

    /// Run `argv`, keeping its argv, stdout, stderr and timing as
    /// `command-NNN.*` evidence; its stdout.
    pub(crate) fn run(&mut self, argv: &[String], secs: u64, env: Option<&Env>) -> Result<String> {
        self.run_with(argv, secs, env, |_, _| Ok(()))
    }

    /// Run `argv` as [`Self::run`], calling `on_success` with stdout once the
    /// child succeeds and before writing the timing receipt.
    pub(crate) fn run_with(
        &mut self,
        argv: &[String],
        secs: u64,
        env: Option<&Env>,
        on_success: impl FnOnce(&mut Self, &str) -> Result<()>,
    ) -> Result<String> {
        self.sequence += 1;
        let name = format!("command-{:03}", self.sequence);
        let path = |suffix: &str| self.out.join(format!("{name}{suffix}"));
        fs::write(path(".json"), serde_json::to_string(argv)? + "\n")?;
        let mut log = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path(".log"))?;
        let errors = File::create(path(".stderr.log"))?;
        let timing_path = path(".timing.json");
        let started = self.host.clock.now();
        let outcome = (self.host.exec)(
            argv,
            env.unwrap_or(&self.env),
            secs,
            log.try_clone()?,
            errors,
        );
        let elapsed = self.host.clock.now() - started;
        let succeeded = matches!(outcome, Ok(true));
        let stdout = if succeeded {
            let mut bytes = Vec::new();
            let read = log.rewind().and_then(|()| log.read_to_end(&mut bytes));
            Some(read.map_err(anyhow::Error::from).and_then(|_| {
                String::from_utf8(bytes).context("command stdout was not valid UTF-8")
            }))
        } else {
            None
        };
        let adopted = match stdout.as_ref() {
            Some(Ok(output)) => Some(on_success(self, output)),
            _ => None,
        };
        let timing = json!({"elapsed_seconds": elapsed, "deadline_seconds": secs,
            "succeeded": succeeded});
        let timing_written = fs::write(timing_path, timing.to_string() + "\n");
        if let Some(result) = adopted {
            result?;
        }
        timing_written?;
        ensure!(outcome?, "`{}` failed", argv.join(" "));
        stdout.transpose().map(Option::unwrap_or_default)
    }

    /// Run `argv` keeping no evidence (secrets, liveness): status and stdout.
    pub(crate) fn quiet(
        &mut self,
        argv: &[String],
        env: Option<&Env>,
        secs: u64,
    ) -> Result<(bool, String)> {
        let mut stdout = tempfile::tempfile_in(&self.scratch)?;
        let stderr = tempfile::tempfile_in(&self.scratch)?;
        let env = env.unwrap_or(&self.env);
        let ok = (self.host.exec)(argv, env, secs, stdout.try_clone()?, stderr)?;
        let mut output = String::new();
        stdout.rewind()?;
        stdout.read_to_string(&mut output)?;
        Ok((ok, output))
    }

    pub(crate) fn simctl(&mut self, call: &[&str]) -> Result<String> {
        self.simctl_with(call, STEP_SECS, 1)
    }

    /// `xcrun simctl`. A loaded runner's simulator can stall one call well
    /// past its deadline; a read-only query (`tries > 1`) abandons a stuck
    /// call for a fresh one. Never retry a call that changes state.
    pub(crate) fn simctl_with(&mut self, call: &[&str], secs: u64, tries: u32) -> Result<String> {
        let mut argv = strings([XCRUN, "simctl"]).to_vec();
        argv.extend(call.iter().map(|arg| (*arg).to_owned()));
        let mut attempt = 1;
        loop {
            match self.run(&argv, secs, None) {
                Err(error) if attempt < tries && error.is::<Stalled>() => {
                    attempt += 1;
                    writeln!(std::io::stderr(), "{error}; try {attempt} of {tries}")?;
                }
                result => return result,
            }
        }
    }

    /// A screenshot of the owned simulator as `out/name` (read-only: retried).
    pub(crate) fn screenshot(&mut self, name: &str) -> Result<Vec<u8>> {
        let (udid, path) = (self.owned()?, text(&self.out.join(name)));
        self.simctl_with(
            &["io", &udid, "screenshot", &path],
            STEP_SECS,
            QUERY_ATTEMPTS,
        )?;
        // Decode the actual PNG, excluding the status bar and home indicator.
        // At this width neither 24- nor 32-bit rows need padding.
        let sample = self.scratch.join("screen.bmp");
        remove(&sample)?;
        let decode = strings([
            "/usr/bin/sips",
            "-z",
            "128",
            "128",
            "-s",
            "format",
            "bmp",
            &path,
            "--out",
            &text(&sample),
        ]);
        self.run(&decode, STEP_SECS, None)?;
        screen_pixels(&fs::read(sample)?)
            .with_context(|| format!("invalid simulator screenshot {name}"))
    }

    /// The app runs as a host process under its own simulator's device
    /// directory. Ask the host, not the simulator, whose launchctl has
    /// stalled past 90s on loaded runners while the app was fine.
    /// Read-only query: retry a transient stall on a loaded runner.
    pub(crate) fn require_alive(&mut self, pid: u32) -> Result<()> {
        let device = format!("/DEVICES/{}/", self.owned()?.to_uppercase());
        let ps = strings(["/bin/ps", "-o", "comm=", "-p", &pid.to_string()]);
        let mut attempt = 1;
        let (_, path) = loop {
            match self.quiet(&ps, None, STEP_SECS) {
                Err(error) if attempt < QUERY_ATTEMPTS && error.is::<Stalled>() => attempt += 1,
                result => break result?,
            }
        };
        let running = path.to_uppercase().contains(&device) && path.contains(".app/");
        ensure!(running, "native app PID {pid} exited");
        if let Some(server) = &mut self.server {
            let exited = server.try_wait()?.is_some();
            ensure!(!exited, "isolated server exited during qualification");
        }
        Ok(())
    }
}

fn screen_pixels(image: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        image.len() >= 54 && image.starts_with(b"BM"),
        "missing bitmap"
    );
    let offset = u32::from_le_bytes(image[10..14].try_into()?) as usize;
    let bits = u16::from_le_bytes(image[28..30].try_into()?);
    ensure!(matches!(bits, 24 | 32), "unsupported bitmap");
    let stride = 128 * usize::from(bits / 8);
    let pixels = image
        .get(offset + 12 * stride..offset + 116 * stride)
        .context("truncated bitmap")?;
    let color = &pixels[..3];
    let varied = pixels
        .chunks_exact(usize::from(bits / 8))
        .filter(|p| &p[..3] != color)
        .count();
    ensure!(varied >= 32, "blank screen");
    Ok(pixels.to_vec())
}
