//! Byte goldens for `AGENT_SESSION_ENDPOINT` (command tag `0x5a`) and its
//! `CommandValue::AgentEndpoint` replies (value tag `0x13`), checked by
//! `wire_snapshots.rs`. The credential in a golden is the placeholder
//! `REDACTED`, never a real one.

use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointRefusalCode, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};

fn reply(request_id: u32, answer: EndpointAnswer) -> FrameKind {
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::OkWith(CommandValue::AgentEndpoint(Box::new(answer))),
    }
}

pub(crate) fn endpoint() -> EndpointAnswer {
    EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "acme".to_owned(),
        url: "http://127.0.0.1:4096".to_owned(),
        port: 4096,
        auth: EndpointAuth::Basic {
            username: "acme".to_owned(),
            password: EndpointSecret::new("REDACTED".to_owned()),
        },
    })
}

pub(crate) fn fixtures() -> Vec<(&'static str, FrameKind)> {
    vec![
        (
            "snap_command_agent_session_endpoint",
            FrameKind::Command {
                request_id: 0x31,
                command: Command::AgentSessionEndpoint {
                    agent_session_id: ResourceId::local(9),
                },
            },
        ),
        (
            "snap_command_result_agent_endpoint",
            reply(0x31, endpoint()),
        ),
        (
            "snap_command_result_agent_endpoint_refused",
            reply(
                0x32,
                EndpointAnswer::refused(EndpointRefusalCode::NotLoopback, "not loopback"),
            ),
        ),
    ]
}
