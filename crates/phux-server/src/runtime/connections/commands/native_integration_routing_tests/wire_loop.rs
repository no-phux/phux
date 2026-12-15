//! Production `handle_client` wire-loop tests with barrier-held resolvers for
//! `ListIntegrations` and `LaunchIntegration`.

use super::{
    TestResult, alpha_session_key, native_cmd, open_owner_connection, owner_policy,
    sample_spawn_spec,
};
use crate::runtime::commands::native_agent::tests::integration_test_hooks;
use crate::runtime::test_support::{Connection, PATIENCE, alpha_world, command, local, wait_until};
use phux_protocol::native_agent::{NativeIntegration, NativeIntegrationCatalog, NativeRequest};
use phux_protocol::wire::frame::{CommandResult, CommandValue, ErrorCode, FrameKind};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

const PROBE_WAIT: Duration = Duration::from_millis(500);

fn signal_once(slot: &std::sync::Mutex<Option<oneshot::Sender<()>>>) {
    let sender = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(tx) = sender {
        let _ = tx.send(());
    }
}

fn wait_release(rx: &std::sync::Mutex<std::sync::mpsc::Receiver<()>>) {
    let _ = rx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .recv();
}

async fn await_signal(rx: oneshot::Receiver<()>, what: &str) {
    match tokio::time::timeout(PATIENCE, rx).await {
        Ok(Ok(())) => {}
        Ok(Err(closed)) => panic!("{what} sender dropped before signaling ({closed})"),
        Err(elapsed) => panic!("{what} did not signal within {PATIENCE:?} ({elapsed})"),
    }
}

async fn wait_for_pong(conn: &Connection, nonce: u64, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if conn
            .frames()
            .iter()
            .any(|frame| matches!(frame, FrameKind::Pong { nonce: seen } if *seen == nonce))
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    false
}

