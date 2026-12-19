//! The bounded `OpenCode` failure chronology: the strict receipt budget, the
//! signed first-send budget, wall-clock independence, sanitized stage/call
//! evidence, and the pre/post-screenshot ordering under `supervise`.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::super::lane::{Lane, Stalled};
use super::super::opencode::failure::{Expired, FILE, Outcome, Wait};
use super::super::opencode::{Call, Fixture as OpenCode};
use super::super::supervise;
use super::{Fixture, Reply, WALL_UNIX_MS, alive, error, ok, read, trace, write};

fn wait_at(started: i64) -> Wait {
    Wait::new(started, started + 90_000, 90.0, Outcome::Timeout)
}

/// The app's live connection trace, with its topology applied.
fn connect(documents: &Path) {
    fs::write(
        documents.join("rune-connection-diagnostics.jsonl"),
        trace(false),
    )
    .unwrap();
}

fn answer(argv: &[String]) -> Reply {
    alive(argv).unwrap_or_else(ok)
}

/// Record the before-screenshot file for a lane and return it.
fn before(fixture: &mut Fixture) -> Value {
    fixture.lane.opencode_bin = Some("/unused/opencode".into());
    fixture.lane.record_opencode_failure_before_screenshot();
    read(&fixture.out(FILE))
}

fn stage_document(documents: &Path, stage: &Value) {
    write(&documents.join("rune-opencode-stage.json"), stage);
}

fn with_stage(stage: &Value, wait: Wait) -> Fixture {
    let mut fixture = Fixture::launched(answer);
    fixture.lane.opencode_receipt_wait = Some(wait);
    stage_document(&fixture.documents(), stage);
    fixture
}

#[test]
fn the_receipt_budget_times_out_at_ninety_monotonic_seconds() {
    let mut fixture = Fixture::launched(answer);
    connect(&fixture.documents());
    let message = error(fixture.lane.wait_for_opencode_receipt(42));
    assert!(
        message.starts_with("native OpenCode journey wrote no receipt"),
        "{message}"
    );
    assert_eq!(fixture.now.get(), 90.0);
    let chronology = before(&mut fixture);
    let wait = &chronology["receipt_wait"];
    assert_eq!(wait["budget_ms"], json!(90_000));
    assert_eq!(wait["elapsed_monotonic_ms"], json!(90_000));
    assert_eq!(wait["outcome"], json!("timeout"));
    assert_eq!(wait["wall_clock_stepped_back"], json!(false));
}

#[test]
fn the_journey_budget_starts_when_the_app_connects_under_an_overall_cap() {
    let at = |connected, now| Expired::at(10.0, connected, now);
    assert_eq!(at(None, 219.5), None);
    assert_eq!(at(None, 220.0), Some(Expired::NeverConnected));
    assert_eq!(at(Some(80.0), 169.5), None);
    assert_eq!(at(Some(80.0), 170.0), Some(Expired::Journey));
    assert_eq!(at(Some(150.0), 220.0), Some(Expired::Cap));
}

#[test]
fn a_slow_connection_does_not_spend_the_journey_budget() {
    let mut fixture = Fixture::new(|documents| {
        let mut polls = 0;
        move |argv: &[String]| {
            if let Some(reply) = alive(argv) {
                polls += 1;
                // A trace row still being written is not a connection.
                if polls == 100 {
                    let partial = trace(false);
                    let partial = partial.trim_end_matches('\n');
                    fs::write(documents.join("rune-connection-diagnostics.jsonl"), partial)
                        .unwrap();
                }
                if polls == 120 {
                    connect(&documents);
                }
                return reply;
            }
            ok()
        }
    })
    .launch();
    let message = error(fixture.lane.wait_for_opencode_receipt(42));
    assert!(
        message.contains("journey budget ran out after the app connected"),
        "{message}"
    );
    // Seen on the poll after the 120th liveness check, at 60 s.
    assert_eq!(fixture.now.get(), 150.0);
    let wait = &before(&mut fixture)["receipt_wait"];
    assert_eq!(wait["connected_unix_ms"], json!(WALL_UNIX_MS));
    let never = error(Fixture::launched(answer).lane.wait_for_opencode_receipt(42));
    assert!(
        never.contains("never connected within the 210 s overall cap"),
        "{never}"
    );
}

