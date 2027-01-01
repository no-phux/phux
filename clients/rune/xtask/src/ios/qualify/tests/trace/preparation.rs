//! A failure before the app has a connection: what its report says for the sealed trace.

use super::*;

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
        &fixture.out("blood-qualification.json"),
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
    assert_eq!(first["connected_attempts"], 0);
    assert!(error(validate_trace(data.as_bytes(), true)).contains("missing connected dial"));
    let both = error(fixture.lane.require_connection_diagnostics());
    assert!(both.contains("both fixture processes"));
}

#[test]
fn shortcut_requires_the_exact_post_seal_failure_report() {
    let fixture = diagnostics_lane();
    let stem = "blood-connection-diagnostics";
    let report = fixture.out("blood-qualification.json");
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
            &fixture.out("blood-qualification.json"),
            &preparation_failure(),
        );
        let stem = fixture.documents().join("blood-connection-diagnostics");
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
