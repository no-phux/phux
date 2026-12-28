//! The supervised run: teardown order, which failure wins, the printed
//! input order, the evidence record, and the shipped glass probe.

use std::fs;

use serde_json::json;

use super::super::capture::DIRECTORY;
use super::super::lane::Lane;
use super::super::supervise;
use super::flow::{is, plain};
use super::{Fixture, Reply, UDID, error, read, row, trace, write};

fn input_lines(fixture: &Fixture, data: &str) -> Vec<String> {
    fs::write(fixture.out("rune-connection-diagnostics.jsonl"), data).unwrap();
    fixture.lane.input_order()
}

#[test]
fn input_ready_is_printed_before_the_first_input_key() {
    let fixture = plain();
    let lines = input_lines(&fixture, &trace(true));
    assert_eq!(
        lines,
        [
            "quic: input_ready input_ready:true elapsed_ms=8 process_elapsed_ms=8",
            "quic: input_injected InputKey elapsed_ms=9 process_elapsed_ms=9",
        ]
    );
    fs::write(
        fixture.out("resume-rune-connection-diagnostics.jsonl"),
        trace(true),
    )
    .unwrap();
    assert_eq!(
        fixture.lane.input_order()[3],
        "quic resume: input_injected InputKey elapsed_ms=9 process_elapsed_ms=9"
    );
}

#[test]
fn input_order_is_not_printed_without_a_later_injection() {
    let fixture = plain();
    let ready = trace(false) + &row(1, 1, 8, 8, "input_ready") + "\n";
    assert!(input_lines(&fixture, &ready).is_empty());
    let other_attempt = ready + &row(1, 2, 9, 9, "input_injected") + "\n";
    assert!(input_lines(&fixture, &other_attempt).is_empty());
    assert!(input_lines(&fixture, "{malformed\n").is_empty());
}

#[test]
fn all_establishment_stages_can_interleave_without_becoming_input() {
    let fixture = plain();
    let mut data = trace(false) + &row(1, 1, 8, 8, "input_ready") + "\n";
    for (at, phase) in (9..).zip([
        "ws_resolve",
        "tls_sign_started",
        "path_changed",
        "probe_deadline",
    ]) {
        data += &(row(1, 1, at, at, phase) + "\n");
    }
    assert!(input_lines(&fixture, &data).is_empty());
    data += &(row(1, 1, 13, 13, "input_injected") + "\n");
    assert_eq!(
        input_lines(&fixture, &data)[1],
        "quic: input_injected InputKey elapsed_ms=13 process_elapsed_ms=13"
    );
}

