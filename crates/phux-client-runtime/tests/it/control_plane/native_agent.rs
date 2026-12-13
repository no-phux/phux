//! Consumer contract: native intents never become PTY input or replay on loss.

use phux_client_runtime::control::{ControlOptions, ControlPlane, Event};
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::ids::SessionKey;
use phux_protocol::native_agent::{
    MAX_NATIVE_PENDING, NativeCommandResult, NativeDisposition, NativeIntegration,
    NativeIntegrationCatalog, NativeIntent, NativeRequest, SpawnedNativeAgent,
};
use phux_protocol::wire::frame::{
    AgentEvent, Command, CommandResult, CommandValue, ErrorCode, FrameKind,
};
use phux_protocol::{PROTOCOL_VERSION, ResourceId};

use crate::embedded;
use phux_wire_fixtures::command_err;

fn manual() -> ControlOptions {
    ControlOptions {
        automatic_lifecycle: false,
        ..ControlOptions::default()
    }
}

fn connected() -> ControlPlane {
    let mut plane = embedded::opened(
        manual(),
        super::hello_ok_ext(&[ServerFeatureExt::NativeAgent]),
    );
    plane.take_events();
    plane.take_outbound();
    plane
}

const AGENT: ResourceId = ResourceId::local(22);

/// Submit `prompt()` to `AGENT`; returns its operation and request ids.
fn submit(plane: &mut ControlPlane) -> (u64, u32) {
    let operation_id = plane
        .native_agent_command(&AGENT, "activation-A", prompt())
        .unwrap();
    let (request_id, _) = sent(plane);
    (operation_id, request_id)
}

fn answer_receipt(plane: &mut ControlPlane, request_id: u32, receipt: &NativeCommandResult) {
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::Json(
                serde_json::to_string(receipt).unwrap(),
            )),
        })
        .unwrap();
}

fn prompt() -> NativeIntent {
    NativeIntent::Prompt {
        text: "hello SDK".into(),
    }
}

fn sent(plane: &mut ControlPlane) -> (u32, u64) {
    let frames = plane.take_outbound();
    assert_eq!(frames.len(), 1);
    match embedded::decode(&frames[0]) {
        FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        } => {
            let NativeRequest::Command {
                agent_session_id,
                command,
            } = request.into_request()
            else {
                panic!("dedicated command")
            };
            assert_eq!(agent_session_id, AGENT);
            assert_eq!(command.activation, "activation-A");
            assert_eq!(command.intent, prompt());
            (request_id, command.operation_id)
        }
        other => panic!("native command must not emit PTY input: {other:?}"),
    }
}

#[test]
fn requires_native_capability_before_scheduling() {
    let mut plane = embedded::opened(manual(), embedded::hello_ok(PROTOCOL_VERSION.patch));
    plane.take_outbound();
    assert_eq!(
        plane.native_agent_command(&AGENT, "activation-A", prompt()),
        None,
        "a successful legacy handshake does not authorize a new command tag"
    );
    assert!(plane.take_outbound().is_empty());
}

#[test]
fn validates_before_scheduling_and_bounds_pending_commands() {
    let mut offline = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    assert_eq!(
        offline.native_agent_command(&AGENT, "activation-A", prompt()),
        None
    );
    assert!(offline.take_outbound().is_empty());
    let mut plane = connected();
    for intent in [
        NativeIntent::Prompt {
            text: "  \n".into(),
        },
        NativeIntent::Prompt {
            text: "x".repeat(16 * 1024),
        },
        NativeIntent::Interrupt {
            turn_id: String::new(),
        },
        NativeIntent::Answer {
            question_id: String::new(),
            response: serde_json::json!({"confirmed": true}),
        },
    ] {
        assert_eq!(
            plane.native_agent_command(&AGENT, "activation-A", intent),
            None
        );
    }
    assert_eq!(plane.native_agent_command(&AGENT, "", prompt()), None);
    assert_eq!(
        plane.native_agent_command(&AGENT, &"a".repeat(16 * 1024), prompt()),
        None,
        "the complete request must fit even when the intent alone is valid"
    );
    assert!(plane.take_outbound().is_empty());
    assert!(plane.take_events().is_empty());
    let mut ids = std::collections::HashSet::new();
    for _ in 0..MAX_NATIVE_PENDING {
        let id = plane
            .native_agent_command(&AGENT, "activation-A", prompt())
            .unwrap();
        assert_ne!(id, 0);
        assert!(ids.insert(id));
        assert_eq!(sent(&mut plane).1, id);
    }
    assert_eq!(
        plane.native_agent_command(&AGENT, "activation-A", prompt()),
        None
    );
    assert!(plane.take_outbound().is_empty());
}

