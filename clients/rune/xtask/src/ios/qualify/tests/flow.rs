//! Driving the app: report collection, the OS lifecycle cycle, the glass
//! step, the identity relaunch, and the supervised run around them.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use serde_json::{Value, json};

use super::super::lane::{BUNDLE_ID, MARKER};
use super::super::reports::{GLASS_SIGNAL, INPUT_GATE};
use super::{
    App, CHALLENGE, Fixture, Reply, UDID, error, lifecycle, paired_evidence, publish, read, trace,
    write,
};

/// A launched lane with the cooperative app, `hook` intercepting first.
pub(super) fn running(
    mut hook: impl FnMut(&[String], &std::path::Path) -> Option<Reply> + 'static,
) -> Fixture {
    let documents: Rc<RefCell<PathBuf>> = Rc::default();
    let docs = documents.clone();
    let fixture = Fixture::cooperative(move |argv, app: &mut App| {
        let docs = docs.borrow().clone();
        hook(argv, &docs).unwrap_or_else(|| app(argv))
    });
    *documents.borrow_mut() = fixture.documents();
    fixture
}

pub(super) fn plain() -> Fixture {
    running(|_, _| None)
}

pub(super) fn is(argv: &[String], call: &[&str]) -> bool {
    argv.len() >= call.len() && argv.iter().zip(call).all(|(a, b)| a == b)
}

fn springboard(argv: &[String]) -> bool {
    is(argv, &["simctl", "launch", UDID, "com.apple.springboard"])
}

fn foreground(argv: &[String]) -> bool {
    is(argv, &["simctl", "launch", UDID, BUNDLE_ID])
}

fn names(fixture: &Fixture) -> Vec<String> {
    let entries = fs::read_dir(&fixture.lane.out).unwrap();
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.retain(|name| !name.starts_with("command-"));
    names.sort();
    names
}

#[test]
fn finalization_recovers_when_home_stalls_after_the_app_sealed() {
    let mut stalled = false;
    let mut fixture = Fixture::cooperative(move |argv, app| {
        let reply = app(argv);
        if springboard(argv) && !stalled {
            stalled = true;
            return Reply::Stall;
        }
        reply
    });
    let path = fixture
        .documents()
        .join("rune-connection-diagnostics.jsonl");
    fs::write(path, trace(true)).unwrap();
    fixture.lane.cleanup().unwrap();
    let calls = fixture.simctl();
    assert_eq!(calls[0], calls[1]);
    assert_eq!(calls[1][2], "com.apple.springboard");
    let receipt = read(&fixture.out("connection-diagnostics.json"));
    assert_eq!(receipt["files"][0]["status"], "retained");
    assert_eq!(
        read(&fixture.out("command-001.timing.json"))["succeeded"],
        false
    );
}

/// The app comes forward, but the command that asked for it hangs.
#[test]
fn a_hung_foreground_command_is_tried_once_more() {
    for stalls in [1, 2] {
        let mut left = stalls;
        let mut fixture = Fixture::cooperative(move |argv, app| {
            let reply = app(argv);
            if foreground(argv) && left > 0 {
                left -= 1;
                return Reply::Stall;
            }
            reply
        });
        let documents = fixture.documents();
        let cycled = fixture.lane.cycle_scene(&documents, 42, "");
        assert_eq!(cycled.is_ok(), stalls == 1, "{cycled:?}");
        let calls = fixture.simctl();
        let asked = calls.iter().filter(|argv| argv[2] == BUNDLE_ID).count();
        assert_eq!(asked, 2);
    }
}

