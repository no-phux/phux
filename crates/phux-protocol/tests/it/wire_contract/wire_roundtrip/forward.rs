//! `FORWARD_*` commands and replies: decoder bounds. Their round trips at
//! the accepted bounds run over the wire-schema sample corpus
//! (`src/wire/decode/wire_schema/roundtrip_tests.rs`).

use super::{BytesMut, Command, CommandResult, CommandValue, DecodeError, FrameKind};
use phux_protocol::forward::{
    ForwardChunk, ForwardDirection, ForwardListener, ForwardOp, ForwardSpec,
    MAX_AGENT_MESSAGE_BYTES, MAX_FORWARD_ADDR_BYTES, MAX_FORWARD_CHUNK_BYTES,
    MAX_FORWARD_CLIENT_NAME_BYTES, MAX_FORWARD_LISTENERS, agent_answer_type, sign_request_key,
};
use phux_protocol::wire::frame::AgentEvent;

const fn agent_request(id: u64, message: Vec<u8>) -> FrameKind {
    FrameKind::Event {
        terminal: None,
        event: AgentEvent::SshAgentRequest { id, message },
        stamp: None,
    }
}

fn decoded(frame: &FrameKind) -> Result<FrameKind, DecodeError> {
    let mut encoded = BytesMut::new();
    frame.encode(&mut encoded);
    FrameKind::decode(&encoded).map(|(decoded, tail)| {
        assert!(tail.is_empty());
        decoded
    })
}

const fn command(op: ForwardOp) -> FrameKind {
    FrameKind::Command {
        request_id: 5,
        command: Command::Forward { op },
    }
}

const fn reply(value: CommandValue) -> FrameKind {
    FrameKind::CommandResult {
        request_id: 5,
        result: CommandResult::OkWith(value),
    }
}

