//! What a hub that is older than both ends passes on.

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::relay::{onward, retag_request, retag_stream, route};
use phux_protocol::v2::server::SessionViewed;
use phux_protocol::v2::{
    Attribution, BlockView, FromClient, FromServer, SessionView, ToClient, ToServer,
};
use phux_wire_fixtures::v2::{messages, record, sample};
use serde_json::{Value, json};

use crate::future::news;
use crate::support::{build, fields, spec};

/// A session read from a build that knows more: a creator nobody else has
/// heard of, and something new at every depth.
fn later_view() -> Value {
    let mut view = record("SessionView").swap_remove(0);
    view["blocks"].as_array_mut().unwrap().truncate(1);
    let block = &mut view["blocks"][0]["block"];
    block["made_by"] = json!({
        "creator": "future.thing", "flavor": "new-kind", "from": "acme", "later": news(),
    });
    block["detached"] = json!({"why": {"in_a_dock": {"edge": "top"}}, "since": 5, "later": "x"});
    block["run"]["outcome"] = json!({"evaporated": 9});
    block["run"]["proc"]["later"] = news();
    block["acts_for"] = json!({"a_committee": ["a", "b"]});
    block["started_by"]["party"] = json!({"principal": {"passkey": "k"}});
    block["started_by"]["evidence"] = json!({"issued_by": 3});
    for part in ["facts", "started_by", "run"] {
        block[part]["later"] = news();
    }
    block["later"] = news();
    view["blocks"][0]["later"] = news();
    view["blocks"][0]["status"]["activity"] = json!("dreaming");
    view["blocks"][0]["status"]["later"] = news();
    view["blocks"][0]["size"]["owner"]["later"] = news();
    view["blocks"][0]["asks"][0]["form"] = json!({"slider": {"max": 3}});
    view["session"]["attrs"]["later"] = news();
    view["session"]["later"] = news();
    view["tabs"][0]["layout"]["split"]["later"] = news();
    view["tabs"][0]["layout"]["split"]["first"]["leaf"]["later"] = news();
    view["closes"][0]["by"]["later"] = news();
    view["owed"][0]["later"] = news();
    view["later"] = news();
    view
}

/// `later_view` in a message that also has a field nobody here knows.
fn later_answer() -> Bytes {
    let spec = spec("SESSION_VIEW", "server, to a client");
    let view = serde_json::to_vec(&later_view()).unwrap();
    let id = |n: u32| n.to_be_bytes().to_vec();
    build(spec.byte, &[(1, id(9)), (4, view), (77, b"later".to_vec())])
}

fn view_in(frame: &Bytes) -> SessionView {
    match FromServer::decode(frame).unwrap() {
        FromServer::Client(ToClient::SessionViewed(message)) => *message.view,
        other => panic!("{other:?}"),
    }
}

/// Decoded and written again.
fn through(frame: &Bytes) -> Bytes {
    let mut out = BytesMut::new();
    let view = Box::new(view_in(frame));
    let message = SessionViewed {
        request_id: 1,
        view,
        more: None,
    };
    message.encode(&mut out).unwrap();
    out.freeze()
}

/// Kept by the hub as it keeps its own rows, and sent from there.
fn stored(frame: &Bytes) -> Bytes {
    use phux_core::block::{Block, Owed, PendingClose, Session, Tab, read_row, write_row};
    fn keep<R, W>(sent: &W) -> W
    where
        R: serde::Serialize + serde::de::DeserializeOwned,
        W: serde::Serialize + serde::de::DeserializeOwned,
    {
        let row: R = read_row(&serde_json::to_string(sent).unwrap()).unwrap();
        let kept: R = read_row(&write_row(&row).unwrap()).unwrap();
        serde_json::from_value(serde_json::to_value(&kept).unwrap()).unwrap()
    }
    let mut view = view_in(frame);
    view.session = keep::<Session, _>(&view.session);
    view.tabs = view.tabs.iter().map(keep::<Tab, _>).collect();
    view.closes = view.closes.iter().map(keep::<PendingClose, _>).collect();
    view.owed = view.owed.iter().map(keep::<Owed, _>).collect();
    for BlockView { block, .. } in &mut view.blocks {
        *block = keep::<Block, _>(block);
    }
    let view = Box::new(view);
    let mut out = BytesMut::new();
    let message = SessionViewed {
        request_id: 2,
        view,
        more: None,
    };
    message.encode(&mut out).unwrap();
    out.freeze()
}

type Relay = fn(&Bytes) -> Bytes;

fn json_of(view: &SessionView) -> Value {
    serde_json::to_value(view).unwrap()
}

#[test]
fn unknown_fields_survive_two_relays() {
    let sent = later_answer();
    let relays: [[Relay; 2]; 3] = [[through, through], [stored, through], [stored, stored]];
    for relays in relays {
        let there = relays
            .iter()
            .fold(sent.clone(), |frame, relay| relay(&frame));
        assert_eq!(json_of(&view_in(&there)), later_view());
    }
    // The usual hub changes the number and nothing else, so even the field of
    // the message goes on.
    let mut there = sent.to_vec();
    retag_request(&mut there, 8).unwrap();
    retag_request(&mut there, 7).unwrap();
    let there = Bytes::from(there);
    assert_eq!(route(&there).unwrap().request_id, Some(7));
    assert_eq!(fields(&there)[1..], fields(&sent)[1..]);
}

#[test]
fn an_unknown_creator_is_ordinary_data() {
    let view = view_in(&later_answer());
    let made_by = &view.blocks[0].block.made_by;
    assert_eq!(made_by.creator.as_str(), "future.thing");
    assert_eq!(made_by.flavor.as_str(), "new-kind");
}

