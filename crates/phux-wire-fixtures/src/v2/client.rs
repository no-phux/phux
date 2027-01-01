//! What a client sends.

use bytes::Bytes;
use phux_protocol::caps::CompressionSet;
use phux_protocol::ids::StreamId;
use phux_protocol::v2::client::{
    AgentRegister, Apply, AskAnswer, BlockCall, BlockRead, CallerAttach, CallerDetach,
    CreatorsRead, DataRead, DataWrite, Detach, DetachClients, FlavorsRead, HostRead, Input,
    LeaseClaim, Ping, ReceiptRead, Resize, Resolve, Seen, SendInput, SessionRead, Show, Showing,
    SizeClaim, Subscribe, To, ViewClose, ViewOpen, ViewShown, ViewUp,
};
use phux_protocol::v2::{
    Act, Attribution, Data, FromClient, Hello, Hold, Kept, LogId, Opaque, Open, RunId, Secret,
    Size, SizeUnit, TypedToken,
};

use super::blocks::OPERATION;
use super::{FAR, block, here, sample, session, tab};

pub(super) fn opaque() -> Opaque {
    Opaque::new("acme.x/1", Bytes::from_static(b"opaque"))
}

pub(super) const fn data() -> Data {
    Data(Bytes::from_static(b"data"))
}

pub(super) const SIZE: Size = Size {
    width: 80,
    height: 24,
    unit: Open::Known(SizeUnit::Cells),
    cell: Some((8, 16)),
};

pub(super) const LOG: LogId = LogId::from_bytes([0x10; 16]);

pub(super) fn stream() -> StreamId {
    StreamId::new(3).unwrap_or_else(|| unreachable!("three is not zero"))
}

fn asked_by() -> Kept<Attribution> {
    sample("Attribution", 3)
}

fn hello() -> Hello {
    Hello {
        compression: Some(CompressionSet::all()),
        ssh_origin: Some(Data(Bytes::from_static(b"\0\0\0\x0910.0.0.10\x1f\x90\0"))),
        quic_streams: Some(true),
        platform: Some("macos".to_owned()),
        typed_resume: Some(TypedToken([7; 16])),
        shared: Some(true),
        features: Some(vec!["show".to_owned()]),
        max_chunk_bytes: Some(65536),
        only_looks: Some(true),
        within: Some(vec!["observe@global".to_owned()]),
        ..Hello::new("tui")
    }
}

pub(super) fn messages() -> Vec<FromClient> {
    let mut all = asks();
    all.extend(views());
    all.extend(hands());
    all.extend(calls());
    all
}

