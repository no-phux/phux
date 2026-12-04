use super::*;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use phux_client_runtime::control::MirrorError;
use phux_protocol::wire::frame::MirrorOp;

fn ready<T>(call: impl Future<Output = T>) -> T {
    match pin!(call)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("the call is still pending"),
    }
}

fn plane(features: &[ServerFeatureExt]) -> ControlPlane {
    browsing_with_ext(features)
}

#[test]
fn a_mirror_request_is_refused_by_an_older_server_and_answered_by_a_newer() {
    let mut older = plane(&[]);
    assert_eq!(
        older.mirror(None, MirrorOp::Targets).unwrap_err(),
        MirrorError::Unsupported
    );
    assert!(older.take_outbound().is_empty());

    let mut plane = plane(&[ServerFeatureExt::Mirrors]);
    let start = MirrorOp::Start {
        target: "display".to_owned(),
        jpeg: false,
    };
    let call = plane.mirror(Some("box".to_owned()), start.clone()).unwrap();
    let FrameKind::Command {
        request_id,
        command: Command::Mirror { host, op },
    } = decode(&plane.take_outbound()[0])
    else {
        panic!("expected MIRROR");
    };
    assert_eq!((host.as_deref(), op), (Some("box"), start));
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::Json(
                r#"{"session":"mirror-display","surface":4}"#.to_owned(),
            )),
        })
        .unwrap();
    assert_eq!(ready(call).unwrap()["surface"], 4);

    let refused = plane.mirror(None, MirrorOp::Targets).unwrap();
    let FrameKind::Command { request_id, .. } = decode(&plane.take_outbound()[0]) else {
        panic!("expected MIRROR");
    };
    plane
        .feed(command_err(request_id, ErrorCode::Unavailable, "open Rune"))
        .unwrap();
    assert!(matches!(
        ready(refused),
        Err(MirrorError::Refused {
            code: ErrorCode::Unavailable,
            ..
        })
    ));
}

#[test]
fn a_host_checklist_is_refused_by_an_older_server_and_answered_by_a_newer() {
    use phux_client_runtime::control::ChecklistError;

    let mut older = plane(&[]);
    assert!(matches!(
        older.host_checklist(),
        Err(ChecklistError::Unsupported)
    ));
    assert!(older.take_outbound().is_empty());

    let mut plane = plane(&[ServerFeatureExt::HostChecklist]);
    let call = plane.host_checklist().unwrap();
    let FrameKind::Command {
        request_id,
        command: Command::HostChecklist,
    } = decode(&plane.take_outbound()[0])
    else {
        panic!("expected HOST_CHECKLIST");
    };
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::Json(
                r#"{"schema_version":1,"items":[]}"#.to_owned(),
            )),
        })
        .unwrap();
    assert_eq!(ready(call).unwrap()["schema_version"], 1);
}

#[test]
fn an_agent_session_endpoint_is_refused_by_an_older_server_and_answered_by_a_newer() {
    use phux_client_runtime::control::EndpointError;
    use phux_protocol::agent_endpoint::{
        EndpointAnswer, EndpointAuth, EndpointRefusalCode, EndpointSecret, ProviderEndpoint,
    };
    use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};

    let session = phux_protocol::ids::ResourceId::local(7);
    let mut older = plane(&[]);
    assert!(matches!(
        older.agent_session_endpoint(session.clone()),
        Err(EndpointError::Unsupported)
    ));
    assert!(older.take_outbound().is_empty());

    let hello = server_hello()
        .features_ext2(ServerFeatureExt2Set::with(&[
            ServerFeatureExt2::AgentSessionEndpoint,
        ]))
        .build();
    let mut plane = opened(ControlOptions::default(), hello);
    let _ = plane.take_outbound();
    let ask = |plane: &mut ControlPlane| {
        let call = plane.agent_session_endpoint(session.clone()).unwrap();
        let FrameKind::Command {
            request_id,
            command: Command::AgentSessionEndpoint { agent_session_id },
        } = decode(&plane.take_outbound()[0])
        else {
            panic!("expected AGENT_SESSION_ENDPOINT");
        };
        assert_eq!(agent_session_id, session);
        (call, request_id)
    };

    let endpoint = EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "opencode".to_owned(),
        url: "http://127.0.0.1:4096".to_owned(),
        port: 4096,
        auth: EndpointAuth::Basic {
            username: "opencode".to_owned(),
            password: EndpointSecret::new("pw".to_owned()),
        },
    });
    let (call, request_id) = ask(&mut plane);
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::AgentEndpoint(Box::new(endpoint.clone()))),
        })
        .unwrap();
    assert_eq!(ready(call).unwrap(), endpoint);

    let missing = EndpointAnswer::refused(EndpointRefusalCode::Missing, "no registration");
    let (call, request_id) = ask(&mut plane);
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::AgentEndpoint(Box::new(missing.clone()))),
        })
        .unwrap();
    assert_eq!(ready(call).unwrap(), missing);

    let (call, request_id) = ask(&mut plane);
    plane
        .feed(command_err(
            request_id,
            ErrorCode::PermissionDenied,
            "no input",
        ))
        .unwrap();
    assert!(matches!(
        ready(call),
        Err(EndpointError::Refused {
            code: ErrorCode::PermissionDenied,
            ..
        })
    ));
}