#[test]
fn a_receipt_before_the_budget_returns_at_eighty_nine_and_a_half_seconds() {
    let mut fixture = Fixture::new(|documents| {
        let mut polls = 0;
        move |argv: &[String]| {
            if let Some(reply) = alive(argv) {
                polls += 1;
                if polls == 179 {
                    write(&documents.join("rune-opencode.json"), &json!({"schema": 1}));
                }
                return reply;
            }
            ok()
        }
    })
    .launch();
    let receipt = fixture.lane.wait_for_opencode_receipt(42).unwrap();
    assert_eq!(receipt["schema"], json!(1));
    assert_eq!(fixture.now.get(), 89.5);
}

#[test]
fn an_exited_app_is_reported_before_the_late_deadline_check() {
    let mut fixture = Fixture::new(|_| {
        let mut polls = 0;
        move |argv: &[String]| {
            if let Some(reply) = alive(argv) {
                polls += 1;
                if polls == 181 {
                    return Reply::Out(String::new());
                }
                return reply;
            }
            ok()
        }
    })
    .launch();
    let message = error(fixture.lane.wait_for_opencode_receipt(42));
    assert!(message.contains("native app PID 42 exited"), "{message}");
    let chronology = before(&mut fixture);
    assert_eq!(
        chronology["receipt_wait"]["outcome"],
        json!("liveness_check_failed")
    );
}

/// A launched lane whose `/bin/ps` liveness query `query` answers.
fn with_process_query(query: impl FnMut() -> anyhow::Result<bool> + 'static) -> Fixture {
    let mut fixture = Fixture::launched(answer);
    let mut query = query;
    fixture.lane.host.exec = Box::new(move |argv, _, _, _, _| {
        if argv.first().is_some_and(|arg| arg == "/bin/ps") {
            return query();
        }
        Ok(true)
    });
    fixture
}

#[test]
fn a_stalled_process_query_keeps_its_error_and_never_claims_an_exit() {
    let mut fixture =
        with_process_query(|| Err(Stalled("synthetic process query stall".into()).into()));
    let result = fixture.lane.wait_for_opencode_receipt(42);
    assert!(
        matches!(&result, Err(error) if error.is::<Stalled>()),
        "{result:?}"
    );
    let chronology = before(&mut fixture);
    let wait = &chronology["receipt_wait"];
    assert_eq!(wait["outcome"], json!("liveness_check_failed"));
    assert_ne!(wait["outcome"], json!("process_exited"));
    assert_eq!(
        chronology["before_screenshot"]["model_calls"],
        json!({"status": "unavailable", "count": null})
    );
    let text = fs::read_to_string(fixture.out(FILE)).unwrap();
    assert!(!text.contains("process_exited"), "{text}");
}

#[test]
fn a_nonzero_process_query_is_not_confirmed_as_an_exit() {
    let mut fixture = with_process_query(|| Ok(false));
    let result = fixture.lane.wait_for_opencode_receipt(42);
    assert!(result.is_err(), "{result:?}");
    let chronology = before(&mut fixture);
    assert_eq!(
        chronology["receipt_wait"]["outcome"],
        json!("liveness_check_failed")
    );
}

/// A 90s wait whose host wall clock steps by `step` mid-wait.
fn stepped(step: i64) -> Fixture {
    let wall = Rc::new(Cell::new(WALL_UNIX_MS));
    let clock = Rc::clone(&wall);
    let mut fixture = Fixture::new_with_wall(
        |_| {
            let mut polls = 0;
            move |argv: &[String]| {
                if let Some(reply) = alive(argv) {
                    polls += 1;
                    if polls == 30 {
                        clock.set(WALL_UNIX_MS + step);
                    }
                    return reply;
                }
                ok()
            }
        },
        &wall,
    )
    .launch();
    connect(&fixture.documents());
    let _ = fixture.lane.wait_for_opencode_receipt(42);
    fixture
}

#[test]
fn host_wall_steps_cannot_move_the_monotonic_deadline() {
    let mut forward = stepped(3_600_000);
    assert_eq!(forward.now.get(), 90.0);
    let chronology = before(&mut forward);
    assert_eq!(
        chronology["receipt_wait"]["elapsed_monotonic_ms"],
        json!(90_000)
    );
    assert_eq!(
        chronology["receipt_wait"]["wall_clock_stepped_back"],
        json!(false)
    );

    let mut backward = stepped(-5_000);
    assert_eq!(backward.now.get(), 90.0);
    let chronology = before(&mut backward);
    assert_eq!(
        chronology["receipt_wait"]["elapsed_monotonic_ms"],
        json!(90_000)
    );
    assert_eq!(
        chronology["receipt_wait"]["wall_clock_stepped_back"],
        json!(true)
    );
}

