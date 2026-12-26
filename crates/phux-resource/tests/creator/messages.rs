//! Every message as a line, and what a line may not say.

use phux_resource::creator::{Body, Clear, FromCreator, Input, LineError, ToCore, ToCreator};
use serde_json::{Value, json};

const KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECRET: &str = "c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2VjcmV0c2U=";

fn poster() -> Value {
    json!({"flavor": "poster", "from": "acme.extras"})
}

fn at() -> Value {
    json!({"block": KEY, "run": 1, "generation": 2})
}

fn with(mut base: Value, more: &Value) -> Value {
    let more = more.as_object().unwrap().clone();
    base.as_object_mut().unwrap().extend(more);
    base
}

fn about(what: &str, more: &Value) -> Value {
    with(with(at(), &json!({"type": what})), more)
}

fn opaque() -> Value {
    json!({"format": "acme.x/1", "bytes": "aGk="})
}

fn anyone() -> Value {
    json!({"party": "unknown", "evidence": "unconfirmed", "label": null})
}

fn to_creator() -> Vec<Value> {
    let block = json!({"host": KEY, "block": KEY});
    let call = json!({"request": 7, "of": at(), "call": {
        "method": "wipe", "args": opaque(), "from": anyone(), "operation": KEY, "within_ms": 5,
    }});
    let kept = json!({"kept": {"logs": {"events": 4}}});
    let typed = |what: &str, more: &Value| with(json!({"type": what}), more);
    vec![
        typed(
            "creator_ready",
            &json!({
                "generation": 3, "host": KEY, "server": KEY,
                "limits": {
                    "line": 1, "record": 1, "snapshot": 1, "event": 1,
                    "asks": 1, "blocks": 1, "credit": 1,
                },
                "proof": SECRET,
                "runs": [{"block": block, "run": 1, "flavor": "wide", "contributed": poster(), "external": "x", "state": "lost"}],
            }),
        ),
        typed("creator_refused", &json!({"code": "proof", "why": ["no"]})),
        typed(
            "block_start",
            &json!({"generation": 3, "start": {
                "block": block, "run": 1, "flavor": "wide", "contributed": poster(),
                "access": {"socket": "/tmp/run.sock", "token": SECRET},
                "options": opaque(), "saved": opaque(),
                "size": {"width": 80, "height": 24, "unit": "cells", "cell": [8, 16]},
                "hints": {"directory": "/tmp", "colors": opaque()},
            }}),
        ),
        typed(
            "review_start",
            &json!({"request": 1, "flavor": "wide", "saved": opaque(), "kept": opaque()}),
        ),
        typed(
            "block_announced",
            &json!({
                "external": "x", "answer": {"ok": {"new": {"block": block, "run": 1}}},
            }),
        ),
        typed(
            "block_announced",
            &json!({
                "external": "x", "answer": {"failed": {"why": "no"}},
            }),
        ),
        about(
            "block_input",
            &json!({"input": {
                "format": "acme.stroke/1", "body": "aGk=", "act": "typed",
                "operation": KEY, "quiet_ms": 5,
            }}),
        ),
        about(
            "block_resize",
            &json!({
                "size": {"width": 9, "height": 9, "unit": "pixels", "cell": null},
            }),
        ),
        about(
            "block_watched",
            &json!({"output": "screen", "watched": true}),
        ),
        typed("block_read", &call),
        typed("block_call", &call),
        about(
            "block_view",
            &json!({
                "request": 1, "view": {"output": "screen", "formats": ["a/1"], "size": null},
            }),
        ),
        typed("credit", &json!({"bytes": 5})),
        about(
            "block_answer",
            &json!({"answer": {
                "ask": "q", "revision": 1, "operation": KEY, "by": anyone(), "reply": {"confirm": true},
            }}),
        ),
        about("block_save", &json!({"request": 1})),
        about("block_stop", &json!({"how": {"ask": {"within_ms": 5}}})),
        about(
            "block_closed",
            &json!({"gone": {"why": {"with": {"block": KEY}}, "how": "now"}}),
        ),
        typed("creator_replaced", &json!({})),
        about("run_answered", &json!({"answer": kept})),
        about("run_answered", &json!({"answer": "closed_here"})),
        typed(
            "block_released",
            &json!({"block": KEY, "run": 1, "external": "x"}),
        ),
        typed(
            "refused",
            &json!({
                "what": "block_status", "why": "old", "block": KEY, "run": 1,
                "external": "x", "request": 4,
            }),
        ),
        typed("unsupported", &json!({"what": "sing"})),
    ]
}

