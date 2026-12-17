//! Real-QUIC acceptance for a pane spawned by an attached multi-stream client.
//!
//! The TUI's `new-tab` and splits are `SPAWN_RESOURCE` from an attached
//! connection. Under `QUIC_STREAMS` every frame rides the pane's own
//! Terminal stream, so the spawned pane's content must wait for the
//! client's `STREAM_BIND` rather than leak onto control, and once bound the
//! pane must take the resize and input the TUI sends it straight away.

use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client_core::engine::{CanonicalGeometry, ghostty::GhosttyAdapter};
use phux_client_core::session::{
    EffectBuffer, KernelInput, PublishedReplica, ReplicaKey, SessionKernel,
};
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{AttachTarget, FrameKind, SpawnResult, ViewportInfo};
use phux_protocol::{BootstrapId, ResourceId, StreamId};
use phux_server::DEFAULT_GROUP_ID;
use tempfile::TempDir;
use tokio::time::{Instant, timeout};

use crate::support::{STEP_DEADLINE, Server, dial, quic_env, seeded_config};

const SESSION: &str = "quic-spawn";
const SPAWN_REQUEST: u32 = 7;
const FENCE_NONCE: u64 = 0x5eed_f00d;

async fn recv_step(connection: &mut Connection) -> FrameKind {
    timeout(STEP_DEADLINE, connection.recv())
        .await
        .expect("QUIC receive timed out")
        .expect("QUIC receive failed")
}

/// The Terminal a content frame belongs to, if it is one.
const fn content_terminal(frame: &FrameKind) -> Option<&ResourceId> {
    match frame {
        FrameKind::BootstrapBegin { terminal_id, .. }
        | FrameKind::BootstrapChunk { terminal_id, .. }
        | FrameKind::BootstrapReady { terminal_id, .. }
        | FrameKind::BootstrapTombstone { terminal_id, .. }
        | FrameKind::ResourceOutput { terminal_id, .. } => Some(terminal_id),
        _ => None,
    }
}

/// Session ATTACH and bind every pane in the snapshot, as the TUI does.
async fn attach_and_bind(connection: &mut Connection) {
    let attach_id = connection.next_attach_id();
    connection
        .send(&FrameKind::Attach {
            attach_id,
            target: AttachTarget::ByName(SESSION.to_owned()),
            viewport: ViewportInfo::new(80, 24),
            request_scrollback: true,
            scrollback_limit_lines: 1_000,
            role_policy: None,
        })
        .await
        .expect("send ATTACH");
    let snapshot = loop {
        if let FrameKind::Attached { snapshot, .. } = recv_step(connection).await {
            break snapshot;
        }
    };
    for resource in &snapshot.resources {
        connection
            .bind_terminal(&resource.id)
            .await
            .expect("bind session pane");
    }
}

/// Spawn a pane the way the TUI's `new-tab` does and return its id,
/// failing if any of its content reaches the client before it is bound.
async fn spawn_unbound_pane(connection: &mut Connection) -> ResourceId {
    connection
        .send(&FrameKind::SpawnResource {
            request_id: SPAWN_REQUEST,
            group: DEFAULT_GROUP_ID,
            command: Some(vec![
                "/bin/sh".to_owned(),
                "-c".to_owned(),
                "stty -echo; while IFS= read -r line; do printf 'got:%s\\n' \"$line\"; done"
                    .to_owned(),
            ]),
            cwd: None,
            env: None,
            term: None,
            satellite: None,
            owner_terminal: None,
            agent_session: None,
            initial_size: Some((80, 24)),
            resource: None,
        })
        .await
        .expect("send SPAWN_RESOURCE");
    let spawned = loop {
        if let FrameKind::ResourceSpawned {
            request_id: SPAWN_REQUEST,
            result,
        } = recv_step(connection).await
        {
            match result {
                SpawnResult::Ok(id) => break id,
                other => panic!("SPAWN_RESOURCE failed: {other:?}"),
            }
        }
    };
    // Control is processed in order, so the PONG to a PING sent now lands
    // after anything the spawn queued behind its reply.
    connection
        .send(&FrameKind::Ping { nonce: FENCE_NONCE })
        .await
        .expect("send PING fence");
    loop {
        let frame = recv_step(connection).await;
        assert_ne!(
            content_terminal(&frame),
            Some(&spawned),
            "spawned pane content reached the client before STREAM_BIND: {frame:?}"
        );
        if matches!(frame, FrameKind::Pong { nonce: FENCE_NONCE }) {
            return spawned;
        }
    }
}

const RESIZED: CanonicalGeometry = CanonicalGeometry {
    cols: 100,
    rows: 30,
};

fn shows_reply(view: &PublishedReplica<'_, GhosttyAdapter>) -> bool {
    if view.geometry() != RESIZED {
        return false;
    }
    let vt = view.engine().terminal().expect("published terminal");
    let mut formatter = libghostty_vt::fmt::Formatter::new(vt).expect("viewport formatter");
    let text = formatter.format_alloc(None).expect("viewport");
    text.split(|&byte| byte == b'\n')
        .any(|line| line.trim_ascii() == b"got:hello")
}