/// Both processes reported, with sealed traces the app finishes on request.
fn finished_run(prefixes_traces: &[(&'static str, String)]) -> Fixture {
    let mut fixture = plain();
    fixture.lane.diagnostic_prefixes = prefixes_traces.iter().map(|(p, _)| *p).collect();
    for (index, (prefix, data)) in prefixes_traces.iter().enumerate() {
        fixture.lane.diagnostic_reports.insert(prefix);
        let stem = fixture
            .documents()
            .join(format!("{prefix}rune-connection-diagnostics"));
        fs::write(stem.with_extension("jsonl"), data).unwrap();
        // An earlier process was sealed before its relaunch.
        if index + 1 < prefixes_traces.len() {
            let events = data.lines().count();
            write(
                &stem.with_extension("status.json"),
                &json!({"complete": true, "failed": false, "events": events}),
            );
        }
    }
    fixture
}

#[allow(clippy::unnecessary_wraps, reason = "the shape of a supervised body")]
fn succeed(_: &mut Lane) -> anyhow::Result<()> {
    Ok(())
}

fn fail(_: &mut Lane) -> anyhow::Result<()> {
    anyhow::bail!("original initial-budget failure")
}

#[test]
fn a_clean_run_seals_both_processes_then_deletes_the_simulator() {
    let mut fixture = finished_run(&[("", trace(true)), ("resume-", trace(true))]);
    supervise(&mut fixture.lane, succeed).unwrap();
    assert_eq!(fixture.verbs(), ["launch", "shutdown", "delete"]);
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
    assert!(!fixture.out(DIRECTORY).exists());
}

#[test]
fn failed_qualification_still_captures_failure_and_cleans_owned_resources() {
    let mut fixture = finished_run(&[("", trace(true))]);
    assert_eq!(
        error(supervise(&mut fixture.lane, fail)),
        "original initial-budget failure"
    );
    let simctl = fixture.simctl();
    assert_eq!(simctl[0][..2], ["io", UDID]);
    assert!(simctl[0][3].ends_with("ios-native-failure.png"));
    assert!(is(&simctl[1], &["spawn", UDID, "log", "show"]));
    assert_eq!(simctl.last().unwrap(), &["delete", UDID]);
    assert!(fixture.out("cleanup.json").is_file());
    assert_eq!(
        read(&fixture.out(DIRECTORY).join("receipt.json"))["status"],
        "UNVALIDATED"
    );
}

#[test]
fn original_app_failure_dominates_missing_diagnostics_and_cleanup() {
    let mut fixture = finished_run(&[("", String::new())]);
    fs::remove_file(
        fixture
            .documents()
            .join("rune-connection-diagnostics.jsonl"),
    )
    .unwrap();
    fixture.lane.diagnostic_reports.clear();
    assert_eq!(
        error(supervise(&mut fixture.lane, fail)),
        "original initial-budget failure"
    );
    assert_eq!(fixture.simctl().last().unwrap(), &["delete", UDID]);
    let status = read(&fixture.out("connection-diagnostics.json"));
    assert!(
        status["files"]
            .as_array()
            .unwrap()
            .iter()
            .all(|file| file["status"] == "invalid")
    );
}

#[test]
fn successful_reports_with_missing_diagnostics_fail_closed_after_cleanup() {
    let mut fixture = finished_run(&[("", trace(true))]);
    assert!(error(supervise(&mut fixture.lane, succeed)).contains("both fixture processes"));
    assert_eq!(read(&fixture.out("cleanup.json")), json!({"errors": []}));
    assert_eq!(fixture.simctl().last().unwrap(), &["delete", UDID]);
}

#[test]
fn driver_cannot_finish_success_with_inventory_only_input_evidence() {
    let mut fixture = finished_run(&[("", trace(false)), ("resume-", trace(false))]);
    assert!(error(supervise(&mut fixture.lane, succeed)).contains("diagnostics incomplete"));
    assert!(fixture.out(DIRECTORY).join("receipt.json").is_file());
}

#[test]
fn opencode_requires_usable_inventory_without_injecting_a_terminal_key() {
    let incomplete = row(1, 1, 0, 0, "attempt_started") + "\n";
    for (first, resumed, passes) in [
        (trace(false), trace(false), true),
        (incomplete.clone(), trace(false), false),
        (
            trace(false) + &row(1, 1, 8, 8, "enroll_failed") + "\n",
            trace(false),
            false,
        ),
        (trace(false), incomplete, false),
    ] {
        let mut fixture = finished_run(&[("", first), ("resume-", resumed)]);
        // The OpenCode UI receipt is not a terminal report; do not use its
        // raw-key criteria or require a terminal resume.
        fixture.lane.diagnostic_reports.clear();
        fixture.lane.opencode_bin = Some("/unused/opencode".into());
        let result = supervise(&mut fixture.lane, succeed);
        if passes {
            result.unwrap();
        } else {
            assert!(error(result).contains("usable paired inventory"));
        }
        assert_eq!(fixture.verbs(), ["launch", "shutdown", "delete"]);
    }
}

#[test]
fn cleanup_failure_still_fails_a_successful_run_and_preserves_native_failure() {
    let mut fixture = finished_run(&[("", trace(true)), ("resume-", trace(true))]);
    let mut shutdown = Some(Reply::Stall);
    let inner = std::mem::replace(
        &mut fixture.lane.host.exec,
        Box::new(|_, _, _, _, _| Ok(true)),
    );
    let mut inner = inner;
    fixture.lane.host.exec = Box::new(move |argv, env, secs, out, err| {
        if argv.get(2).is_some_and(|verb| verb == "shutdown") && shutdown.take().is_some() {
            return Err(super::super::lane::Stalled("shutdown".into()).into());
        }
        inner(argv, env, secs, out, err)
    });
    assert!(
        error(supervise(&mut fixture.lane, succeed)).contains("owned simulator cleanup failed")
    );
    let receipt = read(&fixture.out(DIRECTORY).join("receipt.json"));
    assert_eq!(receipt["quiescent"], false);
}

#[test]
fn receipt_write_error_during_teardown_cannot_replace_first_failure() {
    use std::os::unix::fs::PermissionsExt as _;
    if nix::unistd::geteuid().is_root() {
        return;
    }
    let mut fixture = finished_run(&[("", trace(true))]);
    let out = fixture.lane.out.clone();
    let body = move |_: &mut Lane| -> anyhow::Result<()> {
        fs::set_permissions(&out, fs::Permissions::from_mode(0o500))?;
        anyhow::bail!("first app failure")
    };
    let result = supervise(&mut fixture.lane, body);
    fs::set_permissions(&fixture.lane.out, fs::Permissions::from_mode(0o700)).unwrap();
    // Not even a command's evidence can be written, so teardown fails too.
    assert_eq!(error(result), "first app failure");
}

#[test]
fn evidence_names_the_served_binary_and_the_input_proof() {
    let fixture = plain();
    fs::write(&fixture.lane.phux, "inert phux").unwrap();
    let (report, resumed) = (json!({"initial": true}), json!({"resumed": true}));
    fixture.lane.write_evidence(&report, &resumed, 42).unwrap();
    let evidence = read(&fixture.out("evidence.json"));
    assert_eq!(
        (evidence["schema"].clone(), evidence["app_pid"].clone()),
        (json!(1), json!(42))
    );
    assert_eq!(
        (
            evidence["report"].clone(),
            evidence["resumed_report"].clone()
        ),
        (report, resumed)
    );
    assert_eq!(
        evidence["phux_sha256"],
        super::super::diagnostics::sha256(b"inert phux")
    );
    assert!(
        evidence["input_proof"]
            .as_str()
            .unwrap()
            .contains("paired QUIC")
    );
}

/// The shipped glass probe, executed on the host with inert adapters
/// (Swift needs Xcode; no `UIKit` or simulator is involved).
#[cfg(target_os = "macos")]
#[test]
fn actual_probe_waits_for_every_previous_control_not_only_back() {
    let source =
        fs::read_to_string(crate::paths::ios().join("Sources/QualificationGlass.swift")).unwrap();
    let head = "    func record(isTwo: @autoclosure () throws -> Bool) throws {";
    let (_, method) = source.split_once(head).unwrap();
    let (method, _) = method.split_once("\n}").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.swift");
    fs::write(&main, format!("{PROBE_HEAD}{head}{method}{PROBE_TAIL}")).unwrap();
    let mut swiftc = std::process::Command::new("/usr/bin/xcrun");
    swiftc.args([
        "--sdk",
        "macosx",
        "swiftc",
        "-swift-version",
        "6",
        "-warnings-as-errors",
    ]);
    swiftc.arg(&main).arg("-o").arg(dir.path().join("probe"));
    let compiled = swiftc
        .env_clear()
        .envs(apple_environment())
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let ran = std::process::Command::new(dir.path().join("probe"))
        .output()
        .unwrap();
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
}

/// The host environment without phux's, through the repository's Apple
/// toolchain script.
#[cfg(target_os = "macos")]
fn apple_environment() -> Vec<(String, String)> {
    let script = crate::paths::repo().join("dev/lib/apple-toolchain-env.sh");
    let mut bash = std::process::Command::new("/bin/bash");
    bash.args(["-ec", "source \"$1\"; env -0", "apple-env"])
        .arg(&script)
        .env_clear();
    bash.envs(std::env::vars().filter(|(k, _)| !k.starts_with("PHUX_")))
        .env("TMPDIR", "/tmp");
    let output = bash.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let pairs = text.split('\0').filter_map(|item| item.split_once('='));
    pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

#[cfg(target_os = "macos")]
const PROBE_HEAD: &str = r#"
import Foundation
final class Surface { var glassEvidence: [[String: Any]] = [] }
final class Probe {
    var before: [[String: Any]]?
    var recorded = false
    var probe: Probe { self }
    var surface: Surface? = Surface()
    var writes = 0
    func write(_ report: [String: Any], name: String) throws {
        precondition(name == "rune-glass.json")
        precondition(report["tapped"] as? String == "phone-back")
        writes += 1
    }
"#;

#[cfg(target_os = "macos")]
const PROBE_TAIL: &str = r#"
    func frame() throws { try record(isTwo: false) }
}
func controls(_ ids: [String]) -> [[String: Any]] { ids.map { ["id": $0] } }
let top = ["phone-back", "phone-more"]
let sessions = ["phone-session-new", "phone-navigation-close"]
let probe = Probe()
probe.before = controls(top)
// A moving drawer can uncover each old control in turn. None is ready,
// including the observed frame where Back is gone but More remains.
for remaining in [top] + top.map({ [$0] }) {
    probe.surface!.glassEvidence = controls(sessions + remaining)
    try probe.frame()
    precondition(!probe.recorded && probe.writes == 0,
                 "a partly covered top bar is not Sessions readiness")
}
for incomplete in [[], ["phone-session-new"], ["phone-navigation-close"]] {
    probe.surface!.glassEvidence = controls(incomplete)
    try probe.frame()
    precondition(!probe.recorded && probe.writes == 0,
                 "the dock and Done must both be present")
}
probe.surface!.glassEvidence = controls(sessions)
try probe.frame()
precondition(probe.recorded && probe.writes == 1)
try probe.frame()
precondition(probe.writes == 1, "readiness is published once")
let two = Probe()
two.before = controls(["phone-back", "phone-inbox"])
two.surface!.glassEvidence = controls(["phone-inbox", "phone-navigation-close"])
try two.record(isTwo: true)
precondition(!two.recorded && two.writes == 0)
two.surface!.glassEvidence = controls(["phone-navigation-close"])
try two.record(isTwo: true)
precondition(two.recorded && two.writes == 1)
"#;