#[test]
fn a_failure_before_the_first_send_has_no_first_send_budget() {
    let stage = json!({"schema": 1, "stage": "sessions", "frames": 7,
        "stage_entered_unix_ms": WALL_UNIX_MS});
    let mut fixture = with_stage(&stage, wait_at(WALL_UNIX_MS));
    let chronology = before(&mut fixture);
    assert_eq!(
        chronology["first_send_budget"],
        json!({"status": "missing", "first_send_unix_ms": null,
            "remaining_budget_ms_at_first_send": null})
    );
    assert_eq!(
        chronology["before_screenshot"]["stage"]["status"],
        "present"
    );
}

#[test]
fn a_first_send_before_the_host_wait_keeps_its_signed_pre_wait_progress() {
    let first_send = WALL_UNIX_MS - 1_500;
    let stage = json!({"schema": 1, "stage": "reply", "frames": 1201,
        "stage_entered_unix_ms": WALL_UNIX_MS, "first_send_unix_ms": first_send});
    let mut fixture = with_stage(&stage, wait_at(WALL_UNIX_MS));
    let budget = &before(&mut fixture)["first_send_budget"];
    assert_eq!(budget["status"], json!("before_wait_start"));
    assert_eq!(budget["first_send_unix_ms"], json!(first_send));
    assert_eq!(budget["remaining_budget_ms_at_first_send"], json!(91_500));
}

#[test]
fn a_first_send_after_the_deadline_keeps_a_negative_signed_remainder() {
    let first_send = WALL_UNIX_MS + 90_500;
    let stage = json!({"schema": 1, "stage": "reply", "frames": 9,
        "stage_entered_unix_ms": first_send, "first_send_unix_ms": first_send});
    let mut fixture = with_stage(&stage, wait_at(WALL_UNIX_MS));
    let budget = &before(&mut fixture)["first_send_budget"];
    assert_eq!(budget["status"], json!("after_deadline"));
    assert_eq!(budget["remaining_budget_ms_at_first_send"], json!(-500));
}

fn poisoned() -> Arc<Mutex<Vec<Call>>> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::clone(&calls);
    let _ = std::thread::spawn(move || {
        let _guard = held.lock().unwrap();
        panic!("poison the model call log");
    })
    .join();
    calls
}

#[test]
fn poisoned_and_absent_call_logs_are_null_never_zero() {
    let mut fixture = Fixture::launched(answer);
    fixture.lane.journey = Some(OpenCode::for_call_count(poisoned()));
    let calls = before(&mut fixture)["before_screenshot"]["model_calls"].clone();
    assert_eq!(calls, json!({"status": "poisoned", "count": null}));

    let mut absent = Fixture::launched(answer);
    let calls = before(&mut absent)["before_screenshot"]["model_calls"].clone();
    assert_eq!(calls, json!({"status": "unavailable", "count": null}));
}

#[test]
fn a_poisoned_call_log_never_becomes_an_empty_model_failure() {
    let mut fixture = Fixture::launched(answer);
    fixture.lane.journey = Some(OpenCode::for_call_count(poisoned()));
    fixture.lane.retain_model_failure();
    assert!(!fixture.out("opencode-model-failure.json").exists());
}

#[test]
fn unallowlisted_stage_text_is_rejected_without_copying_it() {
    let secret = "ghp-CREDENTIAL-and-ses_HOST-LEAK";
    let cases = [
        json!({"schema": 1, "stage": secret, "frames": 1}),
        json!({"schema": 1, "stage": "reply", "frames": 1, "first_send_warning": secret}),
        json!({"schema": 1, "stage": "reply", "frames": 1, "extra": secret}),
    ];
    for stage in cases {
        let mut fixture = Fixture::launched(answer);
        stage_document(&fixture.documents(), &stage);
        let chronology = before(&mut fixture);
        assert_eq!(
            chronology["before_screenshot"]["stage"]["status"],
            json!("malformed"),
            "{stage}"
        );
        assert_eq!(
            chronology["before_screenshot"]["stage"]["stage"],
            Value::Null
        );
        let bytes = fs::read_to_string(fixture.out(FILE)).unwrap();
        assert!(!bytes.contains(secret), "{bytes}");
    }
}