fn status() -> Value {
    json!({
        "title": "t", "activity": "needs_you", "directory": "/tmp",
        "progress": {"done": 1, "total": 2}, "note": "n",
    })
}

fn alice() -> Value {
    json!({
        "party": {"outside": {"creator": "acme.board", "id": "alice", "kind": "person"}},
        "label": "Alice",
    })
}

/// Everything a creator can say.
fn to_core() -> Vec<Value> {
    let mut all = about_itself();
    all.extend(reports());
    all
}

fn about_itself() -> Vec<Value> {
    let (alice, status) = (alice(), status());
    let typed = |what: &str, more: &Value| with(json!({"type": what}), more);
    let block = json!({"host": KEY, "block": KEY});
    vec![
        typed(
            "creator_register",
            &json!({"declaration": {"any": "thing"}, "proof": SECRET}),
        ),
        about(
            "run_resumed",
            &json!({"proc": {"pid": 1, "pgid": 1, "start_raw": 1, "boot_id": vec![0; 16]}}),
        ),
        typed("list_done", &json!({"generation": 2})),
        about("block_started", &json!({"proc": null})),
        about(
            "block_failed",
            &json!({"failed": {"stage": "open", "errno": 2, "why": "w"}}),
        ),
        typed(
            "start_review",
            &json!({"request": 1, "answer": {"ok": {
                "options": opaque(), "needs_owner": true,
                "summary": {"argv": ["a"], "directory": "/tmp", "env_names": ["PATH"]},
            }}}),
        ),
        typed(
            "block_announce",
            &json!({"generation": 2, "announce": {
                "external": "x", "flavor": "wide", "name": "n", "session": "s", "bound_to": KEY,
                "runs_in": block, "started_by": alice, "acts_for": "shared", "reach": "owner_only",
                "clear": ["name", "acts_for"],
                "status": status, "again": alice,
            }}),
        ),
        about("block_withdraw", &json!({"why": "not_shared"})),
        typed(
            "block_withdraw_external",
            &json!({"generation": 2, "external": "x", "why": "not_shared"}),
        ),
        about(
            "block_withdraw",
            &json!({"why": {"ended": {"outcome": {"finished": {"ok": true}}}}}),
        ),
        about("block_rebind", &json!({"bound_to": KEY, "runs_in": block})),
        typed(
            "block_result",
            &json!({"request": 1, "answer": {"ok": opaque()}}),
        ),
        typed(
            "block_result",
            &json!({"request": 1, "answer": {"failed": {"unknown": {"why": "w"}}}}),
        ),
        typed(
            "block_cut",
            &json!({"request": 1, "answer": {"ok": {
                "format": "a/1", "size": null, "after": 4, "leaves_out": true, "body": "aGk=",
            }}}),
        ),
        typed(
            "block_saved",
            &json!({"request": 1, "answer": {"ok": null}}),
        ),
        typed(
            "block_saved",
            &json!({"request": 1, "answer": {"ok": opaque()}}),
        ),
        about(
            "answer_taken",
            &json!({"ask": "q", "operation": KEY, "verdict": "too_late"}),
        ),
        typed("unsupported", &json!({"what": "sing", "request": 4})),
    ]
}

