//! Pane sizes on attach: sent once, from the session's real arrangement,
//! and never while the viewport cannot hold the layout.

use super::*;
use crate::layout::{LayoutNode, SplitDir, split_at};

#[path = "sizing_fences.rs"]
mod fences;

fn left() -> ResourceId {
    ResourceId::local(1)
}

fn right() -> ResourceId {
    ResourceId::local(2)
}

/// `ATTACHED` for a session holding [`left`] (focused) and [`right`].
fn attached_with_two_panes() -> FrameKind {
    FrameKind::Attached {
        attach_id: 1,
        initial_client_id: ClientId::new(1),
        snapshot: SessionSnapshot::new(SessionId::new(1), WindowId::new(1), left())
            .with_sessions(vec![SessionInfo::new(SessionId::new(1), "test")])
            .with_windows(vec![WindowInfo::new(
                WindowId::new(1),
                SessionId::new(1),
                "test",
            )])
            .with_resources(vec![
                ResourceInfo::new(left(), WindowId::new(1), 80, 24),
                ResourceInfo::new(right(), WindowId::new(1), 80, 24),
            ]),
    }
}

/// One window showing [`left`] beside [`right`].
fn side_by_side() -> ArrangementDoc {
    let Ok(tree) = split_at(
        &LayoutNode::Leaf(left()),
        &left(),
        &right(),
        SplitDir::Horizontal,
        0.5,
    ) else {
        panic!("a leaf splits");
    };
    let mut doc = ArrangementDoc::single(left());
    let Some(window) = doc.active_group_mut() else {
        panic!("a single-pane document has a window");
    };
    window.tree = Some(tree);
    doc
}

/// An attach on a 100x30 terminal whose bootstrap outbound has gone and
/// whose first arrangement read is still owed, with what it sent so far.
async fn attach_awaiting_arrangement(
    attached: FrameKind,
) -> Result<(OwnedLoop, Connection, Connection, Vec<u8>, Vec<FrameKind>), AttachError> {
    let LoopRig {
        mut state,
        mut client,
        server,
        out,
    } = Box::pin(LoopRig::plain().bootstrapped(attached)).await;
    let mut server = Connection::from_stream(server);
    state.viewport_dims = (100, 30);
    state.set_control_dial(crate::attach::Dial::uds(std::path::Path::new(
        "/nonexistent/phux.sock",
    )));
    state.emit_deferred_bootstrap_outbound(&mut client).await?;
    state.peer_reader = None;
    let sent = frames_sent(&mut client, &mut server).await;
    Ok((state, client, server, out, sent))
}

/// The `(pane, (cols, rows))` of every `RESIZE_TERMINAL` in `frames`.
fn sizes(frames: Vec<FrameKind>) -> Vec<(ResourceId, (u16, u16))> {
    let mut sizes: Vec<_> = frames
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                ..
            } => Some((terminal_id, (cols, rows))),
            _ => None,
        })
        .collect();
    sizes.sort();
    sizes
}

/// The sizes sent since the last drain.
async fn sizes_sent(
    client: &mut Connection,
    server: &mut Connection,
) -> Vec<(ResourceId, (u16, u16))> {
    sizes(frames_sent(client, server).await)
}

/// The two tiles of [`side_by_side`] in `state`'s content area.
fn tiles(state: &SessionLoop) -> Vec<(ResourceId, (u16, u16))> {
    let content = state.content(None);
    let left_cols = (content.w - 1).div_ceil(2);
    vec![
        (left(), (left_cols, content.h)),
        (right(), (content.w - 1 - left_cols, content.h)),
    ]
}

/// A session with a split is sized once, each pane to its tile: the
/// one-pane fallback `ATTACHED` carries must not size the focused pane to
/// the whole content area first.
#[tokio::test(flavor = "current_thread")]
async fn attach_to_a_split_sizes_each_pane_once_and_never_to_the_whole_content()
-> Result<(), AttachError> {
    let (mut state, mut client, mut server, mut out, before_read) =
        attach_awaiting_arrangement(attached_with_two_panes()).await?;
    assert_eq!(
        sizes(before_read),
        [],
        "the fallback document is not the session's layout"
    );
    settle_layout(&mut state, &mut client, &mut out, Some(side_by_side())).await;
    let content = state.content(None);
    let sent = sizes_sent(&mut client, &mut server).await;
    assert_eq!(sent, tiles(&state), "one size per pane, its tile");
    assert!(
        sent.iter().all(|(_, size)| *size != (content.w, content.h)),
        "no pane is sized to the whole content area: {sent:?}"
    );
    Ok(())
}

