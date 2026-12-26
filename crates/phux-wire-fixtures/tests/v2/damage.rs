//! Bytes that are wrong, and bytes that are only new.

use std::collections::BTreeSet;

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::server::NotKnown;
use phux_protocol::v2::{
    Act, Data, Failure, Fault, FromServer, MAX_LAYOUT_DEPTH, MAX_NESTING, Opaque, SessionView,
    ToClient, ToServer, compress,
};
use phux_protocol::wire::frame::ErrorCode;
use phux_wire_fixtures::v2::{Sample, messages, record, sample};
use serde_json::{Value, json};

use crate::support::{build, fields, spec};

fn read(sample: &Sample, frame: &Bytes) -> Result<Sample, phux_protocol::v2::Unreadable> {
    match sample {
        Sample::Up(_) => ToServer::decode(frame).map(Sample::Up),
        Sample::Down(_) => FromServer::decode(frame).map(Sample::Down),
    }
}

/// Every message cut short at every byte, and with every byte changed: an
/// error or another message, never a panic.
#[test]
fn no_damage_panics() {
    for sample in messages() {
        let whole = sample.frame();
        let step = whole.len().div_ceil(400);
        for at in (0..whole.len()).step_by(step) {
            assert!(read(&sample, &whole.slice(..at)).is_err());
            let mut cut = whole[..at.max(5)].to_vec();
            let length = u32::try_from(cut.len() - 4).unwrap();
            cut[..4].copy_from_slice(&length.to_be_bytes());
            let _ = read(&sample, &cut.into());
            for flip in [0x01, 0x80, 0xFF] {
                let mut bad = whole.to_vec();
                bad[at] ^= flip;
                let _ = read(&sample, &bad.into());
            }
        }
    }
}

#[test]
fn an_unknown_message_names_the_request_to_answer() {
    let frame = build(0x7C, &[(9, vec![1]), (1, 7_u32.to_be_bytes().to_vec())]);
    let error = ToServer::decode(&frame).unwrap_err();
    assert_eq!(error.request_id, Some(7));
    assert!(error.fault.is_unknown());
    assert_eq!(error.to_string(), "this build does not know message 0x7c");
    // One a server sends is unknown the other way round.
    let done = build(0xD5, &[(1, 7_u32.to_be_bytes().to_vec())]);
    assert!(ToServer::decode(&done).unwrap_err().fault.is_unknown());
    assert!(FromServer::decode(&done).is_ok());
}

fn view_frame(view: &str) -> Bytes {
    let spec = spec("SESSION_VIEW", "server, to a client");
    let id = 3_u32.to_be_bytes().to_vec();
    build(spec.byte, &[(1, id), (4, view.as_bytes().to_vec())])
}

fn viewed(view: &str) -> Result<SessionView, Fault> {
    match FromServer::decode(&view_frame(view)) {
        Ok(FromServer::Client(ToClient::SessionViewed(message))) => message.view.read(),
        Ok(other) => panic!("{other:?}"),
        Err(error) => {
            assert_eq!(error.request_id, Some(3));
            Err(error.fault)
        }
    }
}

fn fault(view: &str) -> Fault {
    viewed(view).unwrap_err()
}

#[test]
fn a_record_from_a_peer_is_bounded_like_a_stored_row() {
    let view = |extra: &str| {
        let mut text = record("SessionView").swap_remove(0).to_string();
        text.truncate(text.len() - 1);
        format!("{text},{extra}}}")
    };
    let nested = |levels: usize| {
        let open = "[".repeat(levels);
        view(&format!("\"later\":{open}{}", "]".repeat(levels)))
    };
    assert!(viewed(&nested(MAX_NESTING - 1)).is_ok());
    let deep = fault(&nested(MAX_NESTING));
    assert!(deep.to_string().contains("nests past"), "{deep}");
    let much_deeper = fault(&nested(500_000));
    assert!(much_deeper.to_string().contains("nests past"));
    for twice in ["\"view\":1", "\"later\":{\"a\":[{\"b\":1,\"b\":2}]}"] {
        let twice = fault(&view(twice));
        assert!(twice.to_string().contains("repeats"), "{twice}");
        assert!(!twice.is_unknown());
    }
}

fn deep_tab(levels: usize) -> Value {
    let leaf = json!({"leaf": {"blocks": [phux_wire_fixtures::v2::block(1)], "front": 0}});
    (1..levels).fold(
        leaf.clone(),
        |node, _| json!({"split": {"axis": "row", "share": 5000, "first": leaf, "second": node}}),
    )
}

