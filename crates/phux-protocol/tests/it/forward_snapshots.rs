//! Byte goldens for `FORWARD_OPEN`, `FORWARD_READ`, `FORWARD_WRITE`,
//! `FORWARD_CLOSE`, the registry's `FORWARD_LISTEN`, `FORWARD_ANNOUNCE`,
//! `FORWARD_LIST`, and `FORWARD_STOP`, their replies, and the forward
//! events, in the `xxd` style of `file_transfer_snapshots.rs`, checked by
//! `wire_snapshots.rs`.

#![allow(clippy::unwrap_used)]

use phux_protocol::forward::{
    ForwardChunk, ForwardDirection, ForwardListener, ForwardOp, ForwardSpec, ForwardTraffic,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};

const fn command(request_id: u32, op: ForwardOp) -> FrameKind {
    FrameKind::Command {
        request_id,
        command: Command::Forward { op },
    }
}

const fn reply(request_id: u32, value: CommandValue) -> FrameKind {
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::OkWith(value),
    }
}

/// `-R 8080:localhost:3000`, as listened and as registered.
fn spec(listen_port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "localhost".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

const fn event(event: phux_protocol::wire::frame::AgentEvent) -> FrameKind {
    FrameKind::Event {
        terminal: None,
        event,
        stamp: None,
    }
}

#[expect(
    clippy::redundant_pub_crate,
    reason = "`pub` alone trips `unreachable_pub`; `wire_snapshots.rs` checks these"
)]
pub(crate) fn fixtures() -> Vec<(&'static str, FrameKind)> {
    vec![
        // FORWARD_OPEN (tag 0x44).
        (
            "snap_command_forward_open",
            command(
                0x21,
                ForwardOp::Open {
                    addr: "localhost".to_owned(),
                    port: 3000,
                },
            ),
        ),
        // FORWARD_OPEN_UNIX (tag 0x58).
        (
            "snap_command_forward_open_unix",
            command(
                0x2b,
                ForwardOp::OpenUnix {
                    path: "/run/app.sock".to_owned(),
                },
            ),
        ),
        // FORWARD_READ (tag 0x45).
        (
            "snap_command_forward_read",
            command(
                0x22,
                ForwardOp::Read {
                    id: 0x0102,
                    max_bytes: 0x0004_0000,
                },
            ),
        ),
        // FORWARD_WRITE (tag 0x46), the last one.
        (
            "snap_command_forward_write_fin",
            command(
                0x23,
                ForwardOp::Write {
                    id: 0x0102,
                    bytes: b"ping".to_vec(),
                    fin: true,
                },
            ),
        ),
        // FORWARD_CLOSE (tag 0x47).
        (
            "snap_command_forward_close",
            command(0x24, ForwardOp::Close { id: 0x0102 }),
        ),
        // AGENT_OFFER (tag 0x4f): no body.
        (
            "snap_command_agent_offer",
            command(0x25, ForwardOp::AgentOffer),
        ),
        // AGENT_REPLY (tag 0x50): SSH_AGENT_FAILURE for request 0x0102.
        (
            "snap_command_agent_reply",
            command(
                0x26,
                ForwardOp::AgentReply {
                    id: 0x0102,
                    message: vec![5],
                },
            ),
        ),
        // agent_request (event tag 0x21): SSH_AGENTC_REQUEST_IDENTITIES.
        (
            "snap_event_agent_request",
            FrameKind::Event {
                terminal: None,
                event: phux_protocol::wire::frame::AgentEvent::SshAgentRequest {
                    id: 0x0102,
                    message: vec![11],
                },
                stamp: None,
            },
        ),
        // FORWARD_OPENED (CommandValue 0x0f).
        (
            "snap_command_result_forward_opened",
            reply(0x21, CommandValue::ForwardOpened(0x0102)),
        ),
        // FORWARD_CHUNK (CommandValue 0x10), the last one.
        (
            "snap_command_result_forward_chunk_eof",
            reply(
                0x22,
                CommandValue::ForwardChunk(ForwardChunk {
                    bytes: b"pong".to_vec(),
                    eof: true,
                }),
            ),
        ),
    ]
    .into_iter()
    .chain(registry_fixtures())
    .collect()
}

/// The listener registry's commands, replies, and events.
fn registry_fixtures() -> Vec<(&'static str, FrameKind)> {
    vec![
        // FORWARD_LISTEN (tag 0x54) on any free port.
        (
            "snap_command_forward_listen",
            command(0x27, ForwardOp::Listen { spec: spec(0) }),
        ),
        // FORWARD_ANNOUNCE (tag 0x55): `-L 8080:localhost:3000`.
        (
            "snap_command_forward_announce",
            command(
                0x28,
                ForwardOp::Announce {
                    spec: ForwardSpec {
                        listen_host: "127.0.0.1".to_owned(),
                        ..spec(8080)
                    },
                },
            ),
        ),
        // FORWARD_LIST (tag 0x56): no body.
        ("snap_command_forward_list", command(0x29, ForwardOp::List)),
        // FORWARD_STOP (tag 0x57).
        (
            "snap_command_forward_stop",
            command(0x2a, ForwardOp::Stop { listener: 0x0103 }),
        ),
        // forward_accepted (event tag 0x23).
        (
            "snap_event_forward_accepted",
            event(phux_protocol::wire::frame::AgentEvent::ForwardAccepted {
                listener: 0x0103,
                forward: 0x0102,
            }),
        ),
        // forward_stopped (event tag 0x24).
        (
            "snap_event_forward_stopped",
            event(phux_protocol::wire::frame::AgentEvent::ForwardStopped { listener: 0x0103 }),
        ),
        // FORWARD_LISTENER (CommandValue 0x11): the listener just bound.
        (
            "snap_command_result_forward_listener",
            reply(
                0x27,
                CommandValue::ForwardListener(Box::new(listener(Some(ForwardTraffic::default())))),
            ),
        ),
        // FORWARD_LISTENERS (CommandValue 0x12): one server listener with
        // one open connection.
        (
            "snap_command_result_forward_listeners",
            reply(
                0x29,
                CommandValue::ForwardListeners(vec![listener(Some(ForwardTraffic {
                    active: 1,
                    to_target: 4,
                    from_target: 4,
                }))]),
            ),
        ),
    ]
}

fn listener(traffic: Option<ForwardTraffic>) -> ForwardListener {
    ForwardListener {
        id: 0x0103,
        direction: ForwardDirection::Remote,
        client_id: 7,
        client_name: "phux-forward".to_owned(),
        spec: spec(8080),
        since_ms: 0x0102_0304,
        traffic,
    }
}
