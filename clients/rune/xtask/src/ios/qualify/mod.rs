//! `ios qualify`: qualify native Rune rendering and input on an owned,
//! disposable iOS simulator against a same-source phux server.
//!
//! Calls the host's real insertText entry point, not physical OS
//! keyboard/IME input. Never selects a user's simulator or the
//! installed/production phux server.

mod capture;
mod diagnostics;
mod hands;
pub(crate) mod lane;
mod opencode;
mod reader;
mod reports;
mod scene;
mod server;
mod simulator;
pub(crate) mod sink;
#[cfg(test)]
mod tests;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use clap::Parser;
use plist::Value as Plist;
use serde_json::{Value, json};

use lane::{Lane, text};

pub(crate) const BUNDLE_ID: &str = "sh.phux.rune.ios";

/// Qualify native Rune rendering/input on an owned, disposable iOS simulator.
#[derive(Parser)]
#[command(name = "cargo xtask ios qualify")]
struct Cli {
    /// The simulator build of the app.
    #[arg(long, value_parser = absolute)]
    app: PathBuf,
    /// The same-source phux binary to serve from.
    #[arg(long, value_parser = absolute)]
    phux: PathBuf,
    /// A new or empty evidence directory.
    #[arg(long, value_parser = absolute)]
    out: PathBuf,
    #[arg(long, default_value = "quic", value_parser = ["quic", "wss"])]
    transport: String,
    /// Which server of the binary: 1.x or 2.0.
    #[arg(long, default_value = "1", value_parser = ["1", "2"])]
    server: String,
    /// An explicit, already-installed `OpenCode` CLI. Selects the independent
    /// native `OpenCode` journey lane; never searched from PATH or HOME.
    #[arg(long, value_parser = absolute, conflicts_with = "server")]
    opencode: Option<PathBuf>,
}

fn absolute(value: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(value);
    if !path.is_absolute() {
        return Err("use an absolute path");
    }
    Ok(crate::paths::resolve(path))
}

pub(crate) fn main(args: Vec<String>) -> Result<u8> {
    let cli = Cli::parse_from(std::iter::once("ios qualify".to_owned()).chain(args));
    let out = cli.out.display();
    if let Some(opencode) = &cli.opencode {
        qualify_opencode(&cli.app, &cli.phux, opencode, &cli.out, &cli.transport)
            .context("iOS OpenCode qualification failed")?;
        writeln!(
            std::io::stdout(),
            "native iOS OpenCode journey passed: {out}"
        )?;
    } else {
        qualify(
            &cli.app,
            &cli.phux,
            &cli.out,
            &cli.transport,
            cli.server == "2",
        )
        .context("iOS qualification failed")?;
        writeln!(std::io::stdout(), "native iOS qualification passed: {out}")?;
    }
    Ok(0)
}

/// `[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+`, in full.
fn valid_bundle_id(id: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    id.contains('.') && id.split('.').all(part)
}

/// The app bundle's identifier, if it is a simulator build.
pub(crate) fn simulator_bundle_id(app: &Path) -> Result<String> {
    let info = Plist::from_file(app.join("Info.plist"));
    let info = info.context("unreadable app Info.plist")?;
    let info = info
        .as_dictionary()
        .context("Info.plist is not a dictionary")?;
    let id = info.get("CFBundleIdentifier").and_then(Plist::as_string);
    let id = id.filter(|id| valid_bundle_id(id));
    let id = id.context("unexpected app bundle identifier")?;
    let platforms = info.get("CFBundleSupportedPlatforms");
    let platforms = platforms.and_then(Plist::as_array);
    let simulator = |only: &Plist| only.as_string() == Some("iPhoneSimulator");
    let only = platforms.is_some_and(|p| p.len() == 1 && p.iter().all(simulator));
    ensure!(only, "qualification requires an iOS simulator bundle");
    Ok(id.to_owned())
}

fn qualify(app: &Path, phux: &Path, out: &Path, transport: &str, line_two: bool) -> Result<()> {
    let bundle_id = simulator_bundle_id(app)?;
    fs::create_dir_all(out)?;
    if fs::read_dir(out)?.next().is_some() {
        bail!("qualification output must be empty (no stale evidence)");
    }
    // Explicitly short UDS: simulator clients share the host's Unix namespace.
    let mut scratch = tempfile::Builder::new();
    let scratch = scratch.prefix("rune-ios-").tempdir_in("/tmp")?;
    let mut lane = Lane::new(app, phux, out, scratch.path(), transport);
    lane.bundle_id = bundle_id;
    lane.line_two = line_two;
    supervise(&mut lane, Lane::pipeline)
}

