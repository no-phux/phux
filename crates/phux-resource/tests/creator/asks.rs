//! Questions and answers.

use phux_core::block::{Attribution, Evidence, Party};
use phux_core::{OperationId, Stamp};
use phux_resource::creator::{Answer, AnswerBy, Ask, Tell, WebLink, WhenBusy};
use serde_json::{Value, json};

fn ask(form: &Value) -> Ask {
    let json = json!({
        "id": "q1", "revision": 2, "title": "Which?", "form": form, "answerable": true,
    });
    serde_json::from_value(json).unwrap()
}

fn answer(reply: &Value) -> Answer {
    Answer {
        ask: "q1".parse().unwrap(),
        revision: 2,
        operation: OperationId::from_bytes([1; 16]),
        by: Attribution {
            party: Party::Unknown.into(),
            evidence: Evidence::Unconfirmed.into(),
            label: None,
        },
        reply: serde_json::from_value(reply.clone()).unwrap(),
    }
}

#[test]
fn an_answer_must_fit_its_form() {
    let pick = |many: bool, custom: bool| {
        json!({"choice": {
            "options": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}],
            "many": many, "custom": custom,
        }})
    };
    let chose = |ids: &[&str]| json!({"choice": {"chosen": ids}});
    let own = json!({"choice": {"chosen": [], "custom": "neither"}});
    let several = json!({"several": {"items": [
        {"id": "x", "title": "X?", "form": "confirm"},
        {"id": "y", "title": "Y?", "form": {"text": {"multiline": false}}},
    ]}});
    let both = json!({"several": {"x": {"confirm": true}, "y": {"text": "yes"}}});
    let cases = [
        (json!("confirm"), json!({"confirm": false}), true),
        (json!("confirm"), json!({"text": "yes"}), false),
        (pick(false, false), chose(&["a"]), true),
        (pick(false, false), chose(&["a", "b"]), false),
        (pick(true, false), chose(&["a", "b"]), true),
        (pick(true, false), chose(&[]), false),
        (pick(true, false), chose(&["c"]), false),
        (pick(false, false), own.clone(), false),
        (pick(false, true), own, true),
        (several.clone(), both, true),
        (
            several.clone(),
            json!({"several": {"x": {"confirm": true}}}),
            false,
        ),
        (
            several,
            json!({"several": {"x": {"text": "?"}, "y": {"text": "?"}}}),
            false,
        ),
        (
            json!({"fields": {"schema": "{}"}}),
            json!({"fields": {"n": 1}}),
            true,
        ),
        (
            json!({"fields": {"schema": "{}"}}),
            json!({"fields": 1}),
            false,
        ),
        // Only its creator can judge a form this build doesn't know.
        (json!({"slider": {"max": 3}}), json!({"slid": 2}), true),
        (json!("confirm"), json!({"slid": 2}), false),
    ];
    for (form, reply, fits) in cases {
        let ask = ask(&form);
        ask.check().unwrap();
        let verdict = ask.accepts(&answer(&reply), Stamp(5));
        assert_eq!(verdict.is_ok(), fits, "{form} answered {reply}");
    }
}

#[test]
fn an_answer_to_another_revision_is_not_taken_for_this_one() {
    let mut ask = ask(&json!("confirm"));
    let answer = answer(&json!({"confirm": true}));
    ask.accepts(&answer, Stamp(5)).unwrap();
    ask.revision = 3;
    ask.accepts(&answer, Stamp(5)).unwrap_err();
    ask.revision = 2;
    ask.answerable = false;
    ask.accepts(&answer, Stamp(5)).unwrap_err();
    ask.answerable = true;
    ask.until = Some(Stamp(5));
    ask.accepts(&answer, Stamp(5)).unwrap();
    ask.accepts(&answer, Stamp(6)).unwrap_err();
}

#[test]
fn a_question_nobody_could_answer_is_refused() {
    let option = json!({"id": "a", "label": "A"});
    let item = |form: Value| json!({"id": "x", "title": "?", "form": form});
    for form in [
        json!({"choice": {"options": [], "many": false, "custom": false}}),
        json!({"choice": {"options": [option, option], "many": false, "custom": false}}),
        json!({"several": {"items": []}}),
        json!({"several": {"items": [item(json!({"several": {"items": []}}))]}}),
        json!({"fields": {"schema": "{"}}),
        json!({"several": {"items": [item(json!("open_link"))]}}),
    ] {
        ask(&form).check().expect_err(&form.to_string());
    }
    let mut link = ask(&json!("open_link"));
    link.open_in = None;
    link.check().unwrap_err();
    link.open_in = Some(WebLink::new("https://acme.example/").unwrap());
    link.check().unwrap();
    let mut long = ask(&json!("confirm"));
    long.body = Some("x".repeat(65 * 1024));
    long.check().unwrap_err();
}

/// A word a newer creator uses must not let a program answer for a person.
#[test]
fn who_may_answer_is_a_person_unless_it_says_otherwise() {
    assert_eq!(ask(&json!("confirm")).answer_by, AnswerBy::Person);
    let by = |word: &str| serde_json::from_value::<AnswerBy>(json!(word)).unwrap();
    assert_eq!(by("anyone"), AnswerBy::Anyone);
    assert_eq!(by("a-committee"), AnswerBy::Person);
}

#[test]
fn only_a_web_address_can_be_opened() {
    for good in ["https://acme.example/q/1", "http://localhost:3000"] {
        WebLink::new(good).unwrap();
    }
    for bad in [
        "",
        "https://",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https:///x",
        "https://a b",
    ] {
        WebLink::new(bad).expect_err(bad);
    }
}

/// A form this build doesn't know takes any reply, but not one that nests or
/// one nobody could store.
#[test]
fn no_reply_nests_or_is_endless() {
    let ask = ask(&json!({"several": {"items": [
        {"id": "x", "title": "?", "form": {"slider": {}}},
    ]}}));
    let nested = json!({"several": {"x": {"several": {}}}});
    ask.accepts(&answer(&nested), Stamp(5)).unwrap_err();
    let long = json!({"several": {"x": {"text": "x".repeat(70_000)}}});
    ask.accepts(&answer(&long), Stamp(5)).unwrap_err();
    let fine = json!({"several": {"x": {"text": "x"}}});
    ask.accepts(&answer(&fine), Stamp(5)).unwrap();
}

#[test]
fn printing_an_answer_or_a_message_shows_none_of_its_words() {
    for reply in [
        json!({"text": "hunter2"}),
        json!({"choice": {"chosen": [], "custom": "hunter2"}}),
        json!({"several": {"x": {"text": "hunter2"}}}),
        json!({"fields": {"password": "hunter2"}}),
        json!({"some_newer_form": "hunter2"}),
    ] {
        let answer = answer(&reply);
        let shown = format!("{answer:?} {:?}", answer.reply.known());
        assert!(!shown.contains("hunter2"), "{shown}");
    }
    let tell = Tell {
        text: "hunter2".to_owned(),
        when_busy: WhenBusy::Queue,
    };
    assert_eq!(format!("{tell:?}"), "Tell(7 bytes, Queue)");
}