// Reflow can fold the first reply into the replacement snapshot. Check what
// the client actually published, whether the reply arrived at READY or live.
async fn resized_reply(connection: &mut Connection, terminal: &ResourceId) -> ReplicaKey {
    let negotiated = connection
        .negotiated_bootstrap()
        .expect("negotiated profile");
    let mut kernel = SessionKernel::new(GhosttyAdapter::new(negotiated.limits), negotiated.profile);
    let mut effects = EffectBuffer::new();
    let mut bound = None;
    let deadline = Instant::now() + STEP_DEADLINE;
    while Instant::now() < deadline {
        let frame = recv_step(connection).await;
        if content_terminal(&frame) != Some(terminal) {
            continue;
        }
        if let FrameKind::BootstrapBegin { stream_id, .. } = &frame {
            assert_eq!(
                *bound.get_or_insert(*stream_id),
                *stream_id,
                "bound stream changed"
            );
        }
        let input = KernelInput::from_stream_frame(&frame).expect("terminal frame");
        kernel
            .update(input, &mut effects)
            .expect("import bound pane");
        if let Some(view) = kernel.published(terminal).filter(shows_reply) {
            assert_eq!(Some(view.key().stream_id), bound);
            return view.key().clone();
        }
    }
    panic!("no got:hello in the resized pane");
}

async fn prove_spawned_pane_binds() {
    let tmp = TempDir::new().unwrap();
    let cert = tmp.path().join("cert.pem");
    let key = tmp.path().join("key.pem");
    let mut config = seeded_config(tmp.path().join("phux.sock"), SESSION);
    config.env = quic_env(&cert, &key, None);
    let server = Server::start(config).await;
    let mut connection = dial(server.quic_addr).await;
    assert!(
        connection.multistream_enabled(),
        "QUIC_STREAMS must be negotiated"
    );

    attach_and_bind(&mut connection).await;
    let spawned = spawn_unbound_pane(&mut connection).await;

    connection
        .bind_terminal(&spawned)
        .await
        .expect("bind spawned pane");
    // The frame whose missing binding used to end the attach.
    connection
        .send(&FrameKind::ResizeTerminal {
            terminal_id: spawned.clone(),
            cols: RESIZED.cols,
            rows: RESIZED.rows,
            cell_px: None,
        })
        .await
        .expect("resize the spawned pane on its stream");
    paste_line(&mut connection, &spawned, "hello").await;
    let key = resized_reply(&mut connection, &spawned).await;
    paste_line(&mut connection, &spawned, "live").await;
    let live = wait_for_live(&mut connection, &spawned, "got:live", None).await;
    assert_eq!(live, (key.stream_id, key.bootstrap_id));

    connection.shutdown().await;
    server.stop().await;
}

#[test]
fn quic_spawned_pane_publishes_on_its_bound_stream() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    tokio::task::LocalSet::new().block_on(&runtime, async {
        timeout(Duration::from_secs(30), prove_spawned_pane_binds())
            .await
            .expect("real QUIC spawn acceptance timed out");
    });
}

async fn paste_line(connection: &mut Connection, terminal: &ResourceId, text: &str) {
    connection
        .send(&FrameKind::InputPaste {
            terminal_id: terminal.clone(),
            event: PasteEvent {
                trust: PasteTrust::Trusted,
                data: format!("{text}\n").into_bytes(),
            },
        })
        .await
        .expect("paste on bound stream");
}

async fn echo_generation(
    connection: &mut Connection,
    terminal: &ResourceId,
    text: &str,
    retired: Option<StreamId>,
) -> StreamId {
    paste_line(connection, terminal, text).await;
    wait_for_live(connection, terminal, text, retired).await.0
}

async fn wait_for_live(
    connection: &mut Connection,
    terminal: &ResourceId,
    text: &str,
    retired: Option<StreamId>,
) -> (StreamId, BootstrapId) {
    let mut generation = None;
    let mut tail = Vec::new();
    loop {
        if let FrameKind::ResourceOutput {
            terminal_id,
            stream_id,
            bootstrap_id,
            bytes,
            ..
        } = recv_step(connection).await
            && &terminal_id == terminal
        {
            assert_ne!(
                Some(stream_id),
                retired,
                "an old bound origin survived ATTACHED"
            );
            let identity = (stream_id, bootstrap_id);
            assert_eq!(
                *generation.get_or_insert(identity),
                identity,
                "mixed live generations"
            );
            tail.extend_from_slice(&bytes);
            if tail.windows(text.len()).any(|part| part == text.as_bytes()) {
                return identity;
            }
        }
    }
}

#[test]
fn same_session_quic_reattach_replaces_existing_bindings_and_keeps_output_live() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    tokio::task::LocalSet::new().block_on(&runtime, async {
        timeout(Duration::from_secs(30), async {
            let tmp = TempDir::new().unwrap();
            let mut config = seeded_config(tmp.path().join("phux.sock"), SESSION);
            config.env = quic_env(
                &tmp.path().join("cert.pem"),
                &tmp.path().join("key.pem"),
                None,
            );
            let server = Server::start(config).await;
            let mut connection = dial(server.quic_addr).await;
            assert!(connection.multistream_enabled());
            attach_and_bind(&mut connection).await;
            let pane = spawn_unbound_pane(&mut connection).await;
            connection.bind_terminal(&pane).await.expect("initial bind");
            let old = echo_generation(&mut connection, &pane, "before-reattach", None).await;

            // The old stream is still bound at the fresh ATTACH. In particular,
            // do not call unbind_terminal: this exercises the production reset.
            assert!(connection.can_route_terminal(&pane));
            attach_and_bind(&mut connection).await;
            let new = echo_generation(&mut connection, &pane, "after-reattach", Some(old)).await;
            assert_ne!(old, new);
            connection.shutdown().await;
            server.stop().await;
        })
        .await
        .expect("QUIC reattach deadline");
    });
}