#[test]
fn report_collection_copies_evidence_and_checks_process_after_dwell() {
    let mut fixture = plain();
    publish(&fixture.documents(), MARKER);
    let (_, report) = paired_evidence(MARKER);
    assert_eq!(fixture.lane.collect_report(42, false).unwrap(), report);
    #[rustfmt::skip]
    let expected = ["ios-native.png", "ios-system-keyboard.png", "rune-background.json",
        "rune-foreground.json", "rune-lifecycle.json", "rune-qualification.json", "rune-tree.json"];
    assert_eq!(names(&fixture), expected);
    assert!(
        !fixture
            .verbs()
            .iter()
            .any(|verb| verb == "get_app_container")
    );
    let liveness = fixture
        .calls
        .borrow()
        .iter()
        .filter(|argv| argv[0] == "/bin/ps")
        .count();
    assert!(liveness >= 3, "{liveness}");
    // The native screenshot follows a 3s dwell after the cycle.
    assert!(fixture.now.get() >= 3.0);
    assert!(fixture.lane.diagnostic_reports.contains(""));
}

#[test]
fn collect_report_requires_the_prelaunch_container() {
    let mut fixture = plain();
    fixture.lane.documents = None;
    assert!(error(fixture.lane.collect_report(42, false)).contains("not resolved before launch"));
    assert!(fixture.calls.borrow().is_empty());
}

#[test]
fn collector_accepts_current_resumed_pair_and_keeps_dwell_checks() {
    let mut fixture = plain();
    publish(&fixture.documents(), &format!("{MARKER}_RESUMED"));
    fixture.lane.collect_report(42, true).unwrap();
    for name in [
        "resume-rune-qualification.json",
        "resume-rune-tree.json",
        "resume-ios-native.png",
        "resume-rune-lifecycle.json",
    ] {
        assert!(fixture.out(name).is_file(), "{name}");
    }
    assert!(fixture.lane.diagnostic_reports.contains("resume-"));
}

#[test]
fn collector_rejects_the_other_phases_pair() {
    for (published, resumed) in [
        (MARKER.to_owned(), true),
        (format!("{MARKER}_RESUMED"), false),
    ] {
        let mut fixture = plain();
        publish(&fixture.documents(), &published);
        assert!(fixture.lane.collect_report(42, resumed).is_err());
        assert!(!fixture.verbs().iter().any(|verb| verb == "launch"));
    }
    // A valid resumed report cannot certify an initial-phase tree.
    let mut fixture = plain();
    let (_, report) = paired_evidence(&format!("{MARKER}_RESUMED"));
    let (tree, _) = paired_evidence(MARKER);
    write(
        &fixture.documents().join("rune-qualification.json"),
        &report,
    );
    write(&fixture.documents().join("rune-tree.json"), &tree);
    assert!(fixture.lane.collect_report(42, true).is_err());
}

#[test]
fn invalid_published_report_fails_before_capture_or_lifecycle() {
    for (field, bad) in [
        ("input_ready", json!(false)),
        ("input_refusals", json!(1)),
        ("input_ready", json!(null)),
    ] {
        let mut fixture = plain();
        publish(&fixture.documents(), MARKER);
        let path = fixture.documents().join("rune-qualification.json");
        let mut report = read(&path);
        report[field] = bad;
        write(&path, &report);
        assert!(fixture.lane.collect_report(42, false).is_err());
        assert!(fixture.simctl().is_empty(), "no screenshot or lifecycle");
        assert!(
            fixture.out("rune-qualification.json").is_file(),
            "the failure is kept"
        );
    }
}

#[test]
fn live_report_cannot_make_session_only_tree_ready() {
    let mut fixture = plain();
    publish(&fixture.documents(), MARKER);
    let tree = json!({"role": "window", "children": [{"role": "label", "name": super::super::reports::SESSION}]});
    write(&fixture.documents().join("rune-tree.json"), &tree);
    assert!(fixture.lane.collect_report(42, false).is_err());
    assert!(fixture.simctl().is_empty());
}

#[test]
fn missing_or_truncated_tree_file_fails_without_recapture() {
    for tree in [None, Some("{\"role\": \"window\"")] {
        let mut fixture = plain();
        publish(&fixture.documents(), MARKER);
        let path = fixture.documents().join("rune-tree.json");
        fs::remove_file(&path).unwrap();
        if let Some(tree) = tree {
            fs::write(&path, tree).unwrap();
        }
        assert!(fixture.lane.collect_report(42, false).is_err());
        assert!(fixture.simctl().is_empty());
    }
}

