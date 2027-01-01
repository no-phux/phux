//! `ios qualify`: qualify Blood rendering and input on an owned,
//! disposable iOS simulator against a same-source phux server.
//!
//! Calls the host's real insertText entry point, not physical OS
//! keyboard/IME input. Never selects a user's simulator or the
//! installed/production phux server.

mod attach;
mod capture;
mod diagnostics;
pub(crate) mod lane;
mod reports;
mod scene;
mod server;
mod simulator;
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

/// Qualify Blood on an owned, disposable iOS simulator.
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
    /// Use 2 for terminal input, 1 to check the upgrade alert only.
    #[arg(long, default_value = "2", value_parser = ["1", "2"])]
    server: String,
    /// Run the reopening step this often more, to look for a rare failure.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(..=40))]
    reopens: u32,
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
    qualify(
        &cli.app,
        &cli.phux,
        &cli.out,
        &cli.transport,
        cli.server == "2",
        cli.reopens,
    )
    .context("iOS qualification failed")?;
    let check = if cli.server == "2" {
        "Blood terminal"
    } else {
        "1.x upgrade alert"
    };
    writeln!(std::io::stdout(), "iOS {check} qualification passed: {out}")?;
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

fn qualify(
    app: &Path,
    phux: &Path,
    out: &Path,
    transport: &str,
    line_two: bool,
    reopens: u32,
) -> Result<()> {
    let bundle_id = simulator_bundle_id(app)?;
    fs::create_dir_all(out)?;
    if fs::read_dir(out)?.next().is_some() {
        bail!("qualification output must be empty (no stale evidence)");
    }
    // Explicitly short UDS: simulator clients share the host's Unix namespace.
    let mut scratch = tempfile::Builder::new();
    let scratch = scratch.prefix("blood-ios-").tempdir_in("/tmp")?;
    let mut lane = Lane::new(app, phux, out, scratch.path(), transport);
    lane.bundle_id = bundle_id;
    lane.line_two = line_two;
    lane.reopens = reopens;
    supervise(&mut lane, Lane::pipeline)
}

/// Run `body`, then always tear down what the lane owns. The first failure
/// wins; a successful run must also have retained both processes' traces.
pub(crate) fn supervise(lane: &mut Lane, body: impl FnOnce(&mut Lane) -> Result<()>) -> Result<()> {
    let result = body(lane);
    if result.is_err() {
        lane.failure_evidence_requested = true;
        lane.failure_screenshot();
    }
    // Shutdown quiesces the writer before capture and simulator deletion.
    let mut teardown = lane.cleanup();
    if teardown.is_ok() && result.is_ok() {
        teardown = lane.require_connection_diagnostics();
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
        let resumed = self.resume_identity(&report)?;
        // What the pickers do has nothing to do with the transport, and takes minutes.
        if self.line_two && self.transport == "quic" {
            self.attach()?;
        }
        self.write_evidence(&report, &resumed, pid)
    }

    pub(crate) fn write_evidence(&self, report: &Value, resumed: &Value, pid: u32) -> Result<()> {
        let transport = self.transport.to_uppercase();
        let proof = if self.line_two {
            format!(
                "UIKit insertText + Enter over paired {transport}; shell answer selected and copied before and after scrolling"
            )
        } else {
            format!("1.x upgrade alert over paired {transport}; no terminal input")
        };
        let phux_sha256 = diagnostics::sha256(&fs::read(&self.phux)?);
        let evidence = json!({"schema": 1, "report": report, "resumed_report": resumed,
            "app_pid": pid, "phux": text(&self.phux), "phux_sha256": phux_sha256,
            "input_proof": proof});
        let evidence = serde_json::to_string_pretty(&evidence)? + "\n";
        fs::write(self.out.join("evidence.json"), evidence)?;
        Ok(())
    }
}