fn reports() -> Vec<Value> {
    let (alice, status) = (alice(), status());
    let output = |item: Value| about("block_output", &json!({"output": "o", "item": item}));
    vec![
        about("block_ended", &json!({"outcome": {"exited": {"code": 0}}})),
        about(
            "block_ended",
            &json!({"outcome": {"evaporated": {"at": 3}}}),
        ),
        about("block_lost", &json!({})),
        about("block_status", &status),
        output(json!({"chunk": {"seq": 1, "body": "aGk="}})),
        output(json!({"cut": {"why": "resized", "cut": {
            "format": "a/1", "after": 1, "leaves_out": false, "body": "aGk=",
            "size": {"width": 1, "height": 1, "unit": "cells", "cell": null},
        }}})),
        output(json!({"record": {
            "kind": "said", "at": 9, "source_seq": 4, "by": alice, "withheld": true, "body": "aGk=",
        }})),
        output(json!({"snapshot": {"format": "a/1", "size": null, "body": "aGk="}})),
        about("block_keep", &json!({"saved": opaque()})),
        about("block_event", &json!({"name": "wiped", "body": opaque()})),
        about(
            "block_ask",
            &json!({
                "id": "q", "revision": 1, "title": "t", "body": "b", "form": {"slider": {"max": 3}},
                "open_in": "https://acme.example/", "answerable": true, "answer_by": "person",
                "until": 5, "exact": true,
            }),
        ),
        about("block_unask", &json!({"ask": "q"})),
        about(
            "input_taken",
            &json!({"operation": KEY, "verdict": "not_taken"}),
        ),
    ]
}

/// The exact JSON of every message. A program phux does not own is written
/// against these.
#[test]
fn every_message_keeps_its_exact_form() {
    for given in to_creator() {
        let read =
            ToCreator::from_line(&given.to_string()).unwrap_or_else(|e| panic!("{given}: {e}"));
        assert_eq!(read.ignored, Vec::<String>::new(), "{given}");
        let again: Value = serde_json::from_str(&read.message.to_line().unwrap()).unwrap();
        assert_eq!(again, given);
    }
    for given in to_core() {
        let read = ToCore::from_line(&given.to_string()).unwrap_or_else(|e| panic!("{given}: {e}"));
        assert_eq!(read.ignored, Vec::<String>::new(), "{given}");
        let again: Value = serde_json::from_str(&read.message.to_line().unwrap()).unwrap();
        assert_eq!(again, given);
    }
}

/// The types the derive accepts, as its own error lists them.
fn accepted<T: serde::de::DeserializeOwned>() -> Vec<String> {
    let error = serde_json::from_value::<T>(with(at(), &json!({"type": "?"})));
    let Err(error) = error else {
        panic!("? is a type")
    };
    let error = error.to_string();
    let names = error.split('`').skip(3).step_by(2);
    names.map(str::to_owned).collect()
}

/// `from_line` keeps lists of its own; this is what keeps them whole, and
/// the samples above with them.
#[test]
fn every_message_type_is_known_and_sampled() {
    let sampled = |samples: &[Value], what: &String| {
        let what = what.as_str();
        samples.iter().any(|sample| sample["type"] == what)
    };
    let types = accepted::<ToCreator>();
    assert_eq!(types.len(), 21, "{types:?}");
    for what in types {
        assert!(sampled(&to_creator(), &what), "{what} has no sample");
    }
    let mut types = accepted::<FromCreator>();
    types.extend(accepted::<phux_resource::creator::Report>());
    assert_eq!(types.len(), 24, "{types:?}");
    for what in types {
        assert!(sampled(&to_core(), &what), "{what} has no sample");
    }
}

/// Leaving something out and taking it back are two things, and a word this
/// build does not know takes back what it does not have.
#[test]
fn an_announcement_says_only_what_it_means_to_change() {
    let line = |announce: Value| {
        json!({"type": "block_announce", "generation": 1, "announce": announce}).to_string()
    };
    let read = |announce: Value| match ToCore::from_line(&line(announce)).unwrap().message {
        ToCore::Said(FromCreator::BlockAnnounce { announce, .. }) => *announce,
        other => panic!("{other:?}"),
    };
    let short = read(json!({"external": "x", "flavor": "wide"}));
    assert_eq!((&short.name, &short.status), (&None, &None));
    assert_eq!((&short.acts_for, short.reach), (&None, None));
    assert!(short.clear.is_empty());
    let clears = json!({"external": "x", "flavor": "wide", "clear": ["status", "halo"]});
    assert_eq!(read(clears).clear, [Clear::Status, Clear::Unknown].into());
}

