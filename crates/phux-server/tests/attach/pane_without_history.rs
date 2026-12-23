//! A pane whose history cannot be sent costs that history, never the attach.

use std::time::Duration;

use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, ClientCapabilities, EngineCodec, EngineFeatureSet,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::snapshot_framing::HistoryFraming;
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, FrameKind, HistoryTombstoneReason,
    SpawnResult, ViewportInfo,
};
use phux_server::LaunchCommand;
use phux_server_testkit::{
    Spawn, SpawnedServer, attach_focused, command, connect_as, get_state, recv_typed, run_local,
    send_frame, spawn_resource, wait_for_server_screen_text,
};
use phux_terminal::vt::Terminal;
use phux_terminal::vt::fmt::{Format, Formatter};
use phux_terminal::vt::snapshot::FeedDecoder;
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

/// Every line `terminal` holds, the oldest first.
fn lines(terminal: &Terminal<'static>) -> Vec<String> {
    let mut formatter = Formatter::new(terminal).unwrap();
    formatter.set_format(Format::Plain).unwrap();
    let text = formatter.format_alloc(None).unwrap().to_vec();
    let text = String::from_utf8(text).unwrap();
    text.lines()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

/// The lines above the screen, as the server's own terminal has them.
async fn held(owner: &mut UnixStream, pane: &ResourceId) -> Vec<String> {
    wait_for_server_screen_text(owner, pane, "printed", Duration::from_secs(20)).await;
    let state = Command::GetTerminalState {
        terminal_id: pane.clone(),
        include_scrollback: true,
        max_scrollback_lines: u16::MAX,
    };
    let CommandResult::OkWith(CommandValue::Json(state)) = command(owner, 3, state).await else {
        panic!("the server did not say what its terminal holds");
    };
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    let rows = state["scrollback"].as_array().unwrap().iter();
    rows.map(|row| row["text"].as_str().unwrap().trim_end().to_owned())
        .collect()
}

/// An engine that cuts its history small enough sends all its terminal holds. One that
/// cannot says so. What was printed before the pane was thin can be more than a terminal
/// keeps, so the oldest line need not be the first one printed.
fn whole_or_said(history: Result<Vec<String>, HistoryTombstoneReason>, held: &[String]) {
    let lines = match history {
        Ok(lines) => lines,
        Err(reason) => return assert_eq!(reason, HistoryTombstoneReason::Limit),
    };
    assert!(
        held.len() > 10_000,
        "the terminal holds only {} lines",
        held.len()
    );
    assert!(
        lines.starts_with(held),
        "{} lines of {}",
        lines.len(),
        held.len()
    );
    let oldest: u32 = held[0].parse().unwrap();
    let mut expected: Vec<String> = (oldest..=20_000).map(|line| line.to_string()).collect();
    expected.push("printed".to_owned());
    assert!(lines == expected, "{} lines from {oldest}", lines.len());
}

/// Attaches with native snapshots, a page of history holding `page` bytes. Every
/// pane in `panes` must come, the first one `cols` wide. Returned are all its lines, or why
/// its history ended before that.
async fn attach(
    server: &SpawnedServer,
    page: u32,
    cols: u16,
    panes: &[&ResourceId],
) -> Result<Vec<String>, HistoryTombstoneReason> {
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
    let mut decoder = FeedDecoder::new(1 << 24).unwrap();
    let mut came = Vec::new();
    let mut history = None;
    loop {
        match recv_typed(&mut stream).await.1 {
            FrameKind::BootstrapChunk {
                terminal_id,
                payload,
                ..
            } if &terminal_id == panes[0] => {
                decoder.feed(&payload).unwrap();
            }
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
    let mut decoder = decoder.ready().unwrap();
    let mut framing = HistoryFraming::default();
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
                FrameKind::HistoryPage {
                    next_cursor,
                    payload,
                    ..
                } => {
                    let (_, suffix) = framing.prepare(&payload).expect("a page of history");
                    let suffix = suffix.as_ref().map_or(&[][..], |bytes| &bytes[..]);
                    decoder.feed_parts(&payload, suffix).unwrap();
                    decoder.next().unwrap();
                    let Some(next) = next_cursor else {
                        return Ok(lines(decoder.terminal_mut()));
                    };
                    break next;
                }
                FrameKind::HistoryTombstone { reason, .. } => return Err(reason),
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
        let held = held(&mut first, &thin).await;
        let history = attach(&server, 1024 * 1024, 10, &[&thin, &wide]).await;
        whole_or_said(history, &held);

        let kill = phux_protocol::wire::frame::Command::KillResource {
            terminal_id: wide,
            operation_id: None,
        };
        command(&mut first, 7, kill).await;
        let history = attach(&server, 1024 * 1024, 10, &[&thin]).await;
        whole_or_said(history, &held);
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
        let history = attach(&server, 32 * 1024, 80, &[&full, &other]).await;
        assert_eq!(history, Err(HistoryTombstoneReason::Limit));
        drop(first);
        server.stop().await;
    });
}