fn spec() -> ForwardSpec {
    ForwardSpec {
        listen_host: "localhost".to_owned(),
        listen_port: 8080,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

fn listener() -> ForwardListener {
    ForwardListener {
        id: 1,
        direction: ForwardDirection::Remote,
        client_id: 2,
        client_name: "phux-forward".to_owned(),
        spec: spec(),
        since_ms: 3,
        traffic: None,
    }
}

fn max_read() -> u32 {
    u32::try_from(MAX_FORWARD_CHUNK_BYTES).unwrap()
}

#[test]
fn forward_decoders_refuse_what_exceeds_the_bounds() {
    for frame in [
        command(ForwardOp::Open {
            addr: "x".repeat(MAX_FORWARD_ADDR_BYTES + 1),
            port: 1,
        }),
        command(ForwardOp::OpenUnix {
            path: "/".repeat(phux_protocol::forward::MAX_FORWARD_UNIX_PATH_BYTES + 1),
        }),
        command(ForwardOp::Read {
            id: 1,
            max_bytes: max_read() + 1,
        }),
        command(ForwardOp::Write {
            id: 1,
            bytes: vec![0; MAX_FORWARD_CHUNK_BYTES + 1],
            fin: false,
        }),
        reply(CommandValue::ForwardChunk(ForwardChunk {
            bytes: vec![0; MAX_FORWARD_CHUNK_BYTES + 1],
            eof: true,
        })),
        command(ForwardOp::AgentReply {
            id: 1,
            message: vec![5; MAX_AGENT_MESSAGE_BYTES + 1],
        }),
        command(ForwardOp::Listen {
            spec: ForwardSpec {
                listen_host: "x".repeat(MAX_FORWARD_ADDR_BYTES + 1),
                ..spec()
            },
        }),
        command(ForwardOp::Announce {
            spec: ForwardSpec {
                host: "x".repeat(MAX_FORWARD_ADDR_BYTES + 1),
                ..spec()
            },
        }),
        reply(CommandValue::ForwardListener(Box::new(ForwardListener {
            client_name: "n".repeat(MAX_FORWARD_CLIENT_NAME_BYTES + 1),
            ..listener()
        }))),
        reply(CommandValue::ForwardListeners(vec![
            listener();
            MAX_FORWARD_LISTENERS
                + 1
        ])),
    ] {
        assert_eq!(
            decoded(&frame).unwrap_err(),
            DecodeError::ForwardLimitExceeded
        );
    }
}

/// An over-long `agent_request` is opaque to the receiver, never a request
/// it could act on, and never a failed frame.
#[test]
fn an_over_long_agent_request_decodes_as_an_unknown_event() {
    let frame = agent_request(1, vec![13; MAX_AGENT_MESSAGE_BYTES + 1]);
    assert!(matches!(
        decoded(&frame).unwrap(),
        FrameKind::Event {
            event: AgentEvent::Unknown { tag: 0x21, .. },
            ..
        }
    ));
}

/// Only list and sign have an answer type, so only they are forwarded; a
/// sign request's key is its first string, and a short one has none.
#[test]
fn only_list_and_sign_requests_are_forwardable() {
    assert_eq!(agent_answer_type(&[11]), Some(12));
    assert_eq!(agent_answer_type(&[13, 0, 0, 0, 0]), Some(14));
    for other in 0..=u8::MAX {
        if other != 11 && other != 13 {
            assert_eq!(agent_answer_type(&[other]), None, "type {other}");
        }
    }
    assert_eq!(agent_answer_type(&[]), None);

    let sign = [13, 0, 0, 0, 3, b'k', b'e', b'y', 0, 0, 0, 0];
    assert_eq!(sign_request_key(&sign), Some(&b"key"[..]));
    assert_eq!(sign_request_key(&[13, 0, 0, 0, 9, b'k']), None);
    assert_eq!(sign_request_key(&[13, 0, 0]), None);
    assert_eq!(sign_request_key(&[11]), None);
}

/// A direction byte this build does not know turns the reply into an error
/// rather than reading as either direction.
#[test]
fn a_listener_with_an_unknown_direction_is_refused() {
    let encode = |direction| {
        let mut encoded = BytesMut::new();
        reply(CommandValue::ForwardListener(Box::new(ForwardListener {
            direction,
            ..listener()
        })))
        .encode(&mut encoded);
        encoded
    };
    let (local, mut remote) = (
        encode(ForwardDirection::Local),
        encode(ForwardDirection::Remote),
    );
    let at = local
        .iter()
        .zip(remote.iter())
        .position(|(a, b)| a != b)
        .unwrap();
    remote[at] = 2;
    // A reply this build cannot read is an error result, never a listener.
    let (frame, _) = FrameKind::decode(&remote).unwrap();
    assert!(
        matches!(
            &frame,
            FrameKind::CommandResult {
                result: CommandResult::Error { message, .. },
                ..
            } if message.contains("ForwardListener.direction")
        ),
        "{frame:?}"
    );
}

/// A truncated forward event is opaque to the receiver, never one it acts on.
#[test]
fn a_truncated_forward_event_decodes_as_an_unknown_event() {
    for (tag, body) in [(0x23, vec![0; 12]), (0x24, vec![0; 4])] {
        let frame = FrameKind::Event {
            terminal: None,
            event: AgentEvent::Unknown {
                tag,
                body: body.clone(),
            },
            stamp: None,
        };
        assert_eq!(decoded(&frame).unwrap(), frame, "tag {tag:#x}");
    }
}

/// `localhost` and the names under it are loopback, and nothing else is:
/// both sides decide from the text alone.
#[test]
fn localhost_names_are_loopback_and_nothing_else_is() {
    use phux_protocol::forward::is_localhost_name;
    for name in [
        "localhost",
        "app.localhost",
        "a.b.localhost",
        "LOCALHOST",
        "localhost.",
        "App.LocalHost.",
    ] {
        assert!(is_localhost_name(name), "{name}");
    }
    for name in [
        ".localhost",
        "a..localhost",
        "app.localhost..",
        "localhost..",
        "applocalhost",
        "example.com",
        "127.0.0.1",
    ] {
        assert!(!is_localhost_name(name), "{name}");
    }
}
