//! `RESIZE_TERMINAL`, viewport votes and `initial_size`.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, Scope, TombstoneReason, VIEW_SIZE_RELEASE_KEY};
use phux_server_testkit::{Spawn, send_frame};
use tokio::net::UnixStream;

use super::spawn_terminal::attached;
use crate::common::{attach, find, sh, spawned, state, wait_frame};

/// The first `BOOTSTRAP_BEGIN` grid for `pane`.
async fn bootstrap_dims(stream: &mut UnixStream, pane: &ResourceId) -> (u16, u16) {
    wait_frame(stream, "BOOTSTRAP_BEGIN", |frame| match frame {
        FrameKind::BootstrapBegin {
            terminal_id,
            cols,
            rows,
            ..
        } if &terminal_id == pane => Some((cols, rows)),
        _ => None,
    })
    .await
}

/// `RESIZE_TERMINAL` updates the registry dims a later attach reports; a
/// correlated `GET_STATE` on the same connection orders after it.
#[test]
fn resize_terminal_updates_reported_dims() {
    phux_server_testkit::run_local(async {
        let (server, mut stream) = attached().await;
        let pane = spawned(&mut stream, 1, Spawn::command(&["/bin/cat"])).await;
        let resize = FrameKind::ResizeTerminal {
            terminal_id: pane.clone(),
            cols: 120,
            rows: 40,
            cell_px: None,
        };
        send_frame(&mut stream, &resize).await;
        state(&mut stream, 2).await;

        let mut other = server.connect().await;
        let snapshot = attach(&mut other, "default").await;
        let info = find(&snapshot, &pane).expect("the pane in the re-attach snapshot");
        assert_eq!((info.cols, info.rows), (120, 40));

        drop((stream, other));
        server.stop().await;
    });
}

/// A view that hides a pane leaves its size to the one that still shows it, and
/// nothing is stored on the pane for that.
#[test]
fn a_hidden_pane_goes_back_to_the_size_of_who_shows_it() {
    phux_server_testkit::run_local(async {
        let (server, mut stream) = attached().await;
        let pane = spawned(&mut stream, 1, Spawn::command(&["/bin/cat"])).await;
        let mut other = server.connect().await;
        attach(&mut other, "default").await;
        let resize = |cols, rows| FrameKind::ResizeTerminal {
            terminal_id: pane.clone(),
            cols,
            rows,
            cell_px: None,
        };
        send_frame(&mut stream, &resize(120, 40)).await;
        state(&mut stream, 2).await;
        send_frame(&mut other, &resize(60, 15)).await;
        let hide = FrameKind::SetMetadata {
            request_id: 3,
            scope: Scope::Resource(pane.clone()),
            key: VIEW_SIZE_RELEASE_KEY.to_owned(),
            value: b"true".to_vec(),
        };
        send_frame(&mut other, &hide).await;
        state(&mut other, 4).await;

        let mut third = server.connect().await;
        let snapshot = attach(&mut third, "default").await;
        let info = find(&snapshot, &pane).expect("the pane in the re-attach snapshot");
        assert_eq!((info.cols, info.rows), (120, 40));

        drop((stream, other, third));
        server.stop().await;
    });
}

/// Session viewport votes must reach subscribed panes even when registry
/// focus points elsewhere. Both the replacement generation and the child's
/// real `stty` readback defend this wire path.
#[test]
fn viewport_resize_reaches_nonactive_panes_and_preserves_noop_generations() {
    phux_server_testkit::run_local(async {
        let (server, mut stream) = attached().await;
        let first = spawned(
            &mut stream,
            31,
            sh("while :; do stty size; sleep 0.02; done"),
        )
        .await;
        let second = spawned(
            &mut stream,
            32,
            sh("while :; do stty size; sleep 0.02; done"),
        )
        .await;
        // Two subscribed panes necessarily include a non-active pane; do
        // not change registry focus to make the resize accidentally work.
        state(&mut stream, 33).await;
        let panes = [first, second];
        let viewport = FrameKind::ViewportResize {
            viewport: phux_protocol::wire::frame::ViewportInfo::new(137, 53),
        };
        send_frame(&mut stream, &viewport).await;
        let mut generations = [None, None];
        let mut ready = [false, false];
        let mut output = [Vec::new(), Vec::new()];
        let deadline = tokio::time::Instant::now() + phux_server_testkit::WIRE_RECV_TIMEOUT;
        let reached =
            phux_server_testkit::recv_until_deadline(&mut stream, deadline, |_, frame| {
                match frame {
                    FrameKind::BootstrapBegin {
                        terminal_id,
                        stream_id,
                        bootstrap_id,
                        cols: 137,
                        rows: 53,
                        ..
                    } => {
                        if let Some(index) = panes.iter().position(|pane| pane == &terminal_id) {
                            generations[index] = Some((stream_id, bootstrap_id));
                            ready[index] = false;
                        }
                    }
                    FrameKind::BootstrapReady {
                        stream_id,
                        bootstrap_id,
                        ..
                    } => {
                        if let Some(index) = generations
                            .iter()
                            .position(|generation| *generation == Some((stream_id, bootstrap_id)))
                        {
                            ready[index] = true;
                        }
                    }
                    FrameKind::ResourceOutput {
                        terminal_id, bytes, ..
                    } => {
                        if let Some(index) = panes.iter().position(|pane| pane == &terminal_id) {
                            output[index].extend_from_slice(&bytes);
                        }
                    }
                    _ => {}
                }
                (ready.iter().all(|ready| *ready)
                    && output
                        .iter()
                        .all(|bytes| bytes.windows(6).any(|part| part == b"53 137")))
                .then_some(())
            })
            .await;
        assert!(
            reached.is_some(),
            "both panes need a replacement grid and real PTY readback"
        );

        send_frame(&mut stream, &viewport).await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(200);
        phux_server_testkit::recv_until_deadline(&mut stream, deadline, |_, frame| {
            // A busy machine may still replace one whose client fell behind (`OutboundGap`).
            assert!(
                !matches!(frame, FrameKind::BootstrapTombstone { ref terminal_id, reason: TombstoneReason::Resize, .. }
                if panes.contains(terminal_id)),
                "same geometry must not replace a generation"
            );
            None::<()>
        })
        .await;
        drop(stream);
        server.stop().await;
    });
}

/// `initial_size` builds the first bootstrap generation at that grid (no
/// capture-then-resize); absent or with a zero axis the 80x24 default holds.
#[test]
fn initial_size_sets_the_first_bootstrap_grid() {
    phux_server_testkit::run_local(async {
        let (server, mut stream) = attached().await;
        for (request_id, size, expected) in [
            (11, Some((132, 43)), (132, 43)),
            (21, None, (80, 24)),
            (23, Some((0, 43)), (80, 24)),
        ] {
            let spawn = Spawn {
                initial_size: size,
                ..Spawn::command(&["/bin/cat"])
            };
            let pane = spawned(&mut stream, request_id, spawn).await;
            assert_eq!(
                bootstrap_dims(&mut stream, &pane).await,
                expected,
                "{size:?}"
            );
            let info_dims = {
                let snapshot = state(&mut stream, request_id + 100).await;
                let info = find(&snapshot, &pane).unwrap();
                (info.cols, info.rows)
            };
            assert_eq!(info_dims, expected, "registry dims match the actor's grid");
        }

        drop(stream);
        server.stop().await;
    });
}
