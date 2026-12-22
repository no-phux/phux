//! What a hub that is older than both ends passes on.

use bytes::{Bytes, BytesMut};
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::Apply;
use phux_protocol::v2::relay::{Numbers, Passing};
use phux_protocol::v2::server::SessionViewed;
use phux_protocol::v2::{
    Attribution, BlockView, FromClient, FromServer, SessionView, ToClient, ToServer,
};
use phux_wire_fixtures::v2::{Sample, messages, record, sample};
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
        "creator": "future.thing", "flavor": "new-kind", "from": "acme", "base": null,
        "later": news(),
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
    use phux_core::block::{Block, PendingClose, Session, Tab, read_row, write_row};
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
    let there = [8, 7].into_iter().fold(sent.clone(), |frame, request| {
        let mut out = BytesMut::new();
        let passing = Passing::from_server(&frame).unwrap();
        passing.pass(asks(request), None, &mut out).unwrap();
        out.freeze()
    });
    let numbers = Passing::from_server(&there).unwrap().numbers();
    assert_eq!(numbers, asks(7));
    assert_eq!(fields(&there)[1..], fields(&sent)[1..]);
}

#[test]
fn an_unknown_creator_is_ordinary_data() {
    let view = view_in(&later_answer());
    let made_by = &view.blocks[0].block.made_by;
    assert_eq!(made_by.creator.as_str(), "future.thing");
    assert_eq!(made_by.flavor.as_str(), "new-kind");
}

const fn asks(request_id: u32) -> Numbers {
    Numbers {
        request_id: Some(request_id),
        stream: None,
    }
}

/// Pass a client's frame through a hub that says `person` asked.
fn relay(frame: &Bytes, to: Numbers, person: Option<&Attribution>) -> Bytes {
    let mut out = BytesMut::new();
    let passing = Passing::from_client(frame).unwrap();
    passing.pass(to, person, &mut out).unwrap();
    out.freeze()
}

/// Every request a client can make, with a name it made up in the place of
/// who asked and a field nobody here knows.
#[test]
fn a_request_goes_on_under_who_really_asked() {
    let person = |n: usize| -> Attribution { sample("Attribution", n) };
    let forged = serde_json::to_vec(&person(2)).unwrap();
    let later = (90, b"later".to_vec());
    let mut passed = 0;
    for message in messages() {
        let frame = message.frame();
        let Ok(passing) = Passing::from_client(&frame) else {
            continue;
        };
        passed += 1;
        let mut sent = fields(&frame);
        sent.retain(|(id, _)| *id != 15);
        sent.extend([(15, forged.clone()), later.clone()]);
        let mut frame = build(frame[4], &sent);
        let numbers = passing.numbers();
        for (request, who) in [(50, person(0)), (60, person(1))] {
            let to = Numbers {
                request_id: numbers.request_id.map(|_| request),
                ..numbers
            };
            frame = relay(&frame, to, Some(&who));
        }
        let name = message.name();
        let there = Passing::from_client(&frame).unwrap();
        assert_eq!(there.numbers().request_id, numbers.request_id.map(|_| 60));
        assert_eq!(there.caller(), None, "{name}");
        let rest = |all: &[(u32, Vec<u8>)]| {
            let rest = all.iter().filter(|(id, _)| ![1, 3, 15].contains(id));
            rest.cloned().collect::<Vec<_>>()
        };
        let got = fields(&frame);
        assert_eq!(rest(&got), rest(&sent), "{name}");
        let named: Vec<_> = got.iter().filter(|(id, _)| *id == 15).collect();
        let [(_, who)] = named[..] else {
            panic!("{name}: {} askers", named.len())
        };
        assert_eq!(
            serde_json::from_slice::<Attribution>(who).unwrap(),
            person(1)
        );
    }
    assert!(passed > 20, "{passed}");
}

/// One id for who asked, so that a hub takes a forged one off even where its
/// own build has no such field, and room for it in everything that is asked.
#[test]
fn every_request_has_room_for_who_asked() {
    for spec in FromClient::SPECS {
        let has = |id: u32, name: &str| {
            let field = spec.fields.iter().find(|field| field.id == id);
            assert!(
                field.is_none_or(|field| field.name == name),
                "{}",
                spec.name
            );
            field.is_some()
        };
        if ["HELLO", "PING"].contains(&spec.name) {
            continue;
        }
        assert_eq!(has(1, "request_id"), has(15, "asked_by"), "{}", spec.name);
        // An identity is asked for by someone who has none yet.
        let new = ["CALLER_ATTACH", "AGENT_REGISTER"].contains(&spec.name);
        assert_eq!(
            has(1, "request_id") && !new,
            has(3, "caller"),
            "{}",
            spec.name
        );
        assert!(
            spec.fields.iter().all(|field| field.id <= 15),
            "{}",
            spec.name
        );
    }
}