#[test]
fn a_message_from_a_newer_side_is_named_not_damaged() {
    let line = json!({"type": "block_sing", "request": 9}).to_string();
    let unknown = LineError::Unsupported {
        what: "block_sing".into(),
        request: Some(9),
    };
    assert_eq!(ToCreator::from_line(&line).unwrap_err(), unknown);
    assert_eq!(ToCore::from_line(&line).unwrap_err(), unknown);
    for damaged in ["", "{", "[]", r#"{"type":3}"#, r#"{"type":"credit"}"#] {
        let error = ToCreator::from_line(damaged).unwrap_err();
        assert!(matches!(error, LineError::Damaged(_)), "{damaged}: {error}");
    }
}

#[test]
fn an_unknown_field_is_ignored_and_noted_at_any_depth() {
    for (n, mut given) in to_core().into_iter().enumerate() {
        given["shine"] = json!(1);
        let read = ToCore::from_line(&given.to_string()).unwrap();
        assert!(read.ignored.contains(&"shine".to_owned()), "{n}: {given}");
    }
    let mut deep = about(
        "block_status",
        &json!({"progress": {"done": 1, "speed": 9}}),
    );
    deep["note"] = Value::Null;
    let read = ToCore::from_line(&deep.to_string()).unwrap();
    assert_eq!(read.ignored, ["progress.speed"]);
}

#[test]
fn printing_a_message_never_shows_a_secret() {
    let shown = |line: &Value| {
        let line = line.to_string();
        ToCreator::from_line(&line).map_or_else(
            |_| format!("{:?}", ToCore::from_line(&line).unwrap()),
            |read| format!("{read:?}"),
        )
    };
    let core = to_core();
    // What a creator declares is shown as it is; it holds no secret.
    let all = to_creator().into_iter().chain(core);
    for line in all.filter(|line| line.to_string().contains(SECRET)) {
        let shown = shown(&line);
        assert!(shown.contains("(..)"), "{shown}");
        for secret in [SECRET, "115, 101", "run.sock"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}

/// Only core says who is speaking and how to reach something.
#[test]
fn a_creator_can_not_send_an_identity_or_a_way_in() {
    for name in [
        "proof",
        "socket",
        "token",
        "credential",
        "evidence",
        "authority",
    ] {
        let given = about("block_status", &json!({name: "/tmp/x"}));
        let error = ToCore::from_line(&given.to_string()).unwrap_err();
        assert_eq!(error, LineError::Forbidden(name.to_owned()));
    }
    let given = about(
        "block_output",
        &json!({"output": "o", "item": {"record": {
            "kind": "said", "by": {"party": "unknown", "evidence": "issued"},
        }}}),
    );
    let error = ToCore::from_line(&given.to_string()).unwrap_err();
    assert_eq!(error, LineError::Forbidden("evidence".to_owned()));
}

#[test]
fn printing_a_message_never_shows_what_was_typed_or_said() {
    let input = Input {
        format: "acme.stroke/1".parse().unwrap(),
        body: Body::from(b"hunter2".to_vec()),
        act: phux_resource::creator::InputAct::Typed,
        operation: None,
        quiet_ms: None,
        for_reader: None,
    };
    let shown = format!("{input:?}");
    assert!(shown.contains("7 bytes"), "{shown}");
    for bytes in ["hunter2", "104, 117"] {
        assert!(!shown.contains(bytes), "{shown}");
    }
    let core = to_core().into_iter().map(|given| {
        let read = ToCore::from_line(&given.to_string()).unwrap();
        format!("{read:?}")
    });
    let creator = to_creator().into_iter().map(|given| {
        let read = ToCreator::from_line(&given.to_string()).unwrap();
        format!("{read:?}")
    });
    for shown in core.chain(creator) {
        assert!(!shown.contains("b\"hi\""), "{shown}");
    }
}