#[test]
fn keeps_all_native_dispositions_and_provider_detail_without_input_receipts() {
    let mut plane = connected();
    for disposition in [
        NativeDisposition::Admitted,
        NativeDisposition::Queued,
        NativeDisposition::Completed,
        NativeDisposition::Refused,
        NativeDisposition::Unknown,
    ] {
        let (operation_id, request_id) = submit(&mut plane);
        let receipt = NativeCommandResult {
            operation_id,
            disposition,
            detail: Some("SDK submission only".into()),
        };
        answer_receipt(&mut plane, request_id, &receipt);
        let events = plane.take_events();
        assert_eq!(events.len(), 1);
        assert!(matches!(&events[0], Event::NativeAgentResult {
            agent_session_id, operation_id: received, disposition: actual, detail,
        } if *agent_session_id == AGENT && *received == operation_id && *actual == disposition && detail.as_deref() == Some("SDK submission only")));
        assert!(events[0].is_lossless());
    }
}

#[test]
fn lost_receipt_is_unknown_and_never_replays_on_reconnect() {
    let mut plane = connected();
    let (operation_id, _) = submit(&mut plane);
    plane.connection_lost(Some("ack lost".into()));
    let events = plane.take_events();
    assert_eq!(events.iter().filter(|event| matches!(event, Event::NativeAgentResult { operation_id: id, disposition: NativeDisposition::Unknown, .. } if *id == operation_id)).count(), 1);
    embedded::reopen(&mut plane, embedded::hello_ok(PROTOCOL_VERSION.patch));
    assert!(!plane.take_outbound().iter().any(|bytes| matches!(
        embedded::decode(bytes),
        FrameKind::Command {
            command: Command::NativeAgent { .. },
            ..
        }
    )));
}

#[test]
fn mismatched_receipt_is_unknown_and_later_provider_completion_preserves_exact_agent() {
    let mut plane = connected();
    let (operation_id, request_id) = submit(&mut plane);
    let receipt = NativeCommandResult {
        operation_id: operation_id.wrapping_add(1),
        disposition: NativeDisposition::Completed,
        detail: None,
    };
    answer_receipt(&mut plane, request_id, &receipt);
    assert!(matches!(
        plane.take_events().as_slice(),
        [Event::NativeAgentResult {
            disposition: NativeDisposition::Unknown,
            ..
        }]
    ));
    // The event can be scoped to a parent terminal; its explicit agent identity
    // must not be replaced with that terminal or the latest child.
    plane
        .feed(FrameKind::Event {
            terminal: Some(ResourceId::local(7)),
            stamp: None,
            event: AgentEvent::NativeAgentResult {
                agent_session_id: AGENT,
                operation_id,
                disposition: NativeDisposition::Completed,
                detail: Some("provider finished".into()),
            },
        })
        .unwrap();
    assert!(
        matches!(plane.take_events().as_slice(), [Event::NativeAgentResult {
        agent_session_id, operation_id: id, disposition: NativeDisposition::Completed, detail,
    }] if *agent_session_id == AGENT && *id == operation_id && detail.as_deref() == Some("provider finished"))
    );
}

#[test]
fn broker_refusal_is_not_fabricated_as_delivery() {
    let mut plane = connected();
    let (_, request_id) = submit(&mut plane);
    plane
        .feed(command_err(
            request_id,
            ErrorCode::PermissionDenied,
            "question already answered",
        ))
        .unwrap();
    assert!(
        matches!(plane.take_events().as_slice(), [Event::NativeAgentResult {
        disposition: NativeDisposition::Refused, detail, ..
    }] if detail.as_deref() == Some("question already answered"))
    );
}

/// `UNSUPPORTED` promises nothing ran, so it is refused; an unreadable reply
/// or a newer server's code may mean the prompt landed, so it is unknown
/// and the caller does not re-prompt.
#[test]
fn unsupported_is_refused_and_unreadable_or_newer_codes_are_unknown() {
    for (code, expected) in [
        (ErrorCode::Unsupported, NativeDisposition::Refused),
        (ErrorCode::UNREADABLE_REPLY, NativeDisposition::Unknown),
        (ErrorCode::Unknown(299), NativeDisposition::Unknown),
    ] {
        let mut plane = connected();
        let (_, request_id) = submit(&mut plane);
        plane
            .feed(command_err(request_id, code, "newer server"))
            .unwrap();
        assert!(
            matches!(plane.take_events().as_slice(), [Event::NativeAgentResult {
                disposition, ..
            }] if *disposition == expected),
            "{code:?}"
        );
    }
}

