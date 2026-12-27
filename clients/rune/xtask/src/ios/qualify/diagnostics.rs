//! The app's connection trace (connection-diagnostics.md): its validation,
//! its sealed retention, and the lane's owned teardown around it.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::lane::{Lane, copy_private, remove, text};

/// The bridge's closed phase vocabulary (ios/bridge/src/diagnostics.rs).
#[rustfmt::skip]
pub(crate) const PHASES: [&str; 67] = [
    "attempt_started", "dial_started", "dial_connected", "dial_deadline", "dial_plan_started",
    "dial_plan_ready", "ws_resolve", "ws_tcp_connect", "ws_tls_config", "ws_tls_handshake",
    "ws_upgrade", "ws_upgraded", "tls_sign_started", "tls_sign_returned", "hello_sent",
    "hello_received", "hello_accepted", "topology_received", "topology_applied", "attach_ready",
    "initial_deadline", "end_closed", "end_dropped", "end_refused", "end_resync",
    "session_ended", "resync_requested", "nudge_requested", "path_changed", "probe_deadline",
    "input_ready", "input_injected", "input_refused", "enroll_runtime", "enroll_validate",
    "enroll_plan", "enroll_public_key", "enroll_csr", "enroll_prepare", "enroll_connect",
    "enroll_relay_connect", "enroll_open_stream", "enroll_write", "enroll_read", "enroll_drain",
    "enroll_decode", "enroll_chain", "enroll_succeeded", "enroll_failed", "enroll_deadline",
    "enroll_refused", "enroll_authority_changed", "enroll_unreachable", "enroll_stalled",
    "enroll_exchange_failed", "over_socket", "over_ssh", "over_link", "over_quic", "over_ws",
    "over_iroh", "beside_old", "hello_deadline", "answered_old", "answered_two", "end_old",
    "end_nonsense",
];
/// The phases one attempt passes on its way to a usable inventory.
#[rustfmt::skip]
const READY: [&str; 7] = [
    "dial_started", "dial_connected", "hello_sent", "hello_received", "hello_accepted",
    "topology_received", "topology_applied",
];

/// The fixture processes every successful lane must seal: the fresh app and
/// its ticketless relaunch. The direct journey and the `OpenCode` restart both
/// run both.
pub(crate) const fn required_prefixes() -> &'static [&'static str] {
    &["", "resume-"]
}

/// One trace row: exactly these fields, each once.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
    pub connection: u64,
    pub attempt: u64,
    pub elapsed_ms: u64,
    pub process_elapsed_ms: u64,
    pub phase: String,
}