#[test]
fn a_report_written_during_a_slow_liveness_check_is_collected() {
    let mut published = false;
    let mut fixture = running(move |argv, documents| {
        if argv[0] == "/bin/ps" && !published {
            published = true;
            publish(documents, MARKER);
        }
        None
    });
    fixture.lane.collect_report(42, false).unwrap();
}

#[test]
fn a_shown_frame_that_never_became_input_ready_is_named() {
    let mut fixture = plain();
    let gate = json!({"schema": 1, "frame_shown": true, "input_ready": false});
    write(&fixture.documents().join(INPUT_GATE), &gate);
    let message = error(fixture.lane.collect_report(42, false));
    assert!(
        message
            .contains("within 90s; a terminal frame was shown but input_ready never became true")
    );
    assert!(fixture.now.get() >= 90.0);
}

#[test]
fn other_timeouts_keep_the_original_message() {
    for gate in [
        None,
        Some(json!({"frame_shown": false, "input_ready": false})),
        Some(json!({"frame_shown": true, "input_ready": true})),
    ] {
        let mut fixture = plain();
        if let Some(gate) = gate {
            write(&fixture.documents().join(INPUT_GATE), &gate);
        }
        let message = error(fixture.lane.collect_report(42, false));
        assert!(
            message.ends_with("native qualification report not written within 90s"),
            "{message}"
        );
    }
}

fn cycle(fixture: &mut Fixture, prefix: &str) -> anyhow::Result<()> {
    let documents = fixture.documents();
    fixture.lane.cycle_scene(&documents, 42, prefix)
}

#[test]
fn cycle_uses_running_home_and_requires_fresh_receipts_for_each_process() {
    for prefix in ["", "resume-"] {
        let mut fixture = plain();
        for name in [
            "rune-background.json",
            "rune-foreground.json",
            "rune-lifecycle.json",
        ] {
            fs::write(fixture.documents().join(name), "stale").unwrap();
        }
        cycle(&mut fixture, prefix).unwrap();
        let launches: Vec<_> = fixture
            .simctl()
            .into_iter()
            .filter(|argv| argv[0] == "launch")
            .collect();
        assert_eq!(
            launches,
            [
                vec!["launch", UDID, "com.apple.springboard"],
                vec!["launch", UDID, BUNDLE_ID]
            ]
        );
        assert_eq!(
            read(&fixture.out(&format!("{prefix}rune-lifecycle.json"))),
            lifecycle()
        );
        assert!(
            fixture
                .out(&format!("{prefix}rune-background.json"))
                .is_file()
        );
    }
}

#[test]
fn home_without_real_background_acknowledgement_still_fails_within_existing_budget() {
    let mut fixture = running(|argv, _| springboard(argv).then(super::ok));
    fs::write(fixture.documents().join("rune-background.json"), "stale").unwrap();
    assert!(error(cycle(&mut fixture, "")).contains("did not acknowledge OS backgrounding"));
    assert!(fixture.now.get() <= 31.0);
    assert!(
        !fixture
            .simctl()
            .iter()
            .any(|argv| argv.get(2).is_some_and(|b| b == BUNDLE_ID))
    );
}

#[test]
fn a_stalled_home_launch_is_retried() {
    let mut stalled = false;
    let mut fixture = running(move |argv, _| {
        let stall = springboard(argv) && !stalled;
        stalled |= stall;
        stall.then_some(Reply::Stall)
    });
    cycle(&mut fixture, "").unwrap();
}

fn foreground_writes(input: Value, resumed: Option<Value>) -> Fixture {
    running(move |argv, documents| {
        if !foreground(argv) {
            return None;
        }
        write(&documents.join("rune-foreground.json"), &input);
        if let Some(resumed) = &resumed {
            write(&documents.join("rune-lifecycle.json"), resumed);
        }
        Some(super::ok())
    })
}