#[test]
fn a_request_goes_on_under_who_really_asked() {
    let later = (90, b"later".to_vec());
    for message in messages() {
        let frame = message.frame();
        let Ok(ToServer::Client(asked)) = ToServer::decode(&frame) else {
            continue;
        };
        let spec = asked.spec();
        if route(&frame).unwrap().request_id.is_none() {
            continue;
        }
        let mut sent = fields(&frame);
        sent.push(later.clone());
        let mut frame = build(spec.byte, &sent);
        let person = |n: usize| -> Attribution { sample("Attribution", n) };
        for (request, who) in [(50, person(0)), (60, person(1))] {
            let mut out = BytesMut::new();
            onward(&frame, request, &who, &mut out).unwrap();
            frame = out.freeze();
        }
        let there = route(&frame).unwrap();
        assert_eq!((there.request_id, there.caller), (Some(60), None));
        let got = fields(&frame);
        assert!(got.contains(&later), "{}", spec.name);
        let asked_by = spec.fields.iter().find(|field| field.name == "asked_by");
        let local = |id: u32| id == 1 || id == 3 || asked_by.is_some_and(|f| f.id == id);
        let same = |all: &[(u32, Vec<u8>)]| {
            let rest = all.iter().filter(|(id, _)| !local(*id));
            rest.cloned().collect::<Vec<_>>()
        };
        assert_eq!(same(&got), same(&sent), "{}", spec.name);
        if let Some(field) = asked_by {
            let named: Vec<_> = got.iter().filter(|(id, _)| *id == field.id).collect();
            let [(_, who)] = named[..] else {
                panic!("{}: {} askers", spec.name, named.len())
            };
            assert_eq!(
                serde_json::from_slice::<Attribution>(who).unwrap(),
                person(1)
            );
        }
    }
}

/// Everything that changes something or types says who asked, so no hub has
/// to leave it out.
#[test]
fn every_request_that_acts_has_room_for_who_asked() {
    for name in [
        "APPLY",
        "SEND_INPUT",
        "BLOCK_READ",
        "BLOCK_CALL",
        "ASK_ANSWER",
    ] {
        let spec = spec(name, "client");
        assert!(
            spec.fields.iter().any(|field| field.name == "asked_by"),
            "{name}"
        );
    }
}

#[test]
fn a_stream_keeps_everything_but_its_number() {
    let (one, two) = (StreamId::new(3).unwrap(), StreamId::new(u64::MAX).unwrap());
    let mut moved = 0;
    for message in messages() {
        let frame = message.frame();
        if route(&frame).unwrap().stream != Some(one) {
            assert_eq!(route(&frame).unwrap().stream, None);
            continue;
        }
        moved += 1;
        let mut there = frame.to_vec();
        retag_stream(&mut there, two).unwrap();
        assert_eq!(
            route(&Bytes::from(there.clone())).unwrap().stream,
            Some(two)
        );
        retag_stream(&mut there, one).unwrap();
        assert_eq!(there, frame);
    }
    assert!(moved > 10, "{moved}");
}

#[test]
fn a_request_with_anything_unknown_is_refused_whole() {
    let mut refused = 0;
    for op in record("Op") {
        crate::future::each(&op, |changed| {
            let [frame] = [changed].map(|op| {
                build(
                    FromClient::SPECS
                        .iter()
                        .find(|s| s.name == "APPLY")
                        .unwrap()
                        .byte,
                    &[
                        (1, 5_u32.to_be_bytes().to_vec()),
                        (4, vec![1; 16]),
                        (5, serde_json::to_vec(op).unwrap()),
                    ],
                )
            });
            let Err(error) = ToServer::decode(&frame) else {
                // Free text and whose work it is may hold anything.
                assert!(may_be_new(&op, changed), "{changed}");
                return;
            };
            assert_eq!(error.request_id, Some(5));
            refused += u32::from(error.fault.is_unknown());
        });
    }
    assert!(refused > 100, "{refused}");
}

/// Whether what changed is text a person writes, or in a split or `acts_for`,
/// which are stored as they are.
fn may_be_new(op: &Value, changed: &Value) -> bool {
    let words = [
        "name",
        "project",
        "directory",
        "host_label",
        "id",
        "checkout",
        "branch",
        "host",
        "mission_task",
        "project_link",
        "client",
        "creator",
        "flavor",
        "from",
        "external",
    ];
    match (op, changed) {
        (Value::Object(op), Value::Object(changed)) => {
            op.iter().all(|(name, old)| {
                let new = changed.get(name);
                let free = name == "acts_for" || words.contains(&name.as_str());
                new == Some(old) || free || new.is_some_and(|new| may_be_new(old, new))
            }) && (op.contains_key("axis") || changed.keys().all(|name| op.contains_key(name)))
        }
        (Value::Array(op), Value::Array(changed)) => op
            .iter()
            .zip(changed)
            .all(|(old, new)| may_be_new(old, new)),
        (old, new) => old == new,
    }
}

#[test]
fn a_field_of_a_message_is_never_read_as_another() {
    let frame = Apply {
        request_id: 1,
        caller: None,
        operation: sample::<phux_protocol::v2::Applied>("Applied", 0).operation,
        op: sample("Op", 2),
        options: None,
        asked_by: None,
    };
    let mut out = BytesMut::new();
    frame.encode(&mut out).unwrap();
    let mut twice = fields(&out);
    twice.push(twice[0].clone());
    let error = ToServer::decode(&build(out[4], &twice)).unwrap_err();
    assert!(!error.fault.is_unknown(), "{error}");
}
