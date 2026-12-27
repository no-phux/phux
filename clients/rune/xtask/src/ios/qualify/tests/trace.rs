//! The connection trace: validation, sealing and retention.

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use serde_json::{Value, json};

use super::super::diagnostics::{PHASES, row as parse_row, validate_trace, validate_trace_two};
use super::{Fixture, error, ok, read, row, trace, write};

/// Both fixture processes launched and reported, each with a sealed trace.
fn diagnostics_lane() -> Fixture {
    let mut fixture = Fixture::launched(|_| ok());
    fixture.lane.diagnostic_prefixes = vec!["", "resume-"];
    fixture.lane.diagnostic_reports = ["", "resume-"].into();
    for prefix in ["", "resume-"] {
        seed(&fixture, prefix, &trace(true), 11);
    }
    fixture
}

fn seed(fixture: &Fixture, prefix: &str, data: &str, events: usize) {
    let stem = fixture
        .documents()
        .join(format!("{prefix}rune-connection-diagnostics"));
    fs::write(stem.with_extension("jsonl"), data).unwrap();
    let sealed = json!({"complete": true, "failed": false, "events": events});
    write(&stem.with_extension("status.json"), &sealed);
}

fn files(status: &Value) -> Vec<Value> {
    status["files"].as_array().unwrap().clone()
}

fn statuses(status: &Value) -> Vec<String> {
    files(status)
        .iter()
        .map(|f| f["status"].as_str().unwrap().to_owned())
        .collect()
}

fn rows(phases: &[&str]) -> String {
    let rows = (0..)
        .zip(phases)
        .map(|(at, phase)| row(1, 1, at, at, phase) + "\n");
    rows.collect()
}