/// A connection to another host carries what many clients send, and damage
/// ends it. So nothing may go on that the next host would call damage.
#[test]
fn a_bad_message_stops_at_the_hub() {
    let stream = |n: u8| (2, vec![0, 0, 0, 0, 0, 0, 0, n]);
    let spec = spec("INPUT", "client");
    let whole = messages()
        .into_iter()
        .find(|m| m.name() == "INPUT")
        .unwrap();
    let good = fields(&whole.frame());
    let bad: [Vec<(u32, Vec<u8>)>; 5] = [
        // Two streams: which one is meant?
        [good.clone(), vec![stream(9)]].concat(),
        // Nothing but a stream.
        vec![stream(3)],
        // No stream there is.
        [vec![stream(0)], good[1..].to_vec()].concat(),
        // A caller twice, though `INPUT` has none here.
        [
            good.clone(),
            vec![(3, vec![0, 0, 0, 1]), (3, vec![0, 0, 0, 2])],
        ]
        .concat(),
        // A request that is not a number.
        [good.clone(), vec![(1, vec![0])]].concat(),
    ];
    assert!(Passing::from_client(&build(spec.byte, &good)).is_ok());
    for fields in bad {
        let frame = build(spec.byte, &fields);
        assert!(Passing::from_client(&frame).is_err(), "{fields:?}");
    }
    // One this build does not know may hold a name only a hub may write.
    let unknown = build(0x7C, &[(1, vec![0, 0, 0, 1]), (15, b"{}".to_vec())]);
    let error = Passing::from_client(&unknown).unwrap_err();
    assert!(error.fault.is_unknown());
    assert_eq!(error.request_id, Some(1));
}

/// A number of another kind would reach someone who asked nothing.
#[test]
fn a_message_goes_on_only_with_the_numbers_it_has() {
    for message in messages() {
        let frame = message.frame();
        let from = match message {
            Sample::Up(_) => Passing::from_client(&frame),
            Sample::Down(_) => Passing::from_server(&frame),
        };
        let Ok(from) = from else { continue };
        let has = from.numbers();
        let stream = StreamId::new(u64::MAX);
        for (request_id, stream) in [
            (None, None),
            (Some(5), None),
            (None, stream),
            (Some(5), stream),
        ] {
            let mut out = BytesMut::from(&b"before"[..]);
            let to = Numbers { request_id, stream };
            let same = has.request_id.is_some() == request_id.is_some()
                && has.stream.is_some() == stream.is_some();
            assert_eq!(
                from.pass(to, None, &mut out).is_ok(),
                same,
                "{}",
                message.name()
            );
            if !same {
                assert_eq!(out, b"before"[..]);
                continue;
            }
            let there = out.split_off(6).freeze();
            let there = match message {
                Sample::Up(_) => Passing::from_client(&there),
                Sample::Down(_) => Passing::from_server(&there),
            };
            assert_eq!(there.unwrap().numbers(), to, "{}", message.name());
        }
    }
}

/// Only what a client says about who speaks and who asked is a hub's to
/// remove. A server's own field of the same number goes on.
#[test]
fn a_hub_takes_nothing_off_what_a_server_sent() {
    for message in messages() {
        let mut all = fields(&message.frame());
        all.retain(|(id, _)| ![3, 15].contains(id));
        for id in [3, 14, 15, 16, 90] {
            if !all.iter().any(|(old, _)| *old == id) {
                all.push((id, vec![0, 0, 0, 7]));
            }
        }
        let Ok(passing) = Passing::from_server(&build(message.frame()[4], &all)) else {
            continue;
        };
        let mut out = BytesMut::new();
        passing.pass(passing.numbers(), None, &mut out).unwrap();
        assert_eq!(fields(&out), all, "{}", message.name());
    }
}

/// Greetings and identities are about one connection.
#[test]
fn what_is_about_a_connection_stays_there() {
    let stay = [
        "HELLO",
        "PING",
        "DETACH",
        "CALLER_ATTACH",
        "CALLER_DETACH",
        "AGENT_REGISTER",
        "HELLO_OK",
        "PONG",
        "DETACHED",
        "CALLER_ATTACHED",
        "AGENT_REGISTERED",
    ];
    for message in messages() {
        let frame = message.frame();
        let (passes, creators) = match &message {
            Sample::Up(up) => (
                Passing::from_client(&frame).is_ok(),
                matches!(up, ToServer::Creator(_)),
            ),
            Sample::Down(down) => (
                Passing::from_server(&frame).is_ok(),
                matches!(down, FromServer::Creator(_)),
            ),
        };
        let name = message.name();
        assert_eq!(passes, !creators && !stay.contains(&name), "{name}");
    }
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
pub fn may_be_new(op: &Value, changed: &Value) -> bool {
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
        "base",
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