/// Parse and check one row. Errors are fixed labels, never row contents.
pub(crate) fn row(line: &str) -> Result<Row> {
    let row: Option<Row> = serde_json::from_str(line).ok();
    let row = row.context("malformed diagnostic row")?;
    let identified = row.connection > 0 && row.attempt > 0;
    ensure!(identified, "invalid diagnostic identity");
    ensure!(PHASES.contains(&&*row.phase), "unexpected diagnostic phase");
    Ok(row)
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct Summary {
    pub events: usize,
    pub attempts: usize,
    pub initial_deadlines: usize,
    pub ready_attempts: usize,
    pub ready_after_initial_deadline: bool,
    pub enrollment_failures: usize,
    pub enrollment_deadlines: usize,
}

/// A complete, ordered trace; with `ready`, one that certifies a clean run:
/// a usable inventory, no enrollment failure, and raw input injected only
/// after readiness on its own attempt, never refused.
pub(crate) fn validate_trace(data: &[u8], ready: bool) -> Result<Summary> {
    let whole = data.ends_with(b"\n");
    ensure!(whole, "empty trace or partial diagnostic tail");
    let text = std::str::from_utf8(data).context("invalid diagnostic encoding")?;
    let rows = text.lines().map(row).collect::<Result<Vec<_>>>()?;
    let mut attempts: HashMap<_, (u64, BTreeSet<&str>)> = HashMap::new();
    let mut summary = Summary::default();
    let mut process = 0;
    for row in &rows {
        let ordered = row.process_elapsed_ms >= process;
        ensure!(ordered, "nonmonotonic diagnostic process time");
        process = row.process_elapsed_ms;
        let (elapsed, phases) = attempts.entry((row.connection, row.attempt)).or_default();
        let ordered = row.elapsed_ms >= *elapsed;
        ensure!(ordered, "nonmonotonic diagnostic attempt time");
        *elapsed = row.elapsed_ms;
        match (row.phase == "attempt_started", phases.is_empty()) {
            (true, false) => bail!("duplicate diagnostic attempt start"),
            (false, true) => bail!("missing diagnostic attempt start"),
            _ => {}
        }
        phases.insert(&row.phase);
        let deadlines = summary.initial_deadlines > 0;
        match &*row.phase {
            "initial_deadline" => summary.initial_deadlines += 1,
            "enroll_failed" => summary.enrollment_failures += 1,
            "enroll_deadline" => summary.enrollment_deadlines += 1,
            "topology_applied" => summary.ready_after_initial_deadline |= deadlines,
            _ => {}
        }
    }
    summary.events = rows.len();
    summary.attempts = attempts.len();
    let usable = |(_, phases): &&(u64, BTreeSet<&str>)| READY.iter().all(|p| phases.contains(p));
    summary.ready_attempts = attempts.values().filter(usable).count();
    if ready {
        let usable = summary.ready_attempts > 0;
        ensure!(usable, "missing usable inventory diagnostic phases");
        if summary.enrollment_failures > 0 {
            bail!("enrollment failure cannot be erased by later inventory");
        }
        validate_input_sequence(&rows)?;
    }
    Ok(summary)
}

/// Over protocol 2 only pairing writes rows, so the relaunch may be empty.
/// The app's own report proves protocol 2, ready before input, no refused
/// input, and the program's answer. Not recorded, and so not proved here: the
/// steps of the connection itself, which are dialling, `TLS` and the
/// `WebSocket` upgrade, the greeting, the first records, a deadline, a lost
/// connection and a changed path. Once it writes them, ask for them here.
pub(crate) fn validate_trace_two(data: &[u8], prefix: &str, ready: bool) -> Result<Summary> {
    if data.is_empty() && prefix == "resume-" {
        return Ok(Summary::default());
    }
    let summary = validate_trace(data, false)?;
    if ready && prefix.is_empty() {
        let paired = String::from_utf8_lossy(data).contains("\"enroll_succeeded\"");
        ensure!(paired, "missing the pairing's diagnostic phases");
    }
    let failures = summary.enrollment_failures + summary.enrollment_deadlines;
    ensure!(
        !ready || failures == 0,
        "enrollment failure in a run that reported"
    );
    Ok(summary)
}

fn validate_input_sequence(rows: &[Row]) -> Result<()> {
    let (mut ready, mut injected) = (BTreeSet::new(), 0);
    for row in rows {
        let key = (row.connection, row.attempt);
        match &*row.phase {
            "input_ready" => drop(ready.insert(key)),
            "input_refused" => bail!("refused raw input cannot certify clean success"),
            "input_injected" if ready.contains(&key) => injected += 1,
            "input_injected" => bail!("raw input preceded readiness on its attempt"),
            _ => {}
        }
    }
    ensure!(injected > 0, "missing injected raw input diagnostic phases");
    Ok(())
}

/// The sealed producer's receipt: the only proof no whole write was lost.
pub(crate) fn validate_completion(data: &[u8], events: usize) -> Result<()> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Completion {
        complete: bool,
        failed: bool,
        events: usize,
    }
    let status: Option<Completion> = serde_json::from_slice(data).ok();
    let status = status.context("malformed capture completion")?;
    let sealed = status.complete && !status.failed;
    ensure!(sealed, "connection capture unfinished or lost events");
    let counted = status.events == events;
    ensure!(counted, "capture completion event count mismatch");
    Ok(())
}

/// Whether a live, possibly unfinished trace has a whole row in which the
/// app applied a topology: its connection is ready. Never a validation.
pub(crate) fn topology_applied(data: &[u8]) -> bool {
    let whole = data
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(&[][..], |end| &data[..end]);
    let text = String::from_utf8_lossy(whole);
    text.lines()
        .filter_map(|line| row(line).ok())
        .any(|row| row.phase == "topology_applied")
}

pub(crate) fn sha256(data: &[u8]) -> String {
    let hex = |mut out: String, byte: &u8| {
        let _ = write!(out, "{byte:02x}");
        out
    };
    Sha256::digest(data).iter().fold(String::new(), hex)
}