#[test]
fn real_phase_chain_and_allowlists_stay_aligned() {
    let summary = validate_trace(trace(true).as_bytes(), true).unwrap();
    assert_eq!(summary.ready_attempts, 1);
    let bridge = crate::paths::ios().join("bridge/src/diagnostics.rs");
    let source = fs::read_to_string(bridge).unwrap();
    let (_, literal) = source.split_once("const PHASES: &[&str] = &[").unwrap();
    let (literal, _) = literal.split_once("];").unwrap();
    let quoted = regex::Regex::new(r#""([a-z_]+)""#).unwrap();
    let mut found: Vec<&str> = quoted
        .captures_iter(literal)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    found.sort_unstable();
    found.dedup();
    let mut phases = PHASES.to_vec();
    phases.sort_unstable();
    assert_eq!(found, phases);
}

#[test]
fn establishment_stages_do_not_claim_inventory_or_input_readiness() {
    #[rustfmt::skip]
    let data = rows(&["attempt_started", "dial_plan_started", "dial_plan_ready", "ws_resolve",
        "ws_tcp_connect", "ws_tls_config", "ws_tls_handshake", "tls_sign_started",
        "tls_sign_returned", "ws_upgrade", "ws_upgraded"]);
    assert_eq!(
        validate_trace(data.as_bytes(), false)
            .unwrap()
            .ready_attempts,
        0
    );
    assert!(error(validate_trace(data.as_bytes(), true)).contains("missing usable inventory"));
}

#[test]
fn unknown_duplicate_wrong_type_and_nonmonotonic_rows_are_rejected() {
    let first: Value = serde_json::from_str(&row(1, 1, 0, 0, "attempt_started")).unwrap();
    let variants = [
        ("phase", json!("private-phase-sentinel")),
        ("endpoint", json!("private-sentinel")),
        ("attempt", json!(true)),
        ("elapsed_ms", json!(-1)),
        ("connection", json!(0)),
        ("attempt", json!(0)),
        ("phase", json!([])),
        ("elapsed_ms", json!(1.5)),
    ];
    for (field, value) in variants {
        let mut bad = first.clone();
        bad[field] = value;
        let result = validate_trace(format!("{bad}\n").as_bytes(), false);
        let message = error(result);
        assert!(!message.contains("sentinel"), "{message}");
    }
    let doubled = trace(false) + &trace(false);
    assert!(validate_trace(doubled.as_bytes(), false).is_err());
    let duplicate = row(1, 1, 0, 0, "attempt_started").replacen('}', ",\"attempt\":2}", 1);
    assert!(parse_row(&duplicate).is_err());
    let late = row(1, 1, 5, 5, "attempt_started") + "\n" + &row(1, 1, 4, 6, "dial_started") + "\n";
    assert!(error(validate_trace(late.as_bytes(), false)).contains("attempt time"));
    let early =
        row(1, 1, 0, 5, "attempt_started") + "\n" + &row(2, 1, 0, 4, "attempt_started") + "\n";
    assert!(error(validate_trace(early.as_bytes(), false)).contains("process time"));
    let orphan = row(1, 1, 0, 0, "dial_started") + "\n";
    assert!(error(validate_trace(orphan.as_bytes(), false)).contains("missing diagnostic attempt"));
    let head = row(1, 1, 0, 0, "attempt_started") + "\n";
    assert!(error(validate_trace(head.as_bytes(), true)).contains("missing usable inventory"));
    for partial in ["", "{}", "\u{ff}\n"] {
        assert!(
            validate_trace(partial.as_bytes(), false).is_err(),
            "{partial:?}"
        );
    }
    assert!(validate_trace(&trace(false).as_bytes()[..10], false).is_err());
}

#[test]
fn a_later_consumer_cannot_erase_an_enrollment_failure() {
    let mut data =
        row(1, 1, 0, 0, "attempt_started") + "\n" + &row(1, 1, 1, 1, "enroll_failed") + "\n";
    for (at, line) in (0..).zip(trace(false).lines()) {
        let mut event: Value = serde_json::from_str(line).unwrap();
        event["connection"] = 2.into();
        event["process_elapsed_ms"] = (at + 2).into();
        writeln!(data, "{event}").unwrap();
    }
    assert_eq!(
        validate_trace(data.as_bytes(), false)
            .unwrap()
            .enrollment_failures,
        1
    );
    assert!(error(validate_trace(data.as_bytes(), true)).contains("cannot be erased"));
}

fn with_input(events: &[(&str, u64, u64)]) -> String {
    let mut data = trace(false);
    for (index, (phase, connection, attempt)) in (8..).zip(events) {
        data += &(row(*connection, *attempt, index, index, phase) + "\n");
    }
    data
}

#[test]
fn success_rejects_absent_pre_ready_wrong_attempt_and_refused_input() {
    let variants: [&[(&str, u64, u64)]; 6] = [
        &[],
        &[("input_injected", 1, 1)],
        &[
            ("input_injected", 1, 1),
            ("input_ready", 1, 1),
            ("input_injected", 1, 1),
        ],
        &[
            ("input_refused", 1, 1),
            ("input_ready", 1, 1),
            ("input_injected", 1, 1),
        ],
        &[
            ("input_ready", 1, 1),
            ("attempt_started", 2, 1),
            ("input_injected", 2, 1),
        ],
        &[
            ("input_ready", 1, 1),
            ("attempt_started", 1, 2),
            ("input_injected", 1, 2),
        ],
    ];
    for events in variants {
        let data = with_input(events);
        validate_trace(data.as_bytes(), false).unwrap(); // Failure capture stays available.
        assert!(validate_trace(data.as_bytes(), true).is_err(), "{events:?}");
    }
}

#[test]
fn same_attempt_readiness_covers_command_and_enter_with_equal_times() {
    let mut data = trace(false);
    for phase in [
        "input_ready",
        "input_injected",
        "nudge_requested",
        "input_injected",
    ] {
        data += &(row(1, 1, 12, 12, phase) + "\n");
    }
    assert_eq!(validate_trace(data.as_bytes(), true).unwrap().events, 12);
}

#[test]
fn only_initial_and_resumed_traces_are_copied_once_and_receipted() {
    let mut fixture = diagnostics_lane();
    fs::write(
        fixture.documents().join("preferences.json"),
        "private-preferences-sentinel",
    )
    .unwrap();
    let status = fixture
        .lane
        .preserve_connection_diagnostics(None, true)
        .unwrap();
    fixture.lane.require_connection_diagnostics().unwrap();
    assert_eq!(statuses(&status), ["retained", "retained"]);
    // Two traces, two completions, and the receipt.
    assert_eq!(fs::read_dir(&fixture.lane.out).unwrap().count(), 5);
    for file in files(&status) {
        let copy = fixture.out(file["file"].as_str().unwrap());
        assert_eq!(fs::read_to_string(&copy).unwrap(), trace(true));
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(file["events"], 11);
    }
    // Never overwritten, even if the producer path changes later.
    let source = fixture
        .documents()
        .join("rune-connection-diagnostics.jsonl");
    fs::write(source, "changed\n").unwrap();
    assert_eq!(
        fixture
            .lane
            .preserve_connection_diagnostics(None, true)
            .unwrap(),
        status
    );
    let copy = fixture.out("rune-connection-diagnostics.jsonl");
    assert_eq!(fs::read_to_string(copy).unwrap(), trace(true));
}

#[test]
fn missing_or_malformed_trace_cannot_claim_diagnostic_success() {
    let truncated = trace(false).trim_end().to_owned();
    for data in [None, Some(""), Some("{}"), Some("{}\n"), Some(&*truncated)] {
        let mut fixture = diagnostics_lane();
        let source = fixture
            .documents()
            .join("rune-connection-diagnostics.jsonl");
        fs::remove_file(&source).unwrap();
        if let Some(data) = data {
            fs::write(&source, data).unwrap();
        }
        let status = fixture
            .lane
            .preserve_connection_diagnostics(None, true)
            .unwrap();
        assert_eq!(statuses(&status)[0], "invalid");
        let failed = error(fixture.lane.require_connection_diagnostics());
        assert!(failed.contains("diagnostics incomplete"));
    }
}

#[test]
fn no_clobber_and_nonquiescent_capture_are_invalid() {
    let mut fixture = diagnostics_lane();
    let retained = fixture.out("rune-connection-diagnostics.jsonl");
    fs::write(&retained, "original-sentinel").unwrap();
    let status = fixture
        .lane
        .preserve_connection_diagnostics(None, false)
        .unwrap();
    assert_eq!(fs::read_to_string(&retained).unwrap(), "original-sentinel");
    assert_eq!(statuses(&status), ["invalid", "invalid"]);
    assert_eq!(files(&status)[1]["quiescent"], false);
    assert!(fixture.lane.require_connection_diagnostics().is_err());
}

#[test]
fn sticky_lost_write_receipt_rejects_valid_prefix_and_later_recovery() {
    for recovered in [true, false] {
        let fixture = diagnostics_lane();
        // Both stay usable prefixes: only the sealed receipt exposes a lost write.
        let events = if recovered {
            let mut data: String = trace(false)
                .lines()
                .take(6)
                .map(|l| l.to_owned() + "\n")
                .collect();
            for (at, line) in (6..).zip(trace(true).lines()) {
                let mut event: Value = serde_json::from_str(line).unwrap();
                event["connection"] = 2.into();
                event["process_elapsed_ms"] = at.into();
                writeln!(data, "{event}").unwrap();
            }
            fs::write(
                fixture
                    .documents()
                    .join("rune-connection-diagnostics.jsonl"),
                data,
            )
            .unwrap();
            17
        } else {
            11
        };
        let lost = json!({"complete": true, "failed": true, "events": events});
        write(
            &fixture
                .documents()
                .join("rune-connection-diagnostics.status.json"),
            &lost,
        );
        let mut fixture = fixture;
        let status = fixture
            .lane
            .preserve_connection_diagnostics(None, true)
            .unwrap();
        let first = &files(&status)[0];
        assert_eq!(first["status"], "invalid");
        assert!(first["error"].as_str().unwrap().contains("lost events"));
        assert!(
            fixture
                .out("rune-connection-diagnostics.status.json")
                .is_file()
        );
        assert!(fixture.lane.require_connection_diagnostics().is_err());
    }
}

#[test]
fn missing_malformed_duplicate_or_mismatched_completion_is_invalid() {
    let variants = [
        None,
        Some(""),
        Some("{}"),
        Some(r#"{"complete":true,"failed":false,"events":7}"#),
        Some(r#"{"complete":true,"failed":false,"events":11,"events":11}"#),
        Some(r#"{"complete":true,"failed":false,"events":11,"extra":1}"#),
        Some(r#"{"complete":1,"failed":false,"events":11}"#),
    ];
    for data in variants {
        let mut fixture = diagnostics_lane();
        let path = fixture
            .documents()
            .join("rune-connection-diagnostics.status.json");
        fs::remove_file(&path).unwrap();
        if let Some(data) = data {
            fs::write(&path, data).unwrap();
        }
        let status = fixture
            .lane
            .preserve_connection_diagnostics(None, true)
            .unwrap();
        assert_eq!(statuses(&status)[0], "invalid", "{data:?}");
        assert!(fixture.lane.require_connection_diagnostics().is_err());
    }
}

#[test]
fn pending_completion_is_retained_and_never_certifies_capture() {
    let mut fixture = diagnostics_lane();
    let pending = "rune-connection-diagnostics.status.pending";
    fs::write(fixture.documents().join(pending), "{\"complete\":").unwrap();
    let status = fixture
        .lane
        .preserve_connection_diagnostics(None, true)
        .unwrap();
    assert_eq!(
        fs::read_to_string(fixture.out(pending)).unwrap(),
        "{\"complete\":"
    );
    let first = &files(&status)[0];
    assert_eq!(first["status"], "invalid");
    assert_eq!(first["pending_completion_file"], pending);
    assert!(fixture.lane.require_connection_diagnostics().is_err());
}

#[test]
fn exclusive_copy_failure_returns_invalid_status_without_raw_details() {
    if nix::unistd::geteuid().is_root() {
        return; // Permission bits do not bind root.
    }
    let mut fixture = diagnostics_lane();
    for entry in fs::read_dir(fixture.documents()).unwrap() {
        fs::set_permissions(entry.unwrap().path(), fs::Permissions::from_mode(0o000)).unwrap();
    }
    fs::set_permissions(&fixture.lane.out, fs::Permissions::from_mode(0o500)).unwrap();
    let raised = fixture.lane.preserve_connection_diagnostics(None, true);
    fs::set_permissions(&fixture.lane.out, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(raised.is_err());
    let receipts: Vec<_> = fixture.lane.diagnostic_receipts.values().collect();
    assert_eq!(receipts.len(), 2);
    for receipt in receipts {
        assert_eq!(receipt["status"], "invalid");
        assert_eq!(receipt["error"], "diagnostic read or exclusive copy failed");
        assert!(
            !receipt
                .to_string()
                .contains(&*fixture.root.to_string_lossy())
        );
    }
}

#[test]
fn final_background_handshake_is_once_before_owned_shutdown() {
    let mut fixture = Fixture::cooperative(|argv, app| app(argv));
    fixture.lane.diagnostic_reports.insert("");
    seed(&fixture, "", &trace(true), 11);
    // The cooperative app seals only a trace whose finish request exists.
    fs::remove_file(
        fixture
            .documents()
            .join("rune-connection-diagnostics.status.json"),
    )
    .unwrap();
    fixture.lane.finish_connection_diagnostics().unwrap();
    fixture.lane.finish_connection_diagnostics().unwrap();
    fixture.lane.cleanup().unwrap();
    let simctl = fixture.simctl();
    let verbs: Vec<_> = simctl.iter().map(|argv| argv[0].as_str()).collect();
    assert_eq!(verbs, ["launch", "shutdown", "delete"]);
    assert!(simctl.iter().all(|argv| argv[1] == super::UDID));
    assert_eq!(simctl[0][2], "com.apple.springboard");
    let status = read(&fixture.out("connection-diagnostics.json"));
    assert_eq!(statuses(&status), ["retained"]);
    fixture.lane.diagnostic_prefixes.push("resume-");
    assert!(fixture.lane.require_connection_diagnostics().is_err());
}

fn preparation_failure() -> Value {
    json!({"schema": 1, "error": "original sanitized failure", "preparation_failed": true})
}

#[test]
fn preparation_failure_report_acknowledges_the_seal_without_a_consumer() {
    let mut fixture = Fixture::launched(|argv| {
        assert!(
            argv[0] != "simctl",
            "no competing background transition: {argv:?}"
        );
        ok()
    });
    #[rustfmt::skip]
    let phases = ["attempt_started", "enroll_runtime", "enroll_validate", "enroll_plan",
        "enroll_prepare", "enroll_connect", "enroll_read", "enroll_deadline", "enroll_failed"];
    let data = rows(&phases);
    seed(&fixture, "", &data, phases.len());
    write(
        &fixture.out("rune-qualification.json"),
        &preparation_failure(),
    );
    fixture.lane.finish_connection_diagnostics().unwrap();
    let status = fixture
        .lane
        .preserve_connection_diagnostics(None, true)
        .unwrap();
    let first = &files(&status)[0];
    assert_eq!(first["status"], "retained");
    assert_eq!(
        (
            first["enrollment_failures"].clone(),
            first["enrollment_deadlines"].clone()
        ),
        (json!(1), json!(1))
    );
    assert_eq!(first["ready_attempts"], 0);
    assert!(error(validate_trace(data.as_bytes(), true)).contains("missing usable inventory"));
    let both = error(fixture.lane.require_connection_diagnostics());
    assert!(both.contains("both fixture processes"));
}

#[test]
fn shortcut_requires_the_exact_post_seal_failure_report() {
    let fixture = diagnostics_lane();
    let stem = "rune-connection-diagnostics";
    let report = fixture.out("rune-qualification.json");
    let variants = [
        json!({}),
        json!({"schema": 1, "error": "", "preparation_failed": true}),
        json!({"schema": true, "error": "failure", "preparation_failed": true}),
        json!({"schema": 1, "error": "failure", "preparation_failed": 1}),
        json!({"schema": 1, "error": "failure", "preparation_failed": true, "frames": 1}),
    ];
    for value in variants {
        write(&report, &value);
        assert!(
            !fixture.lane.preparation_failure_sealed("", stem),
            "{value}"
        );
    }
    let doubled =
        r#"{"schema":1,"error":"failure","preparation_failed":true,"preparation_failed":true}"#;
    fs::write(&report, doubled).unwrap();
    assert!(!fixture.lane.preparation_failure_sealed("", stem));
    fs::write(
        &report,
        r#"{"schema":1,"error":"failure","preparation_failed":true}"#,
    )
    .unwrap();
    assert!(fixture.lane.preparation_failure_sealed("", stem));
    fs::remove_file(fixture.documents().join(format!("{stem}.status.json"))).unwrap();
    assert!(!fixture.lane.preparation_failure_sealed("", stem));
}

#[test]
fn preparation_shortcut_never_bypasses_success_or_invalid_completion() {
    for (successful, pending, lost) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut fixture = Fixture::cooperative(|argv, app| app(argv));
        seed(&fixture, "", &trace(true), 11);
        if successful {
            fixture.lane.diagnostic_reports.insert("");
        }
        write(
            &fixture.out("rune-qualification.json"),
            &preparation_failure(),
        );
        let stem = fixture.documents().join("rune-connection-diagnostics");
        if pending {
            fs::write(stem.with_extension("status.pending"), "{\"complete\":").unwrap();
        }
        if lost {
            let lost = json!({"complete": true, "failed": true, "events": 11});
            write(&stem.with_extension("status.json"), &lost);
        }
        fixture.lane.finish_connection_diagnostics().unwrap();
        assert_eq!(fixture.simctl().len(), usize::from(successful));
        if !successful {
            let status = fixture
                .lane
                .preserve_connection_diagnostics(None, true)
                .unwrap();
            assert_eq!(statuses(&status), ["invalid"]);
        }
    }
}

#[test]
fn over_protocol_2_pairing_is_proved_and_only_the_relaunch_may_be_empty() {
    let rows = |phases: &[&str]| {
        phases.iter().fold(String::new(), |rows, phase| {
            rows + &format!(
                "{{\"connection\":1,\"attempt\":1,\"elapsed_ms\":1,\"process_elapsed_ms\":1,\"phase\":\"{phase}\"}}\n"
            )
        })
    };
    let two = |data: &str, prefix| validate_trace_two(data.as_bytes(), prefix, true).is_ok();
    let paired = rows(&["attempt_started", "enroll_succeeded"]);
    assert!(two(&paired, ""));
    assert!(two("", "resume-"));
    assert!(!two("", ""));
    assert!(!two(&rows(&["attempt_started"]), ""));
    assert!(!two(paired.trim_end(), ""), "a cut trace");
    for fault in ["enroll_failed", "enroll_deadline"] {
        let failed = rows(&["attempt_started", fault, "enroll_succeeded"]);
        assert!(!two(&failed, ""), "{fault}");
    }
    assert!(
        validate_trace(paired.as_bytes(), true).is_err(),
        "1.x wants more"
    );
}