/// A connection with `NativeAgentLaunch` and the runtime's own lifecycle, so
/// a successful launch's graph read is queued as production does it. The
/// handshake's own graph read is answered here, so the next one is the
/// launch's.
fn launch_connected() -> ControlPlane {
    let mut plane = embedded::opened(
        ControlOptions::default(),
        super::hello_ok_ext(&[
            ServerFeatureExt::NativeAgent,
            ServerFeatureExt::NativeAgentLaunch,
        ]),
    );
    let frames: Vec<FrameKind> = plane
        .take_outbound()
        .iter()
        .map(|bytes| embedded::decode(bytes))
        .collect();
    if let Some(request_id) = super::state_read(&frames) {
        plane
            .feed(phux_wire_fixtures::command_value(
                request_id,
                CommandValue::State(embedded::snapshot()),
            ))
            .expect("the handshake's graph read");
    }
    plane.take_events();
    plane.take_outbound();
    plane
}

const KEY: [u8; 16] = [7; 16];

const fn session() -> SessionKey {
    SessionKey::new(KEY).expect("nonzero session key")
}

/// The next native request, skipping the lifecycle frames a handshake and
/// graph read queue.
fn native_request(plane: &mut ControlPlane) -> (u32, NativeRequest) {
    for bytes in plane.take_outbound() {
        if let FrameKind::Command {
            request_id,
            command: Command::NativeAgent { request },
        } = embedded::decode(&bytes)
        {
            return (request_id, request.into_request());
        }
    }
    panic!("no native request was sent");
}

fn state_reads(plane: &mut ControlPlane) -> usize {
    let frames: Vec<FrameKind> = plane
        .take_outbound()
        .iter()
        .map(|b| embedded::decode(b))
        .collect();
    super::state_read(&frames).into_iter().count()
}

fn catalog_reply(request_id: u32) -> FrameKind {
    let catalog = NativeIntegrationCatalog {
        integrations: vec![NativeIntegration {
            integration: "opencode".into(),
            display_name: Some("OpenCode".into()),
            native_available: true,
            native_detail: None,
            auth_command: None,
        }],
    };
    FrameKind::CommandResult {
        request_id,
        result: CommandResult::OkWith(CommandValue::Json(serde_json::to_string(&catalog).unwrap())),
    }
}

fn launched() -> SpawnedNativeAgent {
    SpawnedNativeAgent {
        parent: ResourceId::local(30),
        agent: ResourceId::local(31),
        activation: "activation-launch".into(),
    }
}

#[test]
fn catalog_and_launch_require_the_native_launch_capability() {
    let mut plane = connected();
    assert_eq!(plane.list_native_integrations(), None);
    assert_eq!(
        plane.launch_native_integration("opencode", session(), "/work"),
        None
    );
    assert!(plane.take_outbound().is_empty(), "no bit, no request");
}

#[test]
fn lists_integrations_and_surfaces_the_catalog_reply_losslessly() {
    let mut plane = launch_connected();
    let request_id = plane.list_native_integrations().expect("a catalog request");
    let (sent_id, request) = native_request(&mut plane);
    assert_eq!(sent_id, request_id);
    assert_eq!(request, NativeRequest::ListIntegrations {});
    plane.feed(catalog_reply(request_id)).unwrap();
    let events = plane.take_events();
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], Event::CommandResult {
        request_id: id,
        result: CommandResult::OkWith(CommandValue::Json(json)),
    } if *id == request_id && json.contains("native_available")));
    assert!(events[0].is_lossless());
}

#[test]
fn launches_the_exact_integration_session_and_cwd_then_reads_the_graph() {
    let mut plane = launch_connected();
    let request_id = plane
        .launch_native_integration("opencode", session(), "/work/project")
        .expect("a launch request");
    let (sent_id, request) = native_request(&mut plane);
    assert_eq!(sent_id, request_id);
    assert_eq!(
        request,
        NativeRequest::LaunchIntegration {
            integration: "opencode".into(),
            session: session(),
            cwd: "/work/project".into(),
        }
    );
    let receipt = launched();
    plane
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::Json(
                serde_json::to_string(&receipt).unwrap(),
            )),
        })
        .unwrap();
    assert!(
        matches!(plane.take_events().as_slice(), [Event::CommandResult {
        request_id: id,
        result: CommandResult::OkWith(CommandValue::Json(json)),
    }] if *id == request_id && json.contains("activation-launch"))
    );
    // A native launch emits no RESOURCE_SPAWNED: the reply itself earns a
    // graph read that can list the exact new agent.
    assert_eq!(state_reads(&mut plane), 1, "a successful launch refreshes");
}