#[test]
fn foreground_input_must_acknowledge_this_cycle() {
    let other = "BBBBBBBB-BBBB-4CCC-8DDD-EEEEEEEEEEEE";
    for input in [
        json!({"schema": 1, "foreground_marker": other, "input_through_native": true}),
        json!({"schema": 1, "foreground_marker": CHALLENGE, "input_through_native": false}),
        json!({"schema": 1, "foreground_marker": CHALLENGE}),
    ] {
        let mut fixture = foreground_writes(input, Some(lifecycle()));
        assert!(cycle(&mut fixture, "").is_err());
        assert!(!fixture.out("rune-lifecycle.json").exists());
    }
}

#[test]
fn foreground_without_a_new_presented_frame_receipt_times_out() {
    let input = json!({"schema": 1, "foreground_marker": CHALLENGE, "input_through_native": true});
    let mut fixture = foreground_writes(input, None);
    assert!(
        error(cycle(&mut fixture, "")).contains("no presented frame with fresh post-resume output")
    );
}

#[test]
fn resume_still_requires_the_marker_and_an_advanced_presented_frame() {
    let input = json!({"schema": 1, "foreground_marker": CHALLENGE, "input_through_native": true});
    for (field, value) in [
        ("resumed_frames", json!(3)),
        ("marker_seen", json!(false)),
        ("background_frames", json!(4)),
    ] {
        let mut resumed = lifecycle();
        resumed[field] = value;
        let mut fixture = foreground_writes(input.clone(), Some(resumed));
        assert!(error(cycle(&mut fixture, "")).contains("did not resume the same live terminal"));
    }
}

#[test]
fn posts_the_signal_then_keeps_report_and_screenshot() {
    let mut fixture = plain();
    fixture.lane.qualify_glass(42).unwrap();
    assert_eq!(
        fixture.simctl()[0],
        ["spawn", UDID, "notifyutil", "-p", GLASS_SIGNAL]
    );
    assert!(fixture.out("rune-glass.json").is_file());
    assert!(fixture.out("ios-glass-sessions.png").is_file());
    assert!(fixture.now.get() >= 2.0);
}

#[test]
fn a_paste_counts_only_with_its_question_and_both_results() {
    let good = json!({"schema": 1, "line": "PASTE_ONE", "question": "Paste 2 lines?",
        "lines": "PASTE_TWO"});
    let paste = |written: Option<Value>| {
        let mut fixture = running(move |argv, documents| {
            let notify = is(argv, &["simctl", "spawn", UDID, "notifyutil"]);
            if let (true, Some(written)) = (notify, &written) {
                write(&documents.join("rune-paste.json"), written);
            }
            notify.then(super::ok)
        });
        let passed = fixture.lane.qualify_paste(42).is_ok();
        assert_eq!(passed, fixture.out("ios-paste.png").exists());
        passed
    };
    assert!(paste(Some(good.clone())));
    assert!(!paste(None));
    for field in ["line", "question", "lines"] {
        let mut less = good.clone();
        less[field] = Value::Null;
        assert!(!paste(Some(less)), "{field}");
    }
}

#[test]
fn an_invalid_or_missing_glass_report_fails_before_the_screenshot() {
    let mut glass = super::scene::glass();
    glass["sessions"] = json!([]);
    for written in [Some(glass), None] {
        let mut fixture = running(move |argv, documents| {
            let notify = is(argv, &["simctl", "spawn", UDID, "notifyutil"]);
            if let (true, Some(written)) = (notify, &written) {
                write(&documents.join("rune-glass.json"), written);
            }
            notify.then(super::ok)
        });
        assert!(fixture.lane.qualify_glass(42).is_err());
        assert!(!fixture.out("ios-glass-sessions.png").exists());
    }
}

/// After the initial process reported: its trace, sealed on request.
fn reported(hook: impl FnMut(&[String], &std::path::Path) -> Option<Reply> + 'static) -> Fixture {
    let mut fixture = running(hook);
    fixture.lane.diagnostic_reports.insert("");
    let trace_file = fixture
        .documents()
        .join("rune-connection-diagnostics.jsonl");
    fs::write(trace_file, trace(true)).unwrap();
    fixture
}

