//! `AGENT_SESSION_ENDPOINT` requests and answers round-trip, tolerate a
//! newer server, and never print their credential.

use super::{BytesMut, Command, FrameKind};
use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointRefusalCode, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::ids::{ResourceId, SatelliteHost};
use phux_protocol::wire::frame::{CommandResult, CommandValue};

fn round_trip(frame: &FrameKind) -> FrameKind {
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    let (decoded, rest) = FrameKind::decode(&buf).expect("decode");
    assert!(rest.is_empty());
    decoded
}

const fn reply(value: CommandValue) -> FrameKind {
    FrameKind::CommandResult {
        request_id: 5,
        result: CommandResult::OkWith(value),
    }
}

#[test]
fn requests_round_trip_for_local_and_satellite_sessions() {
    for agent_session_id in [
        ResourceId::local(3),
        ResourceId::Satellite {
            host: SatelliteHost::new("edge"),
            id: 4,
        },
    ] {
        let frame = FrameKind::Command {
            request_id: 2,
            command: Command::AgentSessionEndpoint { agent_session_id },
        };
        assert_eq!(round_trip(&frame), frame);
    }
}

#[test]
fn every_answer_round_trips_and_prints_redacted() {
    let mut answers = vec![
        EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "acme".to_owned(),
            url: "http://[::1]:49374".to_owned(),
            port: 49374,
            auth: EndpointAuth::Basic {
                username: "acme".to_owned(),
                password: EndpointSecret::new("s3cret-value".to_owned()),
            },
        }),
        EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "acme".to_owned(),
            url: "http://127.0.0.1:1".to_owned(),
            port: 1,
            auth: EndpointAuth::None,
        }),
    ];
    for code in [
        EndpointRefusalCode::NoEndpoint,
        EndpointRefusalCode::ForwardDisabled,
        EndpointRefusalCode::NoProcess,
        EndpointRefusalCode::NotSharedService,
        EndpointRefusalCode::Missing,
        EndpointRefusalCode::Untrusted,
        EndpointRefusalCode::Malformed,
        EndpointRefusalCode::Stale,
        EndpointRefusalCode::NotLoopback,
    ] {
        answers.push(EndpointAnswer::refused(code, code.as_str()));
    }
    for answer in answers {
        let frame = reply(CommandValue::AgentEndpoint(Box::new(answer)));
        let decoded = round_trip(&frame);
        assert_eq!(decoded, frame);
        let printed = format!("{decoded:?}");
        assert!(!printed.contains("s3cret"), "{printed}");
    }
}
