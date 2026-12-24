//! What the server sends a client.

use phux_protocol::caps::CompressionSet;
use phux_protocol::v2::server::{
    AgentRegistered, Answered, AppliedOk, BlockResult, CallerAttached, Creators, CutBegin,
    CutChunk, CutReady, DataValue, Detached, Done, EventSent, Failed, Flavors, HelloOk, HostViewed,
    LogGap, LogRecord, NotKnown, Output, Pong, Resolved, SessionViewed, Snapshot, ViewDown,
    ViewEnd, ViewOpened, ViewRefused,
};
use phux_protocol::v2::{
    DeliveryKind, EndWhy, Failure, RunId, Secret, Stamp, ToClient, TypedToken, Verdict,
};
use phux_protocol::wire::frame::ErrorCode;

use super::blocks::{OPERATION, SERVER};
use super::client::{LOG, SIZE, data, opaque, stream};
use super::{HOST, here, sample, session};

pub(super) fn messages() -> Vec<ToClient> {
    let mut all = answers();
    all.extend(views());
    all.extend(results());
    all
}

fn answers() -> Vec<ToClient> {
    vec![
        HelloOk {
            major: 2,
            minor: 0,
            patch: 0,
            server: SERVER,
            max_chunk_bytes: 65536,
            compression: Some(CompressionSet::all()),
            typed_stream: Some(TypedToken([8; 16])),
            typed_resumed: Some(12),
            host: HOST,
            client: 4,
            you: Some(sample("Attribution", 0)),
            features: Some(vec!["forward".to_owned()]),
            program: "2.0.0".to_owned(),
        }
        .into(),
        Pong { nonce: 42 }.into(),
        Failed {
            request_id: Some(1),
            code: ErrorCode::PreconditionFailed,
            message: "the tab is locked".to_owned(),
            refusal: Some(sample("Refusal", 0)),
            outcome: Some(Failure::Refused),
            operation: Some(OPERATION),
        }
        .into(),
        NotKnown { byte: 0x7C }.into(),
        Detached {
            reason: Some(1),
            message: Some("bye".to_owned()),
        }
        .into(),
        Done {
            request_id: 8,
            operation: Some(OPERATION),
        }
        .into(),
        AppliedOk {
            request_id: 1,
            applied: sample("Applied", 0),
        }
        .into(),
        HostViewed {
            request_id: 3,
            view: sample("HostView", 0),
            more: Some(true),
        }
        .into(),
        SessionViewed {
            request_id: 4,
            view: sample("SessionView", 0),
            more: Some(true),
        }
        .into(),
        Resolved {
            request_id: 5,
            matches: sample("Matches", 0),
            more: Some(true),
        }
        .into(),
        Flavors {
            request_id: 6,
            matches: sample("FlavorList", 0),
            options: vec![opaque()],
            more: Some(true),
        }
        .into(),
        Creators {
            request_id: 7,
            list: sample("CreatorList", 0),
            more: Some(true),
        }
        .into(),
        EventSent {
            host: HOST,
            session: Some(session(1)),
            view: Some(41),
            live: Some(10),
            event: sample("Event", 24),
            body: Some(opaque()),
            more: Some(true),
            operation: Some(OPERATION),
        }
        .into(),
    ]
}

fn views() -> Vec<ToClient> {
    let stream = stream();
    vec![
        ViewOpened {
            request_id: 9,
            stream,
            delivery: DeliveryKind::Stream,
            format: "acme.a/1".to_owned(),
            run: RunId(2),
            input: vec!["acme.stroke/1".to_owned()],
            log: Some(LOG),
        }
        .into(),
        ViewRefused {
            stream,
            input: Some(11),
            refusal: sample("Refusal", 0),
            message: "someone else is typing".to_owned(),
        }
        .into(),
        CutBegin {
            stream,
            cut: 1,
            after: 30,
            size: Some(SIZE),
            format: "acme.a/1".into(),
            leaves_out: Some(true),
        }
        .into(),
        CutChunk {
            stream,
            cut: 1,
            index: 0,
            bytes: data(),
        }
        .into(),
        CutReady { stream, cut: 1 }.into(),
        Output {
            stream,
            cut: 1,
            seq: 31,
            bytes: data(),
        }
        .into(),
        LogRecord {
            stream,
            run: RunId(2),
            seq: 5,
            at: Stamp(9),
            kind: "said".into(),
            withheld: Some(true),
            source_seq: Some(4),
            by: Some(sample("Attribution", 4)),
            body: data(),
        }
        .into(),
        LogGap {
            stream,
            run: RunId(2),
            from: 1,
            to: 4,
        }
        .into(),
        Snapshot {
            stream,
            version: 6,
            size: Some(SIZE),
            format: "acme.a/1".into(),
            body: data(),
        }
        .into(),
        ViewDown {
            stream,
            bytes: data(),
        }
        .into(),
        ViewEnd {
            stream,
            why: EndWhy::RunEnded,
            last: Some(31),
            message: Some("it exited".to_owned()),
        }
        .into(),
    ]
}

fn results() -> Vec<ToClient> {
    vec![
        BlockResult {
            request_id: 14,
            result: opaque(),
            operation: Some(OPERATION),
        }
        .into(),
        Answered {
            request_id: 16,
            verdict: Verdict::Refused,
            why: Some("not now".to_owned()),
            operation: Some(OPERATION),
        }
        .into(),
        CallerAttached {
            request_id: 17,
            caller: 2,
            you: sample("Attribution", 3),
        }
        .into(),
        AgentRegistered {
            request_id: 19,
            caller: 3,
            block: here(1),
            token: Secret([9; 32]),
        }
        .into(),
        DataValue {
            request_id: 20,
            key: Some("k".to_owned()),
            value: Some(data()),
            revision: Some(3),
            more: Some(true),
        }
        .into(),
    ]
}
