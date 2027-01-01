//! Script the owned simulator's handoff. No app report can stand in for a
//! missing screenshot or a changed identity.
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::super::reports::validate_report;
use super::super::scene::HAND_PICTURES;
use super::{Fixture, Reply, alive, background, error, ok, trace, valid_report, write};

fn simulator(two: bool, resumed: bool, report: Value, blank: bool) -> Fixture {
    let pictures = if two { HAND_PICTURES } else { &["ios-upgrade"] };
    let mut fixture = Fixture::new(|docs| {
        let mut at = 0;
        move |args: &[String]| {
            if let Some(reply) = alive(args) {
                if let Some(name) = pictures.get(at) {
                    write(
                        &docs.join("hand.json"),
                        &json!({"schema":1,"shown":name,"last":at+1==pictures.len()}),
                    );
                } else {
                    write(&docs.join("blood-qualification.json"), &report);
                }
                return reply;
            }
            let call: Vec<_> = args.iter().map(String::as_str).collect();
            match call.as_slice() {
                ["simctl", "io", _, "screenshot", path] => {
                    assert!(docs.join("hand.json").exists());
                    assert!(path.ends_with(&format!("{}.png", pictures[at])));
                    fs::write(path, b"image").unwrap();
                    at += 1;
                }
                ["/usr/bin/sips", .., path] => {
                    let mut bmp = vec![0; 54 + 128 * 128 * 3];
                    bmp[..2].copy_from_slice(b"BM");
                    bmp[10] = 54;
                    bmp[28] = 24;
                    if !blank {
                        bmp[7000..8000].fill(u8::try_from(at).unwrap());
                    }
                    fs::write(Path::new(path), bmp).unwrap();
                }
                ["simctl", "launch", _, "com.apple.springboard"] => background(&docs),
                ["simctl", "launch", _, bundle, flags @ ..] => {
                    assert!(flags.contains(&"--qualification-resume"));
                    assert!(!docs.join("qualification-connection.json").exists());
                    return Reply::Out(format!("{bundle}: 43"));
                }
                _ => {}
            }
            ok()
        }
    })
    .launch();
    fixture.lane.line_two = two;
    if resumed {
        fixture.lane.diagnostic_reports.insert("");
        fs::write(
            fixture
                .documents()
                .join("blood-connection-diagnostics.jsonl"),
            trace(true),
        )
        .unwrap();
    }
    fixture
}

#[test]
fn only_the_matching_journey_accepts_the_ordered_pictures() {
    for two in [true, false] {
        let mut report = valid_report();
        if !two {
            report["proof"] = json!({"upgrade":"2.0"});
        }
        let mut app = simulator(two, false, report.clone(), false);
        assert_eq!(app.lane.collect_report(42, false).unwrap(), report);
        assert!(validate_report(&report, 42, "quic", false, !two).is_err());
    }
}

#[test]
fn blank_or_skipped_pictures_and_early_success_fail() {
    let mut app = simulator(true, false, valid_report(), true);
    assert!(error(app.lane.collect_report(42, false)).contains("blank screen"));
    let mut app = simulator(true, false, valid_report(), false);
    write(
        &app.documents().join("hand.json"),
        &json!({"schema":1,"shown":"ios-hand","last":false}),
    );
    assert!(error(app.lane.collect_report(42, false)).contains("unexpected screenshot"));
    write(
        &app.documents().join("blood-qualification.json"),
        &valid_report(),
    );
    assert!(error(app.lane.collect_report(42, false)).contains("skipped"));
}

#[test]
fn ticketless_relaunch_needs_same_key_and_new_shell_output() {
    let original = valid_report();
    for (same_key, fresh) in [(true, true), (false, true), (true, false)] {
        let mut report = original.clone();
        report["resumed_identity"] = true.into();
        report["pid"] = 43.into();
        if !same_key {
            report["key_id"] = super::UDID.into();
        }
        if fresh {
            report["proof"]["marker"] = "BDEADBEEF".into();
        }
        let mut fixture = simulator(true, true, report, false);
        let result = fixture.lane.resume_identity(&original);
        assert_eq!(result.is_ok(), same_key && fresh, "{result:?}");
    }
}

#[test]
fn missing_contracts_wrong_transport_and_invalid_output_fail() {
    let check = |report: &Value| validate_report(report, 42, "quic", false, true);
    for field in [
        "input_contracts",
        "key_id",
        "pid",
        "resumed_identity",
        "proof",
    ] {
        let mut report = valid_report();
        report[field] = Value::Null;
        assert!(check(&report).is_err());
    }
    let mut report = valid_report();
    report["transport"] = "wss".into();
    assert!(check(&report).is_err());
    validate_report(&report, 42, "wss", false, true).unwrap();
    for older in ["200", "0", "not a line"] {
        report["proof"]["older"] = older.into();
        assert!(validate_report(&report, 42, "wss", false, true).is_err());
    }
}