/// 1.x lets people make tabs this deep, so one must cross the wire.
#[test]
fn the_deepest_tab_crosses_the_wire() {
    let mut view = record("SessionView").swap_remove(0);
    view["tabs"][0]["layout"] = deep_tab(MAX_LAYOUT_DEPTH);
    let view: SessionView = {
        let frame = view_frame(&view.to_string());
        let FromServer::Client(message) = FromServer::decode(&frame).unwrap() else {
            panic!("a client's message")
        };
        let mut out = BytesMut::new();
        message.encode(&mut out).unwrap();
        let again = FromServer::decode(&out.freeze()).unwrap();
        assert_eq!(again, FromServer::Client(message.clone()));
        match message {
            ToClient::SessionViewed(message) => message.view.read().unwrap(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(view.tabs.len(), 1);
}

/// A value from a list the rules depend on stops the record, as new and not
/// as damage.
#[test]
fn an_unknown_state_is_refused_as_new() {
    let mut view = record("SessionView").swap_remove(0);
    view["blocks"][0]["block"]["run"]["state"] = json!("hovering");
    assert!(fault(&view.to_string()).is_unknown());
    view["blocks"][0]["block"]["run"]["state"] = json!(3);
    assert!(!fault(&view.to_string()).is_unknown());
}

#[test]
fn a_message_over_its_limit_leaves_the_buffer_as_it_was() {
    let mut out = BytesMut::from(&b"before"[..]);
    let huge = Data(vec![0; 17 * 1024 * 1024].into());
    let fault = phux_protocol::v2::client::ViewUp {
        stream: phux_protocol::ids::StreamId::new(1).unwrap(),
        bytes: huge,
    }
    .encode(&mut out)
    .unwrap_err();
    assert_eq!(fault, Fault::Long("VIEW_UP"));
    let nameless = Apply {
        request_id: 1,
        caller: None,
        operation: sample::<phux_protocol::v2::Applied>("Applied", 0).operation,
        op: sample("Op", 2),
        options: Some(vec![Opaque::new("", Bytes::new())]),
        asked_by: None,
    };
    assert!(nameless.encode(&mut out).is_err());
    assert_eq!(out, b"before"[..]);
}

#[test]
fn a_compressed_message_is_the_same_message() {
    let messages = messages();
    let view = messages
        .iter()
        .find(|m| m.name() == "SESSION_VIEW")
        .unwrap();
    let whole = view.frame();
    let packed = compress(&whole).expect("a view is worth it").freeze();
    assert!(
        packed.len() * 3 < whole.len(),
        "{} of {}",
        packed.len(),
        whole.len()
    );
    assert_eq!(read(view, &packed).unwrap(), *view);
    assert!(compress(&messages[1].frame()).is_none(), "a PING is not");
    // One inside another, a size that is a lie, and one too large to try.
    let again = compress(&vec![packed.to_vec(); 40].concat());
    assert!(again.is_none_or(|again| FromServer::decode(&again.freeze()).is_err()));
    for length in [0, 5, u32::MAX, 16 * 1024 * 1024] {
        let mut lie = fields(&packed);
        lie[1].1 = length.to_be_bytes().to_vec();
        let error = FromServer::decode(&build(packed[4], &lie)).unwrap_err();
        // One past every frame is refused before memory is taken for it.
        let long = matches!(error.fault, Fault::Long(_));
        assert_eq!(long, length == 0 || length == u32::MAX, "{length}: {error}");
    }
}

/// What someone typed, what a creator keeps and what proves who someone is:
/// not in a log.
#[test]
fn printing_a_message_never_shows_what_it_carries() {
    for message in messages() {
        let shown = format!("{message:?}");
        // The bytes and tokens in the samples, and the answers in them.
        for secret in [
            "b\"data\"",
            "b\"opaque\"",
            "9, 9, 9",
            "7, 7, 7",
            "8, 8, 8",
            "custom: Some(\"c\")",
            "Confirm(",
        ] {
            assert!(!shown.contains(secret), "{secret}: {shown}");
        }
    }
}

/// Every kind of answer, and one of a kind nobody here knows.
#[test]
fn printing_an_answer_never_shows_it() {
    for answer in [
        r#"{"text":"hunter2"}"#,
        r#"{"choice":{"chosen":["hunter2"],"custom":"hunter2"}}"#,
        r#"{"several":{"a":{"text":"hunter2"}}}"#,
        r#"{"fields":{"password":"hunter2"}}"#,
        r#"{"drawn":"hunter2"}"#,
    ] {
        for (name, id) in [("ASK_ANSWER", 8), ("BLOCK_ANSWER", 11)] {
            let (message, frame) = with_field(name, id, answer);
            let shown = format!("{:?}", message.try_read_like(&frame).unwrap());
            assert!(!shown.contains("hunter2"), "{shown}");
        }
    }
}

fn with_field(name: &str, id: u32, value: &str) -> (Sample, Bytes) {
    let message = messages().into_iter().find(|m| m.name() == name).unwrap();
    let mut all = fields(&message.frame());
    all.iter_mut().find(|(field, _)| *field == id).unwrap().1 = value.as_bytes().to_vec();
    let frame = build(message.spec().byte, &all);
    (message, frame)
}

/// What the largest honest thing of each kind takes. If one did not fit, the
/// session could not be read by anyone, or the creator could not register.
#[test]
fn the_largest_honest_records_fit() {
    // A run's open questions may have 1 MiB together.
    let mut view = record("SessionView").swap_remove(0);
    let mut ask = record("Ask").swap_remove(0);
    ask["body"] = json!("x".repeat(63 * 1024));
    view["blocks"][0]["asks"] = json!(vec![ask; 16]);
    let read = FromServer::decode(&view_frame(&view.to_string()));
    assert!(read.is_ok(), "{:?}", read.err());
    // 4,096 runs, every name as long as names get.
    let mut standing = record("Standing").swap_remove(0);
    let mut run = standing["runs"][0].clone();
    run["external"] = json!("\u{e9}".repeat(128));
    run["flavor"] = json!("f".repeat(64));
    run["contributed"] = json!({"flavor": "f".repeat(64), "from": "p".repeat(120)});
    standing["runs"] = json!(vec![run; 4096]);
    let (message, frame) = with_field("CREATOR_READY", 7, &standing.to_string());
    let read = message.try_read_like(&frame);
    assert!(read.is_ok(), "{:?}", read.err());
}

/// A record over its limit in a sound frame costs one message. If it ended
/// the connection, no limit could ever grow: every older peer would drop
/// the connection, come back and drop it again.
#[test]
fn a_record_over_its_limit_never_ends_the_connection() {
    let mut seen = BTreeSet::new();
    for message in messages() {
        let whole = fields(&message.frame());
        for (at, (id, _)) in whole.iter().enumerate() {
            let field = message.spec().fields.iter().find(|field| field.id == *id);
            let ty = field.unwrap().ty;
            let limit = crate::schema::limit_of(ty);
            if limit == 0 || !seen.insert(ty) {
                continue;
            }
            let mut all = whole.clone();
            all[at].1 = vec![b' '; limit + 1];
            let frame = build(message.spec().byte, &all);
            let error = message.try_read_like(&frame).unwrap_err();
            assert_eq!(error.fault, Fault::Long(ty));
            assert!(!error.ends_connection(), "{ty}");
            let asked = whole.iter().find(|(id, _)| *id == 1);
            let request = asked.map(|(_, id)| u32::from_be_bytes(id[..].try_into().unwrap()));
            assert_eq!(error.request_id, request, "{}", message.name());
            let answer = error.answer();
            assert_eq!(answer.is_some(), request.is_some(), "{ty}");
            if let Some(ToClient::Failed(failed)) = answer {
                assert_eq!(failed.request_id, request);
                assert_eq!(failed.outcome, Some(Failure::Refused));
            }
        }
    }
    assert!(seen.len() > 20, "{seen:?}");
}

/// What to do about each kind of fault is said in one place.
#[test]
fn only_damage_ends_the_connection() {
    let unknown = ToServer::decode(&build(0x7C, &[(9, vec![1])])).unwrap_err();
    assert!(!unknown.ends_connection());
    let not_known = NotKnown { byte: 0x7C };
    assert_eq!(unknown.answer(), Some(ToClient::NotKnown(not_known)));
    let asked = ToServer::decode(&build(0x7C, &[(1, vec![0, 0, 0, 9])])).unwrap_err();
    let Some(ToClient::Failed(failed)) = asked.answer() else {
        panic!("{:?}", asked.answer())
    };
    assert_eq!(
        (failed.request_id, failed.code),
        (Some(9), ErrorCode::Unsupported)
    );
    let short = Bytes::from_static(&[0, 0, 0, 4, 0x61, 2, 4, 8]);
    for broken in [short, build(0x61, &[(2, vec![1])]), build(0x61, &[])] {
        let error = ToServer::decode(&broken).unwrap_err();
        assert!(error.ends_connection(), "{error}");
        assert_eq!(error.answer(), None);
    }
}

/// An error goes into logs, and back to whoever sent the message.
#[test]
fn an_error_never_repeats_what_was_typed() {
    let answers = [
        r#"{"confirm":"hunter2"}"#,
        r#"{"choice":"hunter2"}"#,
        r#"{"choice":{"chosen":"hunter2"}}"#,
        r#"{"several":{"a":{"confirm":"hunter2"}}}"#,
        r#"{"text":["hunter2"]}"#,
        r#"{"choice":{"hunter2":1,"hunter2":1}}"#,
        r#"["hunter2"]"#,
        r#""hunter2, expected hunter2"#,
    ];
    for answer in answers {
        let (message, frame) = with_field("ASK_ANSWER", 8, answer);
        let error = message.try_read_like(&frame).unwrap_err();
        for shown in [error.to_string(), format!("{error:?}")] {
            assert!(!shown.contains("hunter2"), "{answer}: {shown}");
        }
    }
    // Elsewhere the error says what was expected, and still no value.
    let (message, frame) = with_field("BLOCK_STATUS", 7, r#"{"title":7,"note":"hunter2"}"#);
    let error = message.try_read_like(&frame).unwrap_err().to_string();
    assert!(error.contains("expected a string"), "{error}");
    let status = r#"{"title":"hunter2","progress":"hunter2, expected hunter2"}"#;
    let (message, frame) = with_field("BLOCK_STATUS", 7, status);
    let error = message.try_read_like(&frame).unwrap_err().to_string();
    assert!(!error.contains("hunter2"), "{error}");
}

/// Whoever sent the message chose how long its words are.
#[test]
fn an_error_is_short_whatever_was_sent() {
    let long = "x".repeat(3000);
    let sent = [
        with_field("BLOCK_CALL", 4, &format!("\"{long}\"")),
        with_field("BLOCK_CALL", 4, &format!("{{\"block\":{{\"{long}\":1}}}}")),
        with_field("ASK_ANSWER", 5, &long),
        with_field("FLAVORS_READ", 5, &long),
        with_field("BLOCK_RESIZE", 7, &long),
    ];
    for (message, frame) in sent {
        let error = message.try_read_like(&frame).unwrap_err().to_string();
        assert!(error.len() < 400, "{} bytes: {}", error.len(), &error[..80]);
    }
}

/// `HELLO` starts with a name where every other message has its request.
#[test]
fn a_damaged_greeting_names_no_request() {
    let frame = build(0x01, &[(1, b"rune".to_vec()), (2, vec![2])]);
    assert_eq!(ToServer::decode(&frame).unwrap_err().request_id, None);
}

#[test]
fn a_question_only_opens_a_web_page() {
    let ask = record("Ask").swap_remove(0);
    for (link, good) in [
        ("https://acme.example/q", true),
        ("http://acme.example", true),
        ("javascript:alert(1)", false),
        ("file:///etc/passwd", false),
        ("ftp://acme.example", false),
        ("https://", false),
        ("https:///etc", false),
        ("https://a b", false),
        ("HTTPS://acme.example", false),
    ] {
        let mut ask = ask.clone();
        ask["open_in"] = json!(link);
        let (message, frame) = with_field("BLOCK_ASK", 7, &ask.to_string());
        assert_eq!(message.try_read_like(&frame).is_ok(), good, "{link}");
    }
}

/// A client can't hide typing behind a word of its own.
#[test]
fn an_unknown_kind_of_input_counts_as_typing() {
    let typing = [Act::Typed, Act::Pasted, Act::Other(9), Act::Other(255)];
    assert!(typing.into_iter().all(Act::is_typing));
    let quiet = [Act::Pointer, Act::Focus, Act::Program];
    assert!(!quiet.into_iter().any(Act::is_typing));
}

/// One block measured in something new does not hide the others.
#[test]
fn an_unknown_unit_is_passed_on() {
    let numbers = "\0\0\0\x07\0\0\0\x07\0\0\0\0";
    let (message, frame) = with_field("RESIZE", 4, &format!("{numbers}furlongs"));
    assert_eq!(message.try_read_like(&frame).unwrap().frame(), frame);
    for unit in ["", &"x".repeat(33)] {
        let (message, frame) = with_field("RESIZE", 4, &format!("{numbers}{unit}"));
        assert!(message.try_read_like(&frame).is_err());
    }
}