fn asks() -> Vec<FromClient> {
    vec![
        hello().into(),
        To {
            request_id: 24,
            computer: "box".to_owned(),
        }
        .into(),
        Ping { nonce: 42 }.into(),
        Detach {}.into(),
        Apply {
            request_id: 1,
            caller: Some(2),
            operation: OPERATION,
            op: sample("Op", 0),
            options: Some(vec![opaque(), opaque()]),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        ReceiptRead {
            request_id: 2,
            caller: Some(2),
            operation: OPERATION,
            asked_by: Some(asked_by().into()),
        }
        .into(),
        HostRead {
            request_id: 3,
            caller: Some(2),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        SessionRead {
            request_id: 4,
            caller: Some(2),
            session: session(1),
            host: Some(FAR),
            name: Some("work".to_owned()),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        Resolve {
            request_id: 5,
            caller: Some(2),
            words: "right".to_owned(),
            of: Some(here(1)),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        FlavorsRead {
            request_id: 6,
            caller: Some(2),
            name: Some("wide".to_owned()),
            creator: Some(super::read("acme.board".into())),
            host: Some(FAR),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        CreatorsRead {
            request_id: 7,
            caller: Some(2),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        Subscribe {
            request_id: 8,
            caller: Some(2),
            to: sample("Subscription", 0),
            asked_by: Some(asked_by().into()),
        }
        .into(),
    ]
}

fn views() -> Vec<FromClient> {
    vec![
        ViewOpen {
            request_id: 9,
            caller: Some(2),
            block: here(1),
            output: "screen".to_owned(),
            formats: vec!["acme.a/1".to_owned(), "acme.b/1".to_owned()],
            size: Some(SIZE),
            after_log: Some(LOG),
            after_run: Some(RunId(2)),
            after: Some(30),
            only_looks: Some(true),
            up: Some(data()),
            answers: Some(true),
            scale: Some(200),
            gives_way: Some(true),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        ViewShown {
            stream: stream(),
            cut: 6,
        }
        .into(),
        ViewClose { stream: stream() }.into(),
    ]
}

fn hands() -> Vec<FromClient> {
    vec![
        Input {
            stream: stream(),
            seq: 11,
            act: Act::Typed,
            format: 1,
            bytes: data(),
        }
        .into(),
        Resize {
            stream: stream(),
            size: SIZE,
            scale: Some(200),
        }
        .into(),
        ViewUp {
            stream: stream(),
            bytes: data(),
        }
        .into(),
        SendInput {
            request_id: 10,
            caller: Some(2),
            operation: OPERATION,
            block: here(1),
            act: Act::Program,
            input: opaque(),
            quiet_ms: Some(1000),
            for_reader: Some("claude".to_owned()),
            run: Some(RunId(2)),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        SizeClaim {
            request_id: 11,
            caller: Some(2),
            block: here(1),
            claim: Hold::Pin,
            asked_by: Some(asked_by().into()),
        }
        .into(),
        LeaseClaim {
            request_id: 12,
            caller: Some(2),
            block: here(1),
            claim: Hold::Take,
            for_ms: Some(60_000),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        Showing {
            session: Some(session(1)),
            tab: Some(tab(1)),
            block: Some(block(1)),
            zoomed: Some(true),
            visible: Some(vec![block(1), block(2)]),
        }
        .into(),
        Seen {
            request_id: 22,
            caller: Some(2),
            looked: sample("Looked", 0),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        DetachClients {
            request_id: 23,
            caller: Some(2),
            session: Some(session(1)),
            asked_by: Some(asked_by().into()),
        }
        .into(),
    ]
}

fn calls() -> Vec<FromClient> {
    vec![
        Show {
            request_id: 13,
            caller: Some(2),
            client: 4,
            block: here(1),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        BlockRead {
            request_id: 14,
            caller: Some(2),
            to: sample("Target", 1),
            method: "log.before".to_owned(),
            args: opaque(),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        BlockCall {
            request_id: 15,
            caller: Some(2),
            to: sample("Target", 2),
            method: "phux.tell/1".to_owned(),
            args: opaque(),
            operation: OPERATION,
            confirm: Some(true),
            within_ms: Some(5000),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        AskAnswer {
            request_id: 16,
            caller: Some(2),
            block: here(1),
            ask: super::read("q1".into()),
            revision: 2,
            operation: OPERATION,
            reply: sample("Reply", 1),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        CallerAttach {
            request_id: 17,
            token: Secret([9; 32]),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        CallerDetach {
            request_id: 18,
            caller: 2,
            asked_by: Some(asked_by().into()),
        }
        .into(),
        AgentRegister {
            request_id: 19,
            conversation: super::read("c-1".into()),
            agent: "claude".to_owned(),
            name: Some("reviewer".to_owned()),
            session: Some(session(1)),
            runs_in: Some(here(1)),
            bound_to: Some(block(1)),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        DataRead {
            request_id: 20,
            caller: Some(2),
            at: sample("DataAt", 1),
            key: "k".to_owned(),
            prefix: Some(true),
            asked_by: Some(asked_by().into()),
        }
        .into(),
        DataWrite {
            request_id: 21,
            caller: Some(2),
            at: sample("DataAt", 0),
            key: "k".to_owned(),
            value: Some(data()),
            expected: Some(3),
            asked_by: Some(asked_by().into()),
        }
        .into(),
    ]
}
