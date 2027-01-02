//! Each picture blocks the app until the simulator has taken it. The final
//! receipt is separate: a screenshot alone cannot certify shell output.
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use super::capture::{directory, original_bytes};
use super::lane::{Lane, QUERY_ATTEMPTS, STEP_SECS, copy_private, remove};
use super::reports::validate_report;

pub(super) const HAND_PICTURES: &[&str] = &[
    "ios-hand-list",
    "ios-hand-input",
    "ios-hand-scroll",
    "ios-show-agent",
    "ios-show-agent-sent",
    "ios-hand-selection",
    "ios-hand",
    "ios-hand-away",
    "ios-hand-small",
    "ios-hand-small-list",
];
const REPORT: &str = "blood-qualification.json";
const PROBE_STATE: &str = "blood-probe-state.json";

pub(super) fn read_private(documents: &Path, name: &str) -> Result<Vec<u8>> {
    let source = directory(documents)?;
    original_bytes(source.as_fd(), name)
        .map_err(|_| anyhow::anyhow!("unsafe or missing native evidence"))
}

impl Lane {
    pub(super) fn documents(&self) -> Result<PathBuf> {
        self.documents
            .clone()
            .context("app data container unavailable")
    }

    pub(super) fn await_scene_report(&mut self, path: &Path, pid: u32, why: &str) -> Result<Value> {
        let deadline = self.host.clock.now() + 30.0;
        while !path.is_file() {
            ensure!(self.host.clock.now() < deadline, "{why}");
            self.require_alive(pid)?;
            self.host.clock.sleep(0.5);
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("invalid receipt name")?;
        let bytes = read_private(&self.documents()?, name)?;
        serde_json::from_slice(&bytes).context("invalid seal receipt")
    }

    pub(super) fn collect_report(&mut self, pid: u32, resumed: bool) -> Result<Value> {
        let prefix = if resumed { "resume-" } else { "" };
        let documents = self.documents()?;
        let pictures = if self.line_two {
            HAND_PICTURES
        } else {
            &["ios-upgrade"]
        };
        let mut previous = Vec::new();
        for (at, name) in pictures.iter().enumerate() {
            self.wait_for_step(pid, prefix, name)?;
            let bytes = read_private(&documents, "hand.json")?;
            let proof: Value = serde_json::from_slice(&bytes)?;
            let expected = json!({"schema":1, "shown":name, "last":at + 1 == pictures.len()});
            ensure!(
                proof == expected,
                "unexpected screenshot step, expected {name}"
            );
            let pixels = self.screenshot(&format!("{prefix}{name}.png"))?;
            ensure!(pixels != previous, "screen did not change at {name}");
            previous = pixels;
            remove(&documents.join("hand.json"))?;
        }
        self.wait_for_step(pid, prefix, REPORT)?;
        let data = read_private(&documents, REPORT)?;
        let report: Value = serde_json::from_slice(&data)?;
        validate_report(&report, pid, &self.transport, resumed, self.line_two)?;
        ensure!(
            !documents
                .join("qualification-connection.json")
                .try_exists()?,
            "pairing fixture still present"
        );
        self.require_alive(pid)?;
        copy_private(&self.out.join(format!("{prefix}{REPORT}")), &data)?;
        self.keep_probe_state(&documents, prefix)?;
        self.diagnostic_reports.insert(prefix);
        Ok(report)
    }

    /// The probe's notes (timings from its last checkpoint) beside a green receipt. A run can end before any
    /// checkpoint, so a missing file is not a failure.
    fn keep_probe_state(&self, documents: &Path, prefix: &str) -> Result<()> {
        if !documents.join(PROBE_STATE).try_exists()? {
            return Ok(());
        }
        let data = read_private(documents, PROBE_STATE)?;
        copy_private(&self.out.join(format!("{prefix}{PROBE_STATE}")), &data)
    }

    fn wait_for_step(&mut self, pid: u32, prefix: &str, step: &str) -> Result<()> {
        let documents = self.documents()?;
        let limit = if step == REPORT { 90.0 } else { 180.0 };
        // A round takes half a minute; one that fails gives up by itself within two.
        let more = f64::from(self.reopens) * 60.0;
        let deadline = self.host.clock.now() + limit + more;
        loop {
            if documents.join(REPORT).try_exists()? {
                let data = read_private(&documents, REPORT)?;
                let report: Value = serde_json::from_slice(&data)?;
                if report.get("error").is_some() {
                    copy_private(&self.out.join(format!("{prefix}{REPORT}")), &data)?;
                    bail!("native qualification failed; see {prefix}{REPORT}");
                }
                ensure!(step == REPORT, "qualification skipped {step}");
                return Ok(());
            }
            if documents.join("hand.json").try_exists()? {
                ensure!(step != REPORT, "unexpected extra screenshot");
                return Ok(());
            }
            ensure!(
                self.host.clock.now() < deadline,
                "timed out waiting for {step}"
            );
            self.require_alive(pid)?;
            self.host.clock.sleep(0.5);
        }
    }

    pub(super) fn show_home(&mut self) -> Result<()> {
        let udid = self.owned()?;
        self.simctl_with(
            &["launch", &udid, "com.apple.springboard"],
            STEP_SECS,
            QUERY_ATTEMPTS,
        )?;
        Ok(())
    }

    pub(super) fn resume_identity(&mut self, original: &Value) -> Result<Value> {
        self.finish_connection_diagnostics()?;
        let (udid, bundle) = (self.owned()?, self.bundle_id.clone());
        self.simctl_with(&["terminate", &udid, &bundle], 60, 1)?;
        self.preserve_connection_diagnostics(Some(&[""]), true)?;
        let pid = self.launch_probe(true)?;
        ensure!(original["pid"] != pid, "app did not restart");
        let report = self.collect_report(pid, true)?;
        ensure!(
            report["key_id"] == original["key_id"],
            "saved identity changed"
        );
        if self.line_two {
            ensure!(
                report["proof"]["marker"] != original["proof"]["marker"],
                "stale shell output"
            );
        }
        Ok(report)
    }
}