#[test]
fn a_refused_launch_starts_nothing_and_keeps_the_server_code() {
    let mut plane = launch_connected();
    let request_id = plane
        .launch_native_integration("opencode", session(), "/work")
        .expect("a launch request");
    let _ = native_request(&mut plane);
    plane
        .feed(command_err(
            request_id,
            ErrorCode::PermissionDenied,
            "native integration launch requires human Create+Bind+Input authority",
        ))
        .unwrap();
    assert!(
        matches!(plane.take_events().as_slice(), [Event::CommandResult {
        request_id: id,
        result: CommandResult::Error { code: ErrorCode::PermissionDenied, .. },
    }] if *id == request_id)
    );
    assert_eq!(state_reads(&mut plane), 0, "a refusal started nothing");
}

#[test]
fn launch_is_single_flight_and_validates_before_scheduling() {
    let mut plane = launch_connected();
    assert_eq!(
        plane.launch_native_integration("", session(), "/work"),
        None
    );
    assert_eq!(
        plane.launch_native_integration("opencode", session(), "relative"),
        None
    );
    assert_eq!(
        plane.launch_native_integration("opencode", session(), ""),
        None
    );
    assert!(plane.take_outbound().is_empty());
    let first = plane.launch_native_integration("opencode", session(), "/work");
    assert!(first.is_some());
    assert_eq!(
        plane.launch_native_integration("opencode", session(), "/work"),
        None,
        "one launch in flight"
    );
    let catalog = plane.list_native_integrations();
    assert!(catalog.is_some());
    assert_eq!(
        plane.list_native_integrations(),
        None,
        "one catalog read in flight"
    );
}

#[test]
fn lost_catalog_and_launch_receipts_are_unknown_and_never_replay() {
    let mut plane = launch_connected();
    let catalog = plane.list_native_integrations().unwrap();
    let launch = plane
        .launch_native_integration("opencode", session(), "/work")
        .unwrap();
    plane.connection_lost(Some("ack lost".into()));
    let events = plane.take_events();
    for request_id in [catalog, launch] {
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::CommandResult {
                    request_id: id,
                    result: CommandResult::Error { code: ErrorCode::InputDeliveryUnknown, .. },
                } if *id == request_id))
                .count(),
            1,
            "one Unknown receipt per lost native request"
        );
    }
    embedded::reopen(
        &mut plane,
        super::hello_ok_ext(&[
            ServerFeatureExt::NativeAgent,
            ServerFeatureExt::NativeAgentLaunch,
        ]),
    );
    assert!(!plane.take_outbound().iter().any(|bytes| matches!(
        embedded::decode(bytes),
        FrameKind::Command {
            command: Command::NativeAgent { .. },
            ..
        }
    )));
}

#[test]
fn close_retires_native_catalog_and_launch_as_unknown() {
    let mut plane = launch_connected();
    let catalog = plane.list_native_integrations().unwrap();
    let launch = plane
        .launch_native_integration("opencode", session(), "/work")
        .unwrap();
    plane.close();
    let events = plane.take_events();
    for request_id in [catalog, launch] {
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::CommandResult {
                request_id: id,
                result: CommandResult::Error { code: ErrorCode::InputDeliveryUnknown, .. },
            } if *id == request_id)),
            "a closed connection retires {request_id} without replay"
        );
    }
}

#[test]
fn forgetting_exact_native_requests_unblocks_only_those() {
    let mut plane = launch_connected();
    let (_, native_id) = submit(&mut plane);
    let catalog = plane.list_native_integrations().unwrap();
    let launch = plane
        .launch_native_integration("opencode", session(), "/work")
        .unwrap();
    plane.take_outbound();

    assert!(plane.forget_native_request(catalog));
    assert!(plane.forget_native_request(launch));
    assert!(!plane.forget_native_request(catalog), "already forgotten");
    assert!(
        !plane.forget_native_request(native_id),
        "a native intent is never forgotten"
    );
    assert!(plane.take_outbound().is_empty(), "forget sends nothing");

    // The same kinds can be asked again, with distinct ids.
    let again = plane.list_native_integrations().unwrap();
    assert_ne!(again, catalog);
    let relaunch = plane
        .launch_native_integration("opencode", session(), "/work")
        .unwrap();
    assert_ne!(relaunch, launch);

    // A late reply for a forgotten request is uncorrelated and cannot settle
    // the new one.
    plane
        .feed(FrameKind::CommandResult {
            request_id: launch,
            result: CommandResult::OkWith(CommandValue::Json(
                serde_json::to_string(&launched()).unwrap(),
            )),
        })
        .unwrap();
    assert!(matches!(plane.take_events().as_slice(), [Event::Frame(_)]));
    plane
        .feed(command_err(
            relaunch,
            ErrorCode::PermissionDenied,
            "no input",
        ))
        .unwrap();
    assert!(
        matches!(plane.take_events().as_slice(), [Event::CommandResult {
        request_id: id,
        result: CommandResult::Error { code: ErrorCode::PermissionDenied, .. },
    }] if *id == relaunch)
    );
}