/// A session that really has one pane is sized once, whether its record
/// says so, is absent, or cannot be read.
#[tokio::test(flavor = "current_thread")]
async fn attach_to_one_pane_sizes_it_once_whatever_the_read_finds() -> Result<(), AttachError> {
    for stored in [Some(ArrangementDoc::single(left())), None] {
        let (mut state, mut client, mut server, mut out, before_read) =
            attach_awaiting_arrangement(initial_attached()).await?;
        assert_eq!(sizes(before_read), []);
        settle_layout(&mut state, &mut client, &mut out, stored).await;
        let content = state.content(None);
        assert_eq!(
            sizes_sent(&mut client, &mut server).await,
            [(left(), (content.w, content.h))]
        );
    }
    // The control door refuses: the read fails, and the fallback this
    // client goes on showing is sized rather than left waiting.
    let (mut state, mut client, mut server, mut out, before_read) =
        attach_awaiting_arrangement(initial_attached()).await?;
    assert_eq!(sizes(before_read), []);
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(state.arrangement_unloaded(), "the read failed");
    let content = state.content(None);
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [(left(), (content.w, content.h))]
    );
    Ok(())
}

/// With no control door there is no read to wait for: the bootstrap pane is
/// the layout and is sized in the first drain.
#[tokio::test(flavor = "current_thread")]
async fn attach_with_no_arrangement_read_sizes_the_bootstrap_pane_at_once()
-> Result<(), AttachError> {
    let (mut state, mut client, mut server, _out) =
        loop_before_drain(ServerFeatureSet::new()).await;
    state.emit_deferred_bootstrap_outbound(&mut client).await?;
    let content = state.content(state.sidebar());
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [(left(), (content.w, content.h))]
    );
    Ok(())
}

/// A viewport the layout does not fit sends no size at all, and the first
/// layout change after it fits again sizes every pane, changed or not.
#[tokio::test(flavor = "current_thread")]
async fn a_viewport_too_small_for_the_layout_sends_no_sizes_and_recovers() -> Result<(), AttachError>
{
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(attached_with_two_panes()).await?;
    settle_layout(&mut state, &mut client, &mut out, Some(side_by_side())).await;
    drop(frames_sent(&mut client, &mut server).await);

    // Two panes and a divider need five columns.
    state.viewport_dims = (4, 30);
    state.size_workspace_panes(&mut client, None).await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    assert!(!state.sizing_withheld.is_empty());
    // Nor does a layout change while it still does not fit.
    state
        .emit_reflow_resizes(&mut client, &HashMap::new(), None)
        .await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);

    // It fits again. Nothing moved since the last tiling at this size, so a
    // diff alone would send nothing: the withheld pass is what is owed.
    state.viewport_dims = (100, 30);
    let unchanged = state.leaf_rects(None).unwrap_or_default();
    state
        .emit_reflow_resizes(&mut client, &unchanged, None)
        .await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, tiles(&state));
    assert!(state.sizing_withheld.is_empty());
    state
        .emit_reflow_resizes(&mut client, &unchanged, None)
        .await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    Ok(())
}

/// A one-pane session on a terminal with no room for a pane sends nothing.
#[tokio::test(flavor = "current_thread")]
async fn a_viewport_with_no_room_for_one_pane_sends_no_size() -> Result<(), AttachError> {
    let (mut state, mut client, mut server, _out) =
        loop_before_drain(ServerFeatureSet::new()).await;
    state.viewport_dims = (1, 1);
    state.emit_deferred_bootstrap_outbound(&mut client).await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    assert!(!state.sizing_withheld.is_empty());
    Ok(())
}

/// A SIGWINCH after the attach settled still sizes every pane to its tile.
#[tokio::test(flavor = "current_thread")]
async fn sigwinch_after_attach_resizes_every_pane_to_its_tile() -> Result<(), AttachError> {
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(attached_with_two_panes()).await?;
    settle_layout(&mut state, &mut client, &mut out, Some(side_by_side())).await;
    drop(frames_sent(&mut client, &mut server).await);
    state.sidebar_enabled = false;
    state.settings.sidebar.rail = false;
    state.on_resize(&mut client, &mut out).await?;
    // `on_resize` adopted the host's own size, whatever the test runs in.
    assert_eq!(sizes_sent(&mut client, &mut server).await, tiles(&state));
    Ok(())
}

/// A terminal that shrinks until the sidebar gives way to its rail sizes its
/// panes beside the rail at once, not beside the strip it had before.
#[tokio::test(flavor = "current_thread")]
async fn sigwinch_that_collapses_the_sidebar_sizes_panes_beside_the_rail() -> Result<(), AttachError>
{
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(initial_attached()).await?;
    settle_layout(
        &mut state,
        &mut client,
        &mut out,
        Some(ArrangementDoc::single(left())),
    )
    .await;
    // `on_resize` adopts the host's own size, whatever the test runs in: the
    // strip fits a terminal 40 columns wider than that, and only the rail
    // fits the host.
    let host = current_viewport_or_default();
    state.sidebar_enabled = true;
    state.settings.sidebar.rail = true;
    state.settings.sidebar.width = 20;
    state.settings.chrome.min_pane_cols = host.cols - 10;
    state.viewport_dims = (host.cols + 40, host.rows);
    let before = state.sidebar();
    assert_eq!(before.map(|strip| strip.width), Some(20));
    drop(frames_sent(&mut client, &mut server).await);

    state.on_resize(&mut client, &mut out).await?;

    let rail = state.sidebar();
    assert!(rail.is_some() && rail != before, "the strip gave way");
    let content = state.content(rail);
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [(left(), (content.w, content.h))]
    );
    Ok(())
}
