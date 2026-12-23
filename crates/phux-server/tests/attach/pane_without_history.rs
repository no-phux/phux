//! A pane whose history cannot be sent costs that history, never the attach.

use std::time::Duration;

use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, ClientCapabilities, EngineCodec, EngineFeatureSet,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    AttachTarget, FrameKind, HistoryTombstoneReason, SpawnResult, ViewportInfo,
};
use phux_server::LaunchCommand;
use phux_server_testkit::{
    Spawn, SpawnedServer, attach_focused, command, connect_as, get_state, recv_typed, run_local,
    send_frame, spawn_resource, wait_for_server_screen_text,
};
use tokio::net::UnixStream;

const SESSION: &str = "thin";

/// Prints what `lines` does and stays.
fn printing(lines: &str) -> [String; 3] {
    ["/bin/sh", "-c", &format!("{lines}; echo printed; exec cat")].map(str::to_owned)
}

/// A pane in the session, `cols` columns wide for as long as `owner` is attached.
async fn spawn(owner: &mut UnixStream, cols: u16, lines: &str) -> ResourceId {
    let argv = printing(lines);
    let spawn = Spawn::command(&argv.each_ref().map(String::as_str));
    let SpawnResult::Ok(pane) = spawn_resource(owner, 1, spawn).await else {
        panic!("the pane was not spawned");
    };
    let resize = FrameKind::ResizeTerminal {
        terminal_id: pane.clone(),
        cols,
        rows: 20,
        cell_px: None,
    };
    send_frame(owner, &resize).await;
    // Whatever this answers, the resize came before it.
    command(owner, 2, get_state()).await;
    pane
}

/// Attaches with native snapshots, a page of history holding `page` bytes. Every
/// pane in `panes` must come, the first one `cols` wide. Returned is how its history ends.
async fn attach(
    server: &SpawnedServer,
    page: u32,
    cols: u16,
    panes: &[&ResourceId],
) -> HistoryTombstoneReason {
    let mut probe = server.connect().await;
    wait_for_server_screen_text(&mut probe, panes[0], "printed", Duration::from_secs(20)).await;
    let caps = ClientCapabilities::new().with_bootstrap(
        BootstrapCapabilities::new()
            .with_limits(BootstrapLimits::new(64 * 1024, page).unwrap())
            .with_native(
                EngineCodec::LibghosttySnapshotV1,
                EngineFeatureSet::required_native(),
            ),
    );
    let (mut stream, _) = connect_as(&server.socket, "thin-pane", caps).await;
    let request = FrameKind::Attach {
        attach_id: 1,
        target: AttachTarget::ByName(SESSION.to_owned()),
        // No size of its own, so the panes keep theirs.
        viewport: ViewportInfo::new(0, 0),
        request_scrollback: true,
        scrollback_limit_lines: 50_000,
        role_policy: None,
    };
    send_frame(&mut stream, &request).await;
    let mut came = Vec::new();
    let mut history = None;
    loop {
        match recv_typed(&mut stream).await.1 {
            FrameKind::BootstrapReady {
                terminal_id,
                stream_id,
                bootstrap_id,
                history_cursor,
            } => {
                if &terminal_id == panes[0] {
                    let cursor = history_cursor.expect("a native READY has a history cursor");
                    history = Some((stream_id, bootstrap_id, cursor));
                }
                came.push(terminal_id);
            }
            FrameKind::BootstrapBegin {
                terminal_id,
                cols: width,
                ..
            } if &terminal_id == panes[0] => assert_eq!(width, cols),
            FrameKind::AttachReady { attach_id: 1 } => break,
            refused @ (FrameKind::Error { .. } | FrameKind::Detached { .. }) => {
                panic!("the attach was refused: {refused:?}")
            }
            _ => {}
        }
    }
    for pane in panes {
        assert!(came.contains(pane), "{pane:?} did not come: {came:?}");
    }
    let (stream_id, bootstrap_id, mut cursor) = history.unwrap();
    loop {
        let more = FrameKind::HistoryRequest {
            terminal_id: panes[0].clone(),
            stream_id,
            bootstrap_id,
            cursor,
            max_bytes: page,
            max_rows: phux_protocol::MAX_HISTORY_PAGE_ROWS,
        };
        send_frame(&mut stream, &more).await;
        cursor = loop {
            match recv_typed(&mut stream).await.1 {
                FrameKind::HistoryPage { next_cursor, .. } => {
                    break next_cursor.expect("the history must not end as if it were whole");
                }
                FrameKind::HistoryTombstone { reason, .. } => return reason,
                _ => {}
            }
        };
    }
}

#[test]
fn a_thin_pane_with_a_long_history_attaches_alone_and_beside_another() {
    run_local(async {
        let server = SpawnedServer::seeded(SESSION, LaunchCommand::new("/bin/cat"));
        let mut first = server.connect().await;
        let wide = attach_focused(&mut first, SESSION).await;
        let thin = spawn(&mut first, 10, "seq 1 20000").await;
        let reason = attach(&server, 1024 * 1024, 10, &[&thin, &wide]).await;
        assert_eq!(reason, HistoryTombstoneReason::Limit);

        let kill = phux_protocol::wire::frame::Command::KillResource {
            terminal_id: wide,
            operation_id: None,
        };
        command(&mut first, 7, kill).await;
        let reason = attach(&server, 1024 * 1024, 10, &[&thin]).await;
        assert_eq!(reason, HistoryTombstoneReason::Limit);
        drop(first);
        server.stop().await;
    });
}

#[test]
fn a_pane_that_cannot_be_encoded_comes_with_its_screen_only() {
    run_local(async {
        let server = SpawnedServer::seeded(SESSION, LaunchCommand::new("/bin/cat"));
        let mut first = server.connect().await;
        let other = attach_focused(&mut first, SESSION).await;
        // One piece of this history is larger than any page the client takes.
        let full = spawn(&mut first, 80, "seq -w -s ' ' 1 60000").await;
        let reason = attach(&server, 32 * 1024, 80, &[&full, &other]).await;
        assert_eq!(reason, HistoryTombstoneReason::Limit);
        drop(first);
        server.stop().await;
    });
}