/// The independent native `OpenCode` journey: an explicitly supplied real CLI,
/// an isolated service and loopback model, and a receipt that proves Sessions,
/// the system field, Send and the response. The terminal lane is untouched.
fn qualify_opencode(
    app: &Path,
    phux: &Path,
    opencode: &Path,
    out: &Path,
    transport: &str,
) -> Result<()> {
    let bundle_id = simulator_bundle_id(app)?;
    let notices = fs::read_to_string(app.join("THIRD-PARTY-NOTICES.txt"))
        .context("the simulator app has no third-party notices")?;
    ensure!(
        notices.contains("session-view") && notices.contains("opencode-kit"),
        "the simulator app was not built with opencode-view"
    );
    let version = opencode::version(opencode)?;
    ensure!(
        version == opencode::VERSION,
        "OpenCode must be {} (found {version})",
        opencode::VERSION
    );
    fs::create_dir_all(out)?;
    if fs::read_dir(out)?.next().is_some() {
        bail!("qualification output must be empty (no stale evidence)");
    }
    let mut scratch = tempfile::Builder::new();
    let scratch = scratch.prefix("rune-ios-opencode-").tempdir_in("/tmp")?;
    // OpenCode keys plugin activation by directory spelling. Use the same
    // physical path as the guardian's cwd (/private/tmp on macOS) from boot.
    let root = scratch.path().canonicalize()?;
    let mut lane = Lane::new(app, phux, out, &root, transport);
    lane.bundle_id = bundle_id;
    lane.opencode_bin = Some(opencode.to_path_buf());
    supervise(&mut lane, |lane| {
        lane.opencode_pipeline()
            .inspect_err(|_| lane.retain_model_failure())
    })
}

/// Run `body`, then always tear down what the lane owns. The first failure
/// wins; a successful run must also have retained both processes' traces.
pub(crate) fn supervise(lane: &mut Lane, body: impl FnOnce(&mut Lane) -> Result<()>) -> Result<()> {
    let result = body(lane);
    if result.is_err() {
        lane.failure_evidence_requested = true;
        lane.record_opencode_failure_before_screenshot();
        lane.failure_screenshot();
        lane.record_opencode_failure_after_screenshot();
        lane.retain_opencode_launch_failure();
    }
    // Shutdown quiesces the writer before capture and simulator deletion.
    let mut teardown = lane.cleanup();
    if teardown.is_ok() && result.is_ok() {
        teardown = lane.require_connection_diagnostics();
    }
    if teardown.is_ok() && result.is_ok() {
        // Readiness before the first send, per process.
        let mut stdout = std::io::stdout().lock();
        for line in lane.input_order() {
            writeln!(stdout, "{line}")?;
        }
    }
    match (result, teardown) {
        (Err(first), Err(later)) => {
            // cleanup.json keeps the owned-resource failure; it never
            // replaces the app/assertion failure.
            let later = format!("Additional qualification teardown failure: {later:#}");
            let _ = writeln!(std::io::stderr(), "{later}");
            Err(first)
        }
        (result, teardown) => result.and(teardown),
    }
}

impl Lane {
    fn pipeline(&mut self) -> Result<()> {
        // Do not age the enrollment ticket through cold boot and settling.
        self.create_simulator()?;
        let configuration = self.start_server()?;
        let pid = self.launch(&configuration)?;
        let report = self.collect_report(pid, false)?;
        self.qualify_glass(pid)?;
        self.qualify_reader(pid)?;
        let resumed = self.resume_identity(&report)?;
        self.write_evidence(&report, &resumed, pid)?;
        if !self.line_two {
            // Over 1.x the composer takes a paste, not the terminal.
            let skipped = "skipped over 1.x: paste, tab, swipe, copy, answer";
            writeln!(std::io::stdout(), "{skipped}")?;
            return Ok(());
        }
        let resumed = self.diagnostic_pid.context("no relaunched app")?;
        self.qualify_paste(resumed)?;
        self.qualify_hands(resumed)
    }

    pub(crate) fn write_evidence(&self, report: &Value, resumed: &Value, pid: u32) -> Result<()> {
        let transport = self.transport.to_uppercase();
        let proof = format!(
            "native insertText + Enter over paired {transport} with platform-held \
             enrolled identity; not OS keyboard/IME proof"
        );
        let phux_sha256 = diagnostics::sha256(&fs::read(&self.phux)?);
        let evidence = json!({"schema": 1, "report": report, "resumed_report": resumed,
            "app_pid": pid, "phux": text(&self.phux), "phux_sha256": phux_sha256,
            "input_proof": proof});
        let evidence = serde_json::to_string_pretty(&evidence)? + "\n";
        fs::write(self.out.join("evidence.json"), evidence)?;
        Ok(())
    }
}