impl Lane {
    /// Ask the app to seal its trace, once per process, before owned teardown.
    pub(crate) fn finish_connection_diagnostics(&mut self) -> Result<()> {
        let prefix = self.diagnostic_prefixes.last().copied();
        let launched = (self.documents.clone(), self.diagnostic_pid, prefix);
        let (Some(documents), Some(pid), Some(prefix)) = launched else {
            return Ok(());
        };
        // One state-changing request: never retry an uncertain lifecycle step.
        if !self.diagnostic_sealed.insert(prefix) {
            return Ok(());
        }
        let stem = format!("{prefix}rune-connection-diagnostics");
        // A sealed preparation failure has no consumer to acknowledge
        // backgrounding; preservation still validates its seal.
        let reported = self.diagnostic_reports.contains(prefix);
        if !reported && self.preparation_failure_sealed(prefix, &stem) {
            return Ok(());
        }
        // Written after sealing returns, so termination cannot cut cleanup.
        let background = documents.join("rune-background.json");
        if self.failure_evidence_requested {
            // Keep the original inode, unread until shutdown quiesces it.
            self.stage_failure_background()?;
        }
        remove(&background)?;
        copy_private(&documents.join(format!("{stem}.finish")), b"")?;
        self.show_home()?;
        let status = documents.join(format!("{stem}.status.json"));
        let sealed = "no sealed connection capture receipt before termination";
        self.await_scene_report(&status, pid, sealed)?;
        let acknowledged = "no post-seal native background acknowledgement";
        self.await_scene_report(&background, pid, acknowledged)?;
        Ok(())
    }

    /// The app's report is exactly a sealed preparation failure.
    pub(crate) fn preparation_failure_sealed(&self, prefix: &str, stem: &str) -> bool {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Failure {
            schema: u64,
            error: String,
            preparation_failed: bool,
        }
        let status = format!("{stem}.status.json");
        let documents = self.documents.as_ref();
        let sealed = documents.is_some_and(|d| d.join(&status).is_file());
        let report = self.out.join(format!("{prefix}rune-qualification.json"));
        let report = fs::read(report).unwrap_or_default();
        let report: Option<Failure> = serde_json::from_slice(&report).ok();
        let failed = |r: Failure| r.schema == 1 && r.preparation_failed && !r.error.is_empty();
        sealed && report.is_some_and(failed)
    }