/// The relaunched app publishes `report` with the resumed tree.
fn relaunch(report: Value) -> impl FnMut(&[String], &std::path::Path) -> Option<Reply> {
    move |argv, documents| {
        if !argv.iter().any(|a| a == "--qualification-resume") {
            return None;
        }
        let (tree, _) = paired_evidence(&format!("{MARKER}_RESUMED"));
        write(&documents.join("rune-qualification.json"), &report);
        write(&documents.join("rune-tree.json"), &tree);
        let trace = documents.join("resume-rune-connection-diagnostics.jsonl");
        fs::write(trace, super::trace(true)).unwrap();
        Some(Reply::Out(format!("{BUNDLE_ID}: 77\n")))
    }
}

#[test]
fn relaunch_has_no_ticket_or_pairing_payload_and_reuses_identity() {
    let (_, resumed) = paired_evidence(&format!("{MARKER}_RESUMED"));
    let mut fixture = reported(relaunch(resumed.clone()));
    fs::write(
        fixture.documents().join("rune-tree.json"),
        "{\"stale\": true}",
    )
    .unwrap();
    let original = super::valid_report();
    assert_eq!(fixture.lane.resume_identity(&original).unwrap(), resumed);
    let simctl = fixture.simctl();
    let verbs: Vec<_> = simctl.iter().map(|argv| argv[0].as_str()).collect();
    assert_eq!(verbs[..3], ["launch", "terminate", "launch"]);
    let relaunched = &simctl[2];
    assert!(relaunched.iter().any(|a| a == "--qualification-resume"));
    assert!(
        !relaunched
            .iter()
            .any(|a| a.contains("configuration") || a.contains("pairing") || a.contains("connect"))
    );
    assert_eq!(fixture.lane.diagnostic_pid, Some(77));
    assert_eq!(fixture.lane.diagnostic_prefixes, ["", "resume-"]);
    assert_eq!(fixture.lane.diagnostic_receipts[""]["status"], "retained");
    assert!(fixture.out("resume-rune-qualification.json").is_file());
}

#[test]
fn relaunch_cannot_silently_enroll_a_different_key() {
    let (_, mut resumed) = paired_evidence(&format!("{MARKER}_RESUMED"));
    resumed["key_id"] = json!("22222222-2222-4222-8222-222222222222");
    let mut fixture = reported(relaunch(resumed));
    let message = error(fixture.lane.resume_identity(&super::valid_report()));
    assert!(message.contains("same saved device identity"));
}

/// The guest's own command is what proves the yes.
#[test]
fn hands_count_only_when_the_guest_heard_the_yes() {
    let good = json!({"schema": 1, "tab": "made", "swipe": "went back", "copied": "HANDS"});
    let hands = |written: Option<Value>, says_yes: bool| {
        let mut fixture = running(move |argv, documents| {
            if is(argv, &["simctl", "spawn", UDID, "notifyutil"]) {
                if let Some(written) = &written {
                    write(&documents.join("rune-hands.json"), written);
                }
                return Some(super::ok());
            }
            if argv.get(1).is_none_or(|verb| verb != "kill") {
                return None;
            }
            assert!(documents.join("rune-hands.json").exists(), "it asks after");
            write(&documents.join("rune-answer.json"), &json!({"schema": 1}));
            Some(if says_yes { super::ok() } else { Reply::Fail })
        });
        fixture.lane.guest = Some(super::super::lane::Env::default());
        let passed = fixture.lane.qualify_hands(42).is_ok();
        assert_eq!(passed, fixture.out("ios-answer.png").exists());
        passed
    };
    assert!(hands(Some(good.clone()), true));
    assert!(!hands(Some(good.clone()), false));
    assert!(!hands(None, true));
    for field in ["tab", "swipe", "copied"] {
        let mut less = good.clone();
        less[field] = Value::Null;
        assert!(!hands(Some(less), true), "{field}");
    }
}
