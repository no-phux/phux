//! Re-attaching: to a multi-pane session, and from one session to another
//! on the same connection.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::{
    CommandResult, CommandValue, DetachReason, FrameKind, SpawnResult,
};
use phux_server::LaunchCommand as CommandBuilder;
use tokio::net::UnixStream;

use phux_server_testkit::{
    Spawn, SpawnedServer, attach_by_name, attach_by_name_with_id, command, recv_typed,
    recv_until_deadline, recv_until_detached, run_local, send_frame, spawn_resource,
};

use super::common::{attached, contains, create_if_missing, focused_name, output_until, type_line};

async fn panes_and_focus(
    stream: &mut UnixStream,
    request_id: u32,
) -> (Vec<ResourceId>, ResourceId) {
    let snap = phux_server_testkit::server_state(stream, request_id).await;
    (
        snap.resources.iter().map(|p| p.id.clone()).collect(),
        snap.focused_resource,
    )
}

/// Poll `GET_SCREEN` on `pane` until it shows `needle`.
async fn assert_echo(stream: &mut UnixStream, pane: &ResourceId, needle: char) {
    let mut last = String::new();
    for request_id in 3000..3040 {
        let get_screen = phux_server_testkit::get_screen(pane.clone());
        let CommandResult::OkWith(CommandValue::Json(json)) =
            command(stream, request_id, get_screen).await
        else {
            panic!("GET_SCREEN failed");
        };
        let screen: phux_core::screen::ScreenState = serde_json::from_str(&json).unwrap();
        last = screen.lines.join("");
        if last.contains(needle) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("{needle:?} never reached {pane:?}; screen {last:?}");
}

/// phux-fysb: re-attaching to a multi-pane session subscribes the client to
/// every pane, so `INPUT_KEY` into a non-active pane reaches its PTY (the
/// input gate drops keys for unsubscribed panes). An unattached observer
/// reads each pane's mirror via `GET_SCREEN`, isolating delivery to the PTY
/// from the typing client's own output stream.
#[test]
fn reattach_to_multipane_session_can_type_into_non_active_pane() {
    run_local(async {
        let server = SpawnedServer::seeded("default", CommandBuilder::new("cat"));
        let mut observer = server.connect().await;

        // A builds a two-pane session, then leaves.
        let mut a = server.connect().await;
        send_frame(&mut a, &attach_by_name("default")).await;
        attached(&mut a).await;
        let spawned = spawn_resource(&mut a, 1, Spawn::command(&["cat"])).await;
        assert!(
            matches!(spawned, SpawnResult::Ok(ref id) if id.is_local()),
            "{spawned:?}"
        );
        assert_eq!(panes_and_focus(&mut observer, 10).await.0.len(), 2);
        drop(a);

        let mut b = server.connect().await;
        send_frame(&mut b, &attach_by_name("default")).await;
        attached(&mut b).await;
        let (panes, active) = panes_and_focus(&mut observer, 11).await;
        assert_eq!(panes.len(), 2);
        let other = panes.into_iter().find(|p| *p != active).unwrap();

        type_line(&mut b, &active, 'q', PhysicalKey::Q).await;
        assert_echo(&mut observer, &active, 'q').await;
        type_line(&mut b, &other, 'z', PhysicalKey::Z).await;
        assert_echo(&mut observer, &other, 'z').await;
    });
}

fn counter(label: &str) -> Vec<String> {
    let script =
        format!("i=0; while :; do i=$((i+1)); printf '{label}-%d\\n' \"$i\"; sleep 0.05; done");
    vec!["/bin/sh".to_owned(), "-c".to_owned(), script]
}

async fn detach(stream: &mut UnixStream) {
    send_frame(stream, &FrameKind::Detach).await;
    assert!(matches!(
        recv_until_detached(stream).await,
        FrameKind::Detached {
            reason: Some(DetachReason::Requested),
            ..
        }
    ));
}

/// One connection can ATTACH, DETACH, and ATTACH a different session: DETACH
/// frees consumer state without closing the transport, the re-ATTACH
/// bootstraps the new session's pane, and the old session's output pump no
/// longer feeds this connection (phux-lskb).
#[test]
fn reattach_to_other_session_on_same_connection() {
    run_local(async {
        let server = SpawnedServer::pty(None);
        for name in ["ALPHA", "BETA"] {
            let mut seed = server.connect().await;
            send_frame(
                &mut seed,
                &create_if_missing(&name.to_lowercase(), Some(counter(name)), None),
            )
            .await;
            attached(&mut seed).await;
            detach(&mut seed).await;
        }

        let mut client = server.connect().await;
        send_frame(&mut client, &attach_by_name("alpha")).await;
        let alpha = attached(&mut client).await;
        assert_eq!(focused_name(&alpha), "alpha");
        output_until(&mut client, b"ALPHA").await;
        detach(&mut client).await;

        send_frame(&mut client, &attach_by_name_with_id("beta", 2)).await;
        // Strict read: nothing (such as stale ALPHA output) may precede it.
        let FrameKind::Attached { snapshot: beta, .. } = recv_typed(&mut client).await.1 else {
            panic!("re-ATTACH on the same connection must succeed");
        };
        assert_eq!(focused_name(&beta), "beta");
        assert_ne!(alpha.focused_resource, beta.focused_resource);
        match recv_typed(&mut client).await.1 {
            FrameKind::BootstrapBegin { terminal_id, .. } => {
                assert_eq!(terminal_id, beta.focused_resource);
            }
            other => panic!("expected BOOTSTRAP_BEGIN for beta, got {other:?}"),
        }

        let mut saw_beta = false;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(700);
        recv_until_deadline(&mut client, deadline, |_, frame| {
            if let FrameKind::ResourceOutput { bytes, .. } = frame {
                assert!(!contains(&bytes, b"ALPHA"), "old pump still forwarding");
                saw_beta |= contains(&bytes, b"BETA");
            }
            None::<()>
        })
        .await;
        assert!(saw_beta, "expected live BETA output after reattach");

        drop(client);
        server.stop().await;
    });
}
