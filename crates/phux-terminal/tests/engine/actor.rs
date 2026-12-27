//! `TerminalActor` driven directly over its channels: PTY output fanout and
//! replay totality, and child teardown.

use phux_terminal::actor::TerminalResource as _;
use std::time::Duration;

use phux_core::process::ExitOutcome;
use phux_protocol::input::key::PhysicalKey;
use phux_resource::ResourceHandle;
use phux_terminal::TerminalInput;
use phux_terminal::actor::{ProcessFacetRequest, SnapshotRequest, TerminalActor};
use phux_terminal::grid::SnapshotBytes;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::common::{collect_until, fresh, named_key, render_grid, sh};

/// Hang guard only; nothing here measures latency.
const DEADLINE: Duration = Duration::from_secs(30);

fn run_local<F: Future<Output = ()>>(fut: F) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&rt, fut);
}

async fn snapshot(handle: &ResourceHandle) -> SnapshotBytes {
    let (reply, rx) = oneshot::channel();
    let request = SnapshotRequest {
        image_protocols: phux_protocol::caps::ImageProtocolSet::all(),
        scrollback: None,
        max_bytes: usize::MAX,
        max_frames: usize::MAX,
        chunk_bytes: 1,
        reply,
    };
    handle
        .terminal()
        .unwrap()
        .snapshot
        .send(request)
        .await
        .unwrap();
    timeout(DEADLINE, rx).await.unwrap().unwrap().unwrap().0
}

fn replay(cols: u16, rows: u16, bytes: &[u8]) -> Vec<String> {
    let mut t = fresh(cols, rows);
    t.vt_write(bytes);
    render_grid(&t)
}

/// Replay totality: a snapshot `S0` plus every byte broadcast
/// afterwards reconstructs the server's grid `S1`.
/// The pane prints one atomic block per released `read`, and `S0` is taken
/// before the first release, so there is neither overlap nor gap. A second
/// subscriber proves the broadcast fans the same bytes out to both.
#[test]
fn snapshot_plus_output_reconstructs_server_grid() {
    run_local(async {
        let script = "read _; printf '\\r\\nalpha\\r\\nbravo'; \
                      read _; printf '\\r\\ncharlie\\r\\nSENTINEL'; sleep 3600";
        let bundle = TerminalActor::new_with_command(sh(script), 80, 24).unwrap();
        let handle = bundle.handle.clone();
        let token = bundle.token;
        let mut rx = handle.output.subscribe();
        let mut second = handle.output.subscribe();
        let join = tokio::task::spawn_local(bundle.actor.run());
        let terminal = handle.terminal().unwrap().clone();
        let release = async || {
            let enter = TerminalInput::Key(named_key(PhysicalKey::Enter));
            terminal.input.send(enter).await.unwrap();
        };

        let s0 = snapshot(&handle).await;
        release().await;
        let mut tail = collect_until(&mut rx, b"bravo").await;
        release().await;
        tail.extend(collect_until(&mut rx, b"SENTINEL").await);
        let s1 = snapshot(&handle).await;
        assert_eq!((s1.cols, s1.rows), (80, 24));

        let mut reconstructed = s0.bytes.clone();
        reconstructed.extend_from_slice(&tail);
        assert_eq!(
            replay(s1.cols, s1.rows, &reconstructed),
            replay(s1.cols, s1.rows, &s1.bytes),
            "S0 + broadcast tail must reconstruct the server grid",
        );
        let fanned = collect_until(&mut second, b"SENTINEL").await;
        assert!(String::from_utf8_lossy(&fanned).contains("alpha"));

        token.cancel();
        timeout(DEADLINE, join).await.expect("actor exits").unwrap();
    });
}

/// Cancel kills and reaps a live child; the actor only exits after
/// `Child::wait` returns.
#[test]
fn shutdown_signal_terminates_long_running_child() {
    run_local(async {
        let bundle = TerminalActor::new_with_command(sh("sleep 60"), 80, 24).unwrap();
        let token = bundle.token;
        let join = tokio::task::spawn_local(bundle.actor.run());
        tokio::time::sleep(Duration::from_millis(50)).await;
        token.cancel();
        timeout(DEADLINE, join)
            .await
            .expect("actor exits (zombie?)")
            .unwrap();
    });
}

/// The actor-level exit facet (the only way to read it for a non-retained
/// pane): the engine outcome and the facet both name the signal.
#[test]
fn signal_death_is_reported_in_the_exit_facet_not_flattened() {
    run_local(async {
        let mut bundle = TerminalActor::new_with_command(sh("kill -9 $$"), 40, 5).unwrap();
        let exit_rx = bundle.exit_notify.take().unwrap();
        let terminal = bundle.handle.terminal().unwrap().clone();
        let token = bundle.token.clone();
        tokio::task::spawn_local(bundle.actor.run());

        let outcome = timeout(DEADLINE, exit_rx).await.unwrap().unwrap();
        assert_eq!(outcome, ExitOutcome::signaled(9));
        let (reply, reply_rx) = oneshot::channel();
        terminal
            .process
            .send(ProcessFacetRequest { reply })
            .await
            .unwrap();
        let facet = timeout(DEADLINE, reply_rx).await.unwrap().unwrap();
        let exit = facet.exit.expect("exit facet recorded at EOF");
        assert_eq!(
            (exit.signal, exit.status, exit.reason.as_str()),
            (Some(9), None, "exited")
        );
        assert!(exit.exited_at_ms.is_some());
        assert!(facet.child.is_some());
        assert!(
            facet.foreground.is_none() && facet.cwd.is_none(),
            "no live query after exit"
        );
        token.cancel();
    });
}