    /// Copy each trace once, only after owned terminate/shutdown, retaining
    /// malformed bytes too; receipt each in connection-diagnostics.json.
    pub(crate) fn preserve_connection_diagnostics(
        &mut self,
        only: Option<&[&'static str]>,
        quiescent: bool,
    ) -> Result<Value> {
        for prefix in only.map_or_else(|| self.diagnostic_prefixes.clone(), <[_]>::to_vec) {
            if self.diagnostic_receipts.contains_key(prefix) {
                continue;
            }
            let name = format!("{prefix}rune-connection-diagnostics.jsonl");
            let mut receipt = json!({"file": name, "status": "invalid", "quiescent": quiescent});
            match self.retain_trace(prefix, &name, quiescent, &mut receipt) {
                Ok(()) => receipt["status"] = "retained".into(),
                Err(error) if error.is::<std::io::Error>() => {
                    receipt["error"] = "diagnostic read or exclusive copy failed".into();
                }
                Err(error) => receipt["error"] = error.to_string().into(),
            }
            self.diagnostic_receipts.insert(prefix, receipt);
        }
        let files: Vec<_> = self.diagnostic_receipts.values().collect();
        let status = json!({ "files": files });
        let written = serde_json::to_string_pretty(&status)? + "\n";
        fs::write(self.out.join("connection-diagnostics.json"), written)?;
        Ok(status)
    }

    fn retain_trace(&self, prefix: &str, name: &str, quiet: bool, row: &mut Value) -> Result<()> {
        let documents = self.documents.as_ref();
        let documents = documents.context("diagnostic container unavailable")?;
        let keep = |name: &str| -> Result<Vec<u8>> {
            let data = fs::read(documents.join(name))?;
            copy_private(&self.out.join(name), &data)?;
            Ok(data)
        };
        let data = keep(name)?;
        let stem = name.trim_end_matches(".jsonl");
        let pending = format!("{stem}.status.pending");
        let is_pending = documents.join(&pending).is_file();
        if is_pending {
            keep(&pending)?;
            row["pending_completion_file"] = pending.into();
        }
        let completion_file = format!("{stem}.status.json");
        let completion = keep(&completion_file)?;
        row["completion_file"] = completion_file.into();
        row["completion_sha256"] = sha256(&completion).into();
        row["sha256"] = sha256(&data).into();
        let reported = self.diagnostic_reports.contains(prefix);
        let summary = if self.line_two {
            validate_trace_two(&data, prefix, reported)?
        } else {
            validate_trace(&data, reported)?
        };
        if let (Some(fields), Value::Object(more)) = (row.as_object_mut(), json!(summary)) {
            fields.extend(more);
        }
        validate_completion(&completion, summary.events)?;
        ensure!(!is_pending, "capture completion still pending");
        ensure!(quiet, "diagnostic producer not quiescent");
        Ok(())
    }

    pub(crate) fn require_connection_diagnostics(&self) -> Result<()> {
        if self.diagnostic_prefixes != required_prefixes() {
            bail!("connection diagnostics did not cover both fixture processes");
        }
        let receipt = |prefix: &str| self.diagnostic_receipts.get(prefix);
        let retained = |&prefix: &&str| receipt(prefix).is_some_and(|r| r["status"] == "retained");
        if !self.diagnostic_prefixes.iter().all(retained) {
            bail!("connection diagnostics incomplete; see connection-diagnostics.json");
        }
        if self.opencode_bin.is_some() {
            // The OpenCode journey deliberately never injects a terminal
            // InputKey. Both sealed traces must still prove that their own
            // enrolled connection reached usable inventory.
            for prefix in required_prefixes() {
                ensure!(
                    receipt(prefix).is_some_and(|row| {
                        row["ready_attempts"]
                            .as_u64()
                            .is_some_and(|count| count > 0)
                            && row["enrollment_failures"].as_u64() == Some(0)
                    }),
                    "OpenCode connection {prefix:?} never proved usable paired inventory"
                );
            }
        }
        Ok(())
    }

    /// Best-effort evidence of a failure's screen and app log.
    pub(crate) fn failure_screenshot(&mut self) {
        let Some(udid) = self.udid.clone() else {
            return;
        };
        let path = text(&self.out.join("ios-native-failure.png"));
        let _ = self.simctl(&["io", &udid, "screenshot", &path]);
        let predicate = "eventMessage CONTAINS \"sh.phux.rune.ios\"";
        #[rustfmt::skip]
        let log = [
            "spawn", &udid, "log", "show", "--last", "1m", "--style", "compact",
            "--predicate", predicate,
        ];
        let _ = self.simctl(&log);
    }

    /// Seal, stop the server, then capture and delete the owned simulator;
    /// cleanup.json keeps every owned-resource failure.
    pub(crate) fn cleanup(&mut self) -> Result<()> {
        let mut errors = Vec::new();
        if self.finish_connection_diagnostics().is_err() {
            let error = "diagnostic finalization failed; see command and capture receipts";
            errors.push(error.to_owned());
        }
        if let Err(error) = self.stop_server() {
            errors.push(format!("server cleanup: {error:#}"));
        }
        if let Some(mut journey) = self.journey.take()
            && let Err(error) = journey.stop()
        {
            errors.push(format!("OpenCode cleanup: {error:#}"));
        }
        self.failure_evidence_requested |= !errors.is_empty();
        if let Some(udid) = self.udid.clone() {
            self.cleanup_simulator(&udid, &mut errors);
        }
        let record = json!({ "errors": errors }).to_string() + "\n";
        fs::write(self.out.join("cleanup.json"), record)?;
        match errors.join("; ") {
            errors if errors.is_empty() => Ok(()),
            errors => bail!("owned simulator cleanup failed: {errors}"),
        }
    }

    /// Shutdown quiesces the writer; then copy, then delete by exact UDID.
    fn cleanup_simulator(&mut self, udid: &str, errors: &mut Vec<String>) {
        let shutdown = self.simctl_with(&["shutdown", udid], 60, 1);
        let quiescent = shutdown.is_ok();
        if let Err(error) = shutdown {
            errors.push(format!("shutdown {udid}: {error:#}"));
        }
        match self.preserve_connection_diagnostics(None, quiescent) {
            Ok(status) => {
                let mut files = status["files"].as_array().into_iter().flatten();
                let invalid = files.any(|receipt| receipt["status"] != "retained");
                self.failure_evidence_requested |= invalid;
            }
            Err(_) => errors.push("diagnostic receipt could not be written".to_owned()),
        }
        // Retention never replaces the original error, nor skips deletion.
        let capture = self.failure_evidence_requested || !errors.is_empty();
        if capture && self.preserve_failure_evidence(quiescent).is_err() {
            let error = "UNVALIDATED native failure evidence could not be retained";
            errors.push(error.to_owned());
        }
        if let Err(error) = self.simctl_with(&["delete", udid], 60, 1) {
            errors.push(format!("delete {udid}: {error:#}"));
        }
    }

    /// `input_ready:true` before the first `InputKey` send, per process.
    pub(crate) fn input_order(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for (prefix, label) in [("", ""), ("resume-", " resume")] {
            let trace = format!("{prefix}rune-connection-diagnostics.jsonl");
            if let Ok(text) = fs::read_to_string(self.out.join(trace)) {
                let label = format!("{}{label}", self.transport);
                lines.extend(super::reports::input_order_lines(&label, &text));
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_requires_the_fresh_and_relaunched_processes() {
        assert_eq!(required_prefixes(), &["", "resume-"]);
    }
}
