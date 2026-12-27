//! One-shot sessions against a real server: request/reply with the frames
//! interleaved ahead of each answer, metadata reads, spawn, QUIC
//! per-Terminal streams, and a revoked token ending an attached runtime.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::path::Path;
use std::time::Duration;

use phux_client_runtime::session::{Dial, Session, SessionError, control_caps};
use phux_old_server::{OldServer, run_local, spawn};
use phux_protocol::ids::ResourceId;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, FrameKind, Scope, SpawnResult, StateScope, ViewportInfo,
};
use tokio::time::{Instant, timeout};
#[path = "support/device.rs"]
mod device;

/// Idle budget for any single wait on a real server.
const STEP: Duration = Duration::from_secs(20);

const CLIENT: &str = "phux-client-runtime-session-e2e";

async fn connect_uds(socket: &Path) -> Session {
    Session::connect(&Dial::uds(socket), CLIENT.to_owned(), control_caps())
        .await
        .expect("connect over the Unix socket")
}

async fn spawn_cat(session: &mut Session, request_id: u32) -> ResourceId {
    let reply = timeout(
        STEP,
        session.request_spawn(&spawn(request_id, &["/bin/cat"], None)),
    )
    .await
    .expect("spawn answered")
    .expect("spawn round trip");
    match reply.into_result_ignoring_interleaved() {
        Ok(SpawnResult::Ok(id)) => id,
        other => panic!("spawn failed: {other:?}"),
    }
}

fn paste(terminal_id: &ResourceId, text: &str) -> FrameKind {
    FrameKind::InputPaste {
        terminal_id: terminal_id.clone(),
        event: PasteEvent {
            trust: PasteTrust::Trusted,
            data: text.as_bytes().to_vec(),
        },
    }
}

/// Read until `terminal`'s output contains `needle`; `STEP` is idle time.
async fn wait_for_output(session: &mut Session, terminal: &ResourceId, needle: &str) {
    let mut seen = Vec::new();
    loop {
        let frame = timeout(STEP, session.recv())
            .await
            .unwrap_or_else(|_| panic!("no {needle:?} in {:?}", String::from_utf8_lossy(&seen)))
            .expect("recv");
        if let FrameKind::ResourceOutput {
            terminal_id, bytes, ..
        } = frame
            && &terminal_id == terminal
        {
            seen.extend_from_slice(&bytes);
            if String::from_utf8_lossy(&seen).contains(needle) {
                return;
            }
        }
    }
}

fn is_bootstrap_of(frame: &FrameKind, terminal: &ResourceId) -> bool {
    matches!(frame, FrameKind::BootstrapBegin { terminal_id, .. } if terminal_id == terminal)
}

