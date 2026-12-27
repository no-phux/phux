//! What a run against a 2.0 server leaves of its connection.

use super::super::super::diagnostics::{validate_trace, validate_trace_two};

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
