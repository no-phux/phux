//! The supervised run: teardown order, which failure wins and the evidence record.

use std::fs;

use serde_json::json;

use super::super::capture::DIRECTORY;
use super::super::lane::Lane;
use super::super::supervise;
use super::{Fixture, Reply, UDID, error, read, trace, write};

fn plain() -> Fixture {
    Fixture::cooperative(|args, app| app(args))
}

fn finished_run(prefixes_traces: &[(&'static str, String)]) -> Fixture {
    let mut fixture = plain();
    fixture.lane.diagnostic_prefixes = prefixes_traces.iter().map(|(p, _)| *p).collect();
    for (index, (prefix, data)) in prefixes_traces.iter().enumerate() {
        fixture.lane.diagnostic_reports.insert(prefix);
        let stem = fixture
            .documents()
            .join(format!("{prefix}blood-connection-diagnostics"));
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
    let mut fixture = finished_run(&[("", trace(true)), ("resume-", trace(false))]);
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
    assert_eq!(simctl[1][..4], ["spawn", UDID, "log", "show"]);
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
            .join("blood-connection-diagnostics.jsonl"),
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
fn cleanup_failure_still_fails_a_successful_run_and_preserves_native_failure() {
    let mut fixture = finished_run(&[("", trace(true)), ("resume-", trace(false))]);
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
    let mut fixture = plain();
    fixture.lane.line_two = true;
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