/// The pid, server identity, `GET_STATE`, spawn, the attach bootstrap the
/// server pushes ahead of its ack, and input over the control stream.
#[test]
fn a_unix_session_requests_spawns_attaches_and_types() {
    run_local(async {
        let server = OldServer::start().unwrap();
        let mut session = connect_uds(&server.socket).await;
        assert_eq!(
            session.peer_pid(),
            Some(i32::try_from(server.pid()).unwrap()),
            "the peer is the server's process"
        );
        assert!(session.server_id().is_some_and(|id| !id.is_empty()));
        assert!(session.negotiated_bootstrap().is_some());
        assert!(!session.multistream_enabled());

        let state = session
            .request(
                1,
                Command::GetState {
                    scope: StateScope::Server,
                },
            )
            .await
            .expect("GET_STATE");
        let CommandResult::OkWith(CommandValue::State(snapshot)) = state.result() else {
            panic!("GET_STATE answered {:?}", state.result());
        };
        assert!(
            snapshot.sessions.iter().any(|s| s.name == "main"),
            "{snapshot:?}"
        );

        let cat = spawn_cat(&mut session, 2).await;
        // An observer could not type; this attach must.
        assert!(session.observer_role_policy().is_some());
        let attach = Command::attach_terminal(cat.clone(), None);
        let (ack, interleaved) = session
            .request(3, attach)
            .await
            .expect("ATTACH_RESOURCE")
            .into_parts();
        assert!(matches!(ack, CommandResult::Ok), "{ack:?}");
        assert!(
            interleaved.iter().any(|frame| is_bootstrap_of(frame, &cat)),
            "the bootstrap pushed ahead of the ack is kept: {interleaved:?}"
        );

        session
            .send(&paste(&cat, "over-uds\n"))
            .await
            .expect("type");
        wait_for_output(&mut session, &cat, "over-uds").await;
        session.shutdown().await;
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// Metadata writes read back through every read shape, and a subscribed
/// change notice is returned ahead of the read it preceded.
#[test]
fn a_unix_session_reads_metadata_with_the_notices_ahead_of_each_answer() {
    run_local(async {
        let server = OldServer::start().unwrap();
        let mut session = connect_uds(&server.socket).await;
        let key = "test.session/v1".to_owned();
        session
            .send(&FrameKind::SubscribeMetadata {
                scope: Scope::Global,
                key: key.clone(),
            })
            .await
            .expect("subscribe");
        session
            .send(&FrameKind::SetMetadata {
                request_id: 10,
                scope: Scope::Global,
                key: key.clone(),
                value: b"v1".to_vec(),
            })
            .await
            .expect("set");

        let (value, interleaved) = session
            .request_metadata(11, Scope::Global, key.clone())
            .await
            .expect("GET_METADATA")
            .into_parts();
        assert_eq!(value.expect("answered"), Some(b"v1".to_vec()));
        assert!(
            interleaved.iter().any(|frame| matches!(
                frame,
                FrameKind::MetadataChanged { key: changed, .. } if *changed == key
            )),
            "the change notice is kept: {interleaved:?}"
        );

        let keys = session
            .request_metadata_keys(12, Scope::Global)
            .await
            .expect("LIST_METADATA")
            .into_result_ignoring_interleaved()
            .expect("answered");
        assert!(keys.contains(&key), "{keys:?}");

        let reads = vec![
            (Scope::Global, key.clone()),
            (Scope::Global, "test.session/unset".to_owned()),
        ];
        let answers = session
            .request_metadata_many(20, reads)
            .await
            .expect("pipelined reads")
            .into_result_ignoring_interleaved();
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0].as_ref().expect("set"), &Some(b"v1".to_vec()));
        assert_eq!(answers[1].as_ref().expect("unset"), &None);
        session.shutdown().await;
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// QUIC multistream: a Terminal has no route until it is bound, its input
/// rides its own stream once bound, its content comes back on it, and an
/// unbind takes the route away again. The viewport barrier settles.
#[test]
fn a_quic_session_binds_routes_and_unbinds_terminal_streams() {
    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let target = device::quic(&server, device::FULL);
        let mut session = Session::connect_target(&target, CLIENT.to_owned(), control_caps())
            .await
            .expect("connect over QUIC");
        assert!(session.multistream_enabled(), "QUIC_STREAMS negotiated");
        assert_eq!(session.peer_pid(), None);

        let cat = spawn_cat(&mut session, 1).await;
        assert!(!session.can_route_terminal(&cat), "unbound");
        let refused = session.send(&paste(&cat, "early\n")).await;
        assert!(
            matches!(refused, Err(SessionError::Protocol(_))),
            "{refused:?}"
        );

        let attach = Command::attach_terminal(cat.clone(), None);
        let ack = session
            .request(2, attach)
            .await
            .expect("ATTACH_RESOURCE")
            .into_result_ignoring_interleaved();
        assert!(matches!(ack, CommandResult::Ok), "{ack:?}");
        session.bind_terminal(&cat).await.expect("bind");
        session
            .bind_terminal(&cat)
            .await
            .expect("a second bind is a no-op");
        assert!(session.can_route_terminal(&cat));

        session
            .send(&FrameKind::ViewportResize {
                viewport: ViewportInfo::new(100, 30),
            })
            .await
            .expect("the viewport barrier settles");
        session
            .send(&paste(&cat, "over-quic\n"))
            .await
            .expect("type");
        wait_for_output(&mut session, &cat, "over-quic").await;

        session.unbind_terminal(&cat);
        assert!(!session.can_route_terminal(&cat), "unbound again");
        session.bind_terminal(&cat).await.expect("rebind");
        session.unbind_all_terminals();
        assert!(!session.can_route_terminal(&cat));
        timeout(STEP, session.shutdown())
            .await
            .expect("QUIC close drains");
        server.stop().await.unwrap();
    })
    .unwrap();
}

/// The reconnecting runtime, attached over QUIC, redials after its token is
/// revoked: the refusal ends the session with a "re-pair" message instead of
/// walking the backoff ladder forever.
#[test]
fn a_revoked_quic_token_ends_an_attached_runtime() {
    use phux_client_runtime::control::{ControlOptions, Status};
    use phux_client_runtime::reconnect::Ladder;
    use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime};
    use phux_protocol::wire::frame::AttachTarget;

    async fn wait_for(client: &Client, what: &str, done: impl Fn(Status) -> bool) {
        let deadline = Instant::now() + STEP;
        while !done(client.status()) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?} {:?}",
                client.status(),
                client.last_error()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    run_local(async {
        let server = OldServer::setup().listen().start().unwrap();
        let target = device::quic(&server, device::FULL);
        let options = ClientOptions {
            control: ControlOptions {
                client_name: CLIENT.to_owned(),
                attach: Some(AttachTarget::ByName("main".to_owned())),
                viewport: (40, 8),
                ..ControlOptions::default()
            },
            connect: ConnectOptions {
                ladder: Ladder::AGENT_VERB,
                ..ConnectOptions::default()
            },
        };
        let client = Runtime::connect(target, options).expect("connect");
        wait_for(&client, "the attach", |status| status == Status::Attached).await;

        server.revoke_devices().unwrap();
        client.resync();
        wait_for(&client, "the refusal", Status::is_terminal).await;
        assert_eq!(client.status(), Status::Failed);
        let error = client.last_error().expect("a refusal message");
        assert!(error.contains("re-pair"), "{error}");
        client.close();
        drop(client);
        server.stop().await.unwrap();
    })
    .unwrap();
}
