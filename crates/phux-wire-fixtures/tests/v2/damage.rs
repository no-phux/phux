//! Bytes that are wrong, and bytes that are only new.

use bytes::{Bytes, BytesMut};
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::{
    Data, Fault, FromServer, MAX_LAYOUT_DEPTH, MAX_NESTING, Opaque, SessionView, ToServer, compress,
};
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

fn fault(view: &str) -> Fault {
    let error = FromServer::decode(&view_frame(view)).unwrap_err();
    assert_eq!(error.request_id, Some(3));
    error.fault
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
    assert!(FromServer::decode(&view_frame(&nested(MAX_NESTING - 1))).is_ok());
    let deep = fault(&nested(MAX_NESTING));
    assert!(deep.to_string().contains("nests past"), "{deep}");
    let much_deeper = fault(&nested(2_000_000));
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
            phux_protocol::v2::ToClient::SessionViewed(message) => *message.view,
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

/// What someone typed, and what a creator keeps, is not in a log.
#[test]
fn printing_a_message_never_shows_what_it_carries() {
    for message in messages() {
        let shown = format!("{message:?}");
        for secret in ["b\"data\"", "b\"opaque\"", "9, 9, 9"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