/// A launched lane whose fake screenshot completes the app journey: the
/// stage moves to `stopWait`, one model call is recorded, the PNG is written
/// and a *valid* late receipt appears.
fn completes_during_screenshot(calls: &Arc<Mutex<Vec<Call>>>) -> Fixture {
    let documents = Rc::new(RefCell::new(PathBuf::new()));
    let docs = Rc::clone(&documents);
    let during = Arc::clone(calls);
    let fixture = Fixture::cooperative(move |argv, app| {
        let call: Vec<&str> = argv.iter().map(String::as_str).collect();
        let ["simctl", "io", _, "screenshot", path] = call.as_slice() else {
            return app(argv);
        };
        fs::write(path, b"png").unwrap();
        let documents = docs.borrow();
        stage_document(
            &documents,
            &json!({
                "schema": 1, "stage": "stopWait", "frames": 1350,
                "stage_entered_unix_ms": WALL_UNIX_MS + 20_000,
                "first_send_unix_ms": WALL_UNIX_MS + 88_000,
            }),
        );
        write(
            &documents.join("rune-opencode.json"),
            &json!({"schema": 1, "late": true}),
        );
        during.lock().unwrap().push(Call {
            prompt: String::new(),
            reply: String::new(),
            interrupted: false,
            question: false,
            answer: None,
            received_unix_ms: 0,
            responded_unix_ms: None,
        });
        ok()
    });
    *documents.borrow_mut() = fixture.documents();
    fixture
}

#[test]
fn a_failed_journey_records_pre_and_post_screenshot_without_replacing_the_error() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut fixture = completes_during_screenshot(&calls);
    fixture.lane.opencode_bin = Some("/unused/opencode".into());
    fixture.lane.journey = Some(OpenCode::for_call_count(Arc::clone(&calls)));
    fixture.lane.opencode_receipt_wait = Some(wait_at(WALL_UNIX_MS));
    fixture.lane.diagnostic_reports.insert("");
    fs::write(
        fixture
            .documents()
            .join("rune-connection-diagnostics.jsonl"),
        trace(true),
    )
    .unwrap();
    stage_document(
        &fixture.documents(),
        &json!({
            "schema": 1, "stage": "reply", "frames": 1201,
            "stage_entered_unix_ms": WALL_UNIX_MS,
            "first_send_unix_ms": WALL_UNIX_MS + 88_000,
        }),
    );

    let original =
        "native OpenCode journey wrote no receipt; last app stage reply after 1201 frames";
    let result = supervise(&mut fixture.lane, |_: &mut Lane| {
        anyhow::bail!("{original}")
    });
    assert_eq!(error(result), original);

    let chronology = read(&fixture.out(FILE));
    assert_eq!(chronology["schema"], json!(1));
    assert_eq!(chronology["status"], json!("UNVALIDATED"));
    assert_eq!(chronology["receipt_wait"]["outcome"], json!("timeout"));
    assert_eq!(
        chronology["first_send_budget"]["status"],
        json!("within_window")
    );
    assert_eq!(
        chronology["first_send_budget"]["remaining_budget_ms_at_first_send"],
        json!(2_000)
    );
    let seen = &chronology["before_screenshot"];
    assert_eq!(seen["stage"]["stage"], json!("reply"));
    assert_eq!(seen["stage"]["frames"], json!(1201));
    assert_eq!(seen["model_calls"], json!({"status": "ok", "count": 0}));
    let later = &chronology["after_screenshot"];
    assert_eq!(later["stage"]["stage"], json!("stopWait"));
    assert_eq!(later["stage"]["frames"], json!(1350));
    assert_eq!(later["model_calls"], json!({"status": "ok", "count": 1}));
    assert_eq!(later["screenshot_exists"], json!(true));
    assert!(
        later["captured_unix_ms"].as_i64() >= seen["captured_unix_ms"].as_i64(),
        "{chronology}"
    );
    // The late, valid receipt in the container was never adopted.
    assert!(!fixture.out("rune-opencode.json").exists());
    assert_eq!(fixture.verbs().last().map(String::as_str), Some("delete"));
}

#[test]
fn a_non_opencode_lane_writes_no_chronology() {
    let mut fixture = Fixture::launched(answer);
    fixture.lane.diagnostic_reports.insert("");
    fs::write(
        fixture
            .documents()
            .join("rune-connection-diagnostics.jsonl"),
        trace(true),
    )
    .unwrap();
    let result = supervise(&mut fixture.lane, |_: &mut Lane| {
        anyhow::bail!("original terminal failure")
    });
    assert_eq!(error(result), "original terminal failure");
    assert!(!fixture.out(FILE).exists());
    assert_eq!(fixture.verbs().last().map(String::as_str), Some("delete"));
    assert!(
        fixture
            .simctl()
            .iter()
            .any(|argv| argv[0] == "io" && argv[3].ends_with("ios-native-failure.png"))
    );
}