#[tokio::test(flavor = "current_thread")]
async fn slow_list_integrations_does_not_starve_wire_ping_and_correlates_reply_once() -> TestResult
{
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let (entered_tx, entered_rx) = oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let release_rx = std::sync::Mutex::new(release_rx);

        let _hook = integration_test_hooks::override_list(move || {
            signal_once(&entered_tx);
            wait_release(&release_rx);
            Ok(NativeIntegrationCatalog {
                integrations: vec![NativeIntegration {
                    integration: "opencode".into(),
                    display_name: Some("OpenCode".into()),
                    native_available: true,
                    auth_command: None,
                    native_detail: None,
                }],
            })
        })
        .await?;

        let conn = open_owner_connection(&state, &root, false);
        conn.hello().await;
        conn.send(&command(1, native_cmd(NativeRequest::ListIntegrations {})?));
        await_signal(entered_rx, "list resolver entered").await;

        let nonce = 0x1111_u64;
        conn.send(&FrameKind::Ping { nonce });
        assert!(
            wait_for_pong(&conn, nonce, PROBE_WAIT).await,
            "expected PONG while ListIntegrations resolver is held; handle_client frame loop was starved"
        );
        assert!(
            conn.results(1).is_empty(),
            "ListIntegrations must not reply before resolver finishes"
        );

        release_tx.send(())?;
        let reply = conn.result(1).await;
        let CommandResult::OkWith(CommandValue::Json(body)) = reply else {
            panic!("expected catalog json reply, got {reply:?}");
        };
        let catalog: NativeIntegrationCatalog = serde_json::from_str(&body)?;
        assert_eq!(catalog.integrations.len(), 1);
        assert_eq!(catalog.integrations[0].integration, "opencode");
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(conn.results(1).len(), 1, "reply must be correlated once");

        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn slow_launch_integration_does_not_starve_wire_ping_and_correlates_reply_once() -> TestResult
{
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let session = alpha_session_key(&state)?;
        let initial_resources = state.with(|s| s.registry().resources().count());

        let (entered_tx, entered_rx) = oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let release_rx = std::sync::Mutex::new(release_rx);

        let _hook = integration_test_hooks::override_launch(move |_integration, _cwd| {
            signal_once(&entered_tx);
            wait_release(&release_rx);
            Err(CommandResult::error(
                ErrorCode::InvalidCommand,
                "held-resolver-finished",
            ))
        })
        .await?;

        let conn = open_owner_connection(&state, &root, false);
        conn.hello().await;
        conn.send(&command(
            2,
            native_cmd(NativeRequest::LaunchIntegration {
                integration: "opencode".into(),
                session,
                cwd: "/".into(),
            })?,
        ));
        await_signal(entered_rx, "launch resolver entered").await;

        let nonce = 0x2222_u64;
        conn.send(&FrameKind::Ping { nonce });
        assert!(
            wait_for_pong(&conn, nonce, PROBE_WAIT).await,
            "expected PONG while LaunchIntegration resolver is held; handle_client frame loop was starved"
        );
        assert!(
            conn.results(2).is_empty(),
            "LaunchIntegration must not reply before resolver finishes"
        );

        release_tx.send(())?;
        let reply = conn.result(2).await;
        assert!(
            matches!(
                reply,
                CommandResult::Error {
                    code: ErrorCode::InvalidCommand,
                    ref message,
                } if message == "held-resolver-finished"
            ),
            "unexpected reply: {reply:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(conn.results(2).len(), 1, "reply must be correlated once");
        assert_eq!(
            state.with(|s| s.registry().resources().count()),
            initial_resources,
            "failed resolution must not spawn resources"
        );

        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn detached_launch_rechecks_authority_after_yield_before_spawn() -> TestResult {
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let session = alpha_session_key(&state)?;
        let initial_resources = state.with(|s| s.registry().resources().count());

        let (entered_tx, entered_rx) = oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let release_rx = std::sync::Mutex::new(release_rx);

        let _hook = integration_test_hooks::override_launch(move |_integration, cwd| {
            signal_once(&entered_tx);
            wait_release(&release_rx);
            Ok(sample_spawn_spec(cwd))
        })
        .await?;

        let conn = open_owner_connection(&state, &root, false);
        conn.hello().await;
        conn.send(&command(
            3,
            native_cmd(NativeRequest::LaunchIntegration {
                integration: "opencode".into(),
                session,
                cwd: "/".into(),
            })?,
        ));
        await_signal(entered_rx, "launch resolver entered").await;

        // Seal upgrade cut while resolver is yielded; post-yield recheck must refuse before spawn.
        state.with_mut(|s| s.native_agents_mut().sealed = true);
        release_tx.send(())?;

        let reply = conn.result(3).await;
        assert!(
            matches!(
                reply,
                CommandResult::Error {
                    code: ErrorCode::Overflow,
                    ref message,
                } if message.contains("no agent was started")
            ),
            "expected post-yield seal refusal, got {reply:?}"
        );
        assert_eq!(
            state.with(|s| s.registry().resources().count()),
            initial_resources
        );

        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "current_thread")]
async fn closing_connection_before_resolver_finishes_cancels_launch_without_spawning() -> TestResult
{
    local(async {
        let root = CancellationToken::new();
        let (state, _, _) = alpha_world(owner_policy(), &root);
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join("sentinel-ran");
        let sentinel = dir.path().join("guardian-sentinel");
        let marker_str = marker.to_str().ok_or("non-utf8 marker path")?;
        let cwd_str = dir.path().to_str().ok_or("non-utf8 tempdir path")?;
        std::fs::write(&sentinel, format!("#!/bin/sh\n: > {marker_str:?}\n"))?;
        std::fs::set_permissions(&sentinel, std::fs::Permissions::from_mode(0o700))?;
        let private_pool = Arc::new(tokio::sync::Semaphore::new(64));
        state.with_mut(|s| {
            s.config_mut().server_socket_path = Some(dir.path().join("isolated.sock"));
            s.config_mut().native_host_executable = Some(sentinel);
            s.config_mut().detached_command_slots = Some(Arc::clone(&private_pool));
        });

        let session = alpha_session_key(&state)?;
        let initial_resources = state.with(|s| s.registry().resources().count());

        let (entered_tx, entered_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let done_tx = std::sync::Mutex::new(Some(done_tx));
        let release_rx = std::sync::Mutex::new(release_rx);

        let _hook = integration_test_hooks::override_launch(move |_integration, cwd| {
            signal_once(&entered_tx);
            wait_release(&release_rx);
            signal_once(&done_tx);
            Ok(sample_spawn_spec(cwd))
        })
        .await?;

        let mut conn = open_owner_connection(&state, &root, true);
        conn.hello().await;
        conn.send(&command(
            4,
            native_cmd(NativeRequest::LaunchIntegration {
                integration: "opencode".into(),
                session,
                cwd: cwd_str.into(),
            })?,
        ));
        await_signal(entered_rx, "launch resolver entered").await;
        assert_eq!(
            private_pool.available_permits(),
            63,
            "held detached LaunchIntegration must occupy one slot of the fixture pool"
        );

        // Peer closes while resolver is still held.
        conn.disconnect();
        let closed_deadline = Instant::now() + PROBE_WAIT;
        while !conn.token.is_cancelled() && Instant::now() < closed_deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(
            conn.token.is_cancelled(),
            "closing connection must exit handle_client and cancel token even while LaunchIntegration resolver is held"
        );
        // Wait for the cancelled detached task to drop before releasing the blocking closure.
        wait_until("detached task released after cancel", || {
            private_pool.available_permits() == 64
        })
        .await;

        // Releasing the OS blocking thread afterward must never resume launch or spawn an agent.
        release_tx.send(())?;
        await_signal(done_rx, "blocking resolver finished").await;
        tokio::time::sleep(Duration::from_millis(30)).await;

        assert_eq!(
            state.with(|s| s.registry().resources().count()),
            initial_resources,
            "cancelled launch must not create guardian or native agent resources"
        );
        assert!(
            !marker.exists(),
            "cancelled launch must not execute native host binary"
        );
        assert!(
            conn.results(4).is_empty(),
            "closed connection must not receive a late launch result"
        );

        conn.finish().await;
        root.cancel();
        Ok(())
    })
    .await
}
