//! The reader receipt: Rune's drawing as `VoiceOver` meets it.

use serde_json::{Value, json};

use super::super::reader::{READER_SIGNAL, validate_reader};
use super::super::reports::SESSION;
use super::UDID;
use super::flow::{is, plain, running};
use super::write;

fn stop(key: &str, role: &str, label: &str) -> Value {
    json!({"key": key, "role": role, "label": label, "frame": [16.0, 200.0, 361.0, 46.0]})
}

pub(super) fn receipt() -> Value {
    let row = stop(
        "phone-session-pane-@1",
        "button",
        &format!("zsh · {SESSION}"),
    );
    json!({"schema": 1, "activated": "phone-session-pane-@1",
        "sessions": [stop("phone-navigation-heading", "heading", "Sessions"),
            {"native": "phone-navigation-close"}, row],
        "terminal": [{"native": "phone-back"}, stop("grid-@1", "terminal", "Terminal")],
        "inbox": [stop("inbox-question-focus", "heading", "Inbox"),
            stop("inbox-close", "button", "Close Inbox")],
        "screens": ["inbox-scrim"]})
}

#[test]
fn rows_then_the_terminal_a_row_opened_then_the_inbox_is_valid() {
    validate_reader(&receipt(), false).unwrap();
}

#[test]
fn rejects_unread_rows_unopened_terminals_and_a_missing_inbox() {
    type Edit = Box<dyn Fn(&mut Value)>;
    let cases: Vec<Edit> = vec![
        Box::new(|r| r["schema"] = json!(2)),
        Box::new(|r| r["sessions"] = json!([])),
        Box::new(|r| r["sessions"][2]["label"] = json!("zsh · elsewhere")),
        Box::new(|r| r["sessions"][2]["label"] = json!(" ")),
        Box::new(|r| r["sessions"][2]["frame"][2] = json!(0.0)),
        Box::new(|r| r["activated"] = json!("phone-session-pane-@9")),
        Box::new(|r| r["activated"] = json!("phone-navigation-heading")),
        Box::new(|r| r["terminal"][1]["role"] = json!("group")),
        Box::new(|r| {
            let row = r["sessions"][2].clone();
            r["terminal"].as_array_mut().unwrap().push(row);
        }),
        Box::new(|r| r["inbox"][0]["label"] = json!("Sessions")),
        Box::new(|r| r["screens"] = json!([])),
        Box::new(|r| r["screens"] = json!(["inbox-scrim", "phone-navigation-layer-modal"])),
        Box::new(|r| r["terminal"][0]["native"] = json!("")),
        Box::new(|r| r["extra"] = json!(true)),
    ];
    for (index, case) in cases.iter().enumerate() {
        let mut value = receipt();
        case(&mut value);
        assert!(validate_reader(&value, false).is_err(), "case {index}");
    }
}

#[test]
fn posts_the_reader_signal_then_keeps_the_receipt_and_screenshot() {
    let mut fixture = plain();
    fixture.lane.qualify_reader(42).unwrap();
    assert_eq!(
        fixture.simctl()[0],
        ["spawn", UDID, "notifyutil", "-p", READER_SIGNAL]
    );
    assert!(fixture.out("rune-reader.json").is_file());
    assert!(fixture.out("ios-reader-inbox.png").is_file());
}

#[test]
fn an_invalid_or_missing_reader_receipt_fails_before_the_screenshot() {
    let mut invalid = receipt();
    invalid["terminal"] = json!([]);
    for written in [Some(invalid), None] {
        let mut fixture = running(move |argv, documents| {
            let notify = is(argv, &["simctl", "spawn", UDID, "notifyutil"]);
            if let (true, Some(written)) = (notify, &written) {
                write(&documents.join("rune-reader.json"), written);
            }
            notify.then(super::ok)
        });
        assert!(fixture.lane.qualify_reader(42).is_err());
        assert!(!fixture.out("ios-reader-inbox.png").exists());
    }
}

#[test]
fn over_protocol_2_a_block_is_a_row_under_its_session() {
    let mut two = receipt();
    validate_reader(&two, true).unwrap_err();
    let block = stop("phone-two-block-row-@1", "button", "zsh, Running");
    let head = stop("phone-two-session-head-@1", "button", SESSION);
    two["sessions"] = json!([head, block]);
    two["activated"] = json!("phone-two-block-row-@1");
    validate_reader(&two, true).unwrap();
    validate_reader(&two, false).unwrap_err();
    two["sessions"][0]["label"] = json!("elsewhere");
    validate_reader(&two, true).unwrap_err();
}
