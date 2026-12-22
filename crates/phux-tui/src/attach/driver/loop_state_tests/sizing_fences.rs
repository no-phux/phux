//! What holds a pane size back, and what is owed once it lifts: the attach's
//! first arrangement read, and a window the viewport cannot hold.

use super::*;
use crate::layout::{Group, LayoutState, Rect};

fn third() -> ResourceId {
    ResourceId::local(3)
}

/// `ATTACHED` for a session holding [`left`] (focused), [`right`] and
/// [`third`].
fn attached_with_three_panes() -> FrameKind {
    let pane = |id| ResourceInfo::new(id, WindowId::new(1), 80, 24);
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
            .with_resources(vec![pane(left()), pane(right()), pane(third())]),
    }
}

/// A shown window holding [`left`] alone, and a second one showing
/// [`right`] beside [`third`].
fn one_pane_then_a_split() -> ArrangementDoc {
    let Ok(tree) = split_at(
        &LayoutNode::Leaf(right()),
        &right(),
        &third(),
        SplitDir::Horizontal,
        0.5,
    ) else {
        panic!("a leaf splits");
    };
    let mut doc = ArrangementDoc::single(left());
    doc.groups.push(Group::new(
        "2".to_owned(),
        LayoutState {
            tree: Some(tree),
            focus: Some(right()),
        },
    ));
    doc
}

/// The sizes of `first` beside `second` in `content`.
fn split_tiles(
    content: Rect,
    first: ResourceId,
    second: ResourceId,
) -> Vec<(ResourceId, (u16, u16))> {
    let first_cols = (content.w - 1).div_ceil(2);
    vec![
        (first, (first_cols, content.h)),
        (second, (content.w - 1 - first_cols, content.h)),
    ]
}

/// A SIGWINCH or a reflow frame that gets in before the first arrangement
/// read sizes nothing: the workspace is still the one-pane fallback. The
/// read then sizes every pane once, at the dimensions the resize adopted.
#[tokio::test(flavor = "current_thread")]
async fn a_resize_before_the_first_read_sends_no_size() -> Result<(), AttachError> {
    let LoopRig {
        mut state,
        mut client,
        server,
        mut out,
    } = Box::pin(LoopRig::plain().bootstrapped(attached_with_two_panes())).await;
    let mut server = Connection::from_stream(server);
    state.set_control_dial(crate::attach::Dial::uds(std::path::Path::new(
        "/nonexistent/phux.sock",
    )));

    // Before the first burst: the subscriptions are not even open.
    state.on_resize(&mut client, &mut out, None).await?;
    state
        .emit_reflow_resizes(&mut client, &HashMap::new(), None)
        .await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);

    // The read is owed and has not settled.
    state.emit_deferred_bootstrap_outbound(&mut client).await?;
    state.peer_reader = None;
    state.on_resize(&mut client, &mut out, None).await?;
    state
        .emit_reflow_resizes(&mut client, &HashMap::new(), None)
        .await?;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);

    settle_layout(&mut state, &mut client, &mut out, Some(side_by_side())).await;
    assert_eq!(sizes_sent(&mut client, &mut server).await, tiles(&state));
    Ok(())
}

/// A control door that takes the dial and does not answer must not leave
/// the session unsized: past the deadline the pane this client shows is
/// sized, while the read is still out.
#[tokio::test(flavor = "current_thread")]
async fn a_silent_control_door_does_not_leave_the_session_unsized() -> Result<(), AttachError> {
    let Ok(dir) = tempfile::tempdir() else {
        panic!("a temporary directory");
    };
    let path = dir.path().join("door.sock");
    let Ok(door) = tokio::net::UnixListener::bind(&path) else {
        panic!("the door binds");
    };
    let LoopRig {
        mut state,
        mut client,
        server,
        mut out,
    } = Box::pin(LoopRig::plain().bootstrapped(initial_attached())).await;
    let mut server = Connection::from_stream(server);
    state.viewport_dims = (100, 30);
    state.set_control_dial(crate::attach::Dial::uds(&path));
    state.emit_deferred_bootstrap_outbound(&mut client).await?;
    state.peer_reader = None;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    let content = state.content(None);

    // The door says nothing until the server has been sent a size, so a
    // size sent only after the read would never come.
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let silent_door = async move {
        let held = door.accept().await;
        let _ = released.await;
        drop((held, door));
    };
    let sized_meanwhile = async {
        let size = loop {
            match server.recv().await {
                Ok(FrameKind::ResizeTerminal {
                    terminal_id,
                    cols,
                    rows,
                    ..
                }) => break Some((terminal_id, (cols, rows))),
                Ok(_) => {}
                Err(_) => break None,
            }
        };
        let _ = release.send(());
        size
    };
    let mut repaint = RepaintAccumulator::default();
    let settle = state.settle_arrangement_read(&mut client, &mut out, None, &mut repaint);
    let all = Box::pin(async { tokio::join!(settle, silent_door, sized_meanwhile) });
    let Ok((settled, (), size)) = tokio::time::timeout(Duration::from_secs(10), all).await else {
        panic!("no pane was sized while the control door was silent");
    };
    settled?;
    assert_eq!(size, Some((left(), (content.w, content.h))));
    assert!(state.arrangement_unloaded(), "the door never answered");
    Ok(())
}

/// A window that is not shown and does not fit is owed alone: a change in
/// the shown window re-sends nothing it already sized, and once the hidden
/// window fits it is sized in full while the shown one is sized by diff.
#[tokio::test(flavor = "current_thread")]
async fn a_hidden_window_that_does_not_fit_does_not_resend_the_others() -> Result<(), AttachError> {
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(attached_with_three_panes()).await?;
    // Room for one pane, not for two and a divider.
    state.viewport_dims = (4, 30);
    settle_layout(
        &mut state,
        &mut client,
        &mut out,
        Some(one_pane_then_a_split()),
    )
    .await;
    let small = state.content(None);
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [(left(), (small.w, small.h))]
    );
    assert_eq!(state.sizing_withheld.len(), 1, "the hidden window is owed");

    let shown = state.leaf_rects(None).unwrap_or_default();
    state.emit_reflow_resizes(&mut client, &shown, None).await?;
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [],
        "the shown window holds the size it was sent"
    );
    assert_eq!(state.sizing_withheld.len(), 1);

    state.viewport_dims = (100, 30);
    state.emit_reflow_resizes(&mut client, &shown, None).await?;
    let content = state.content(None);
    let mut expected = split_tiles(content, right(), third());
    expected.insert(0, (left(), (content.w, content.h)));
    assert_eq!(sizes_sent(&mut client, &mut server).await, expected);
    assert!(state.sizing_withheld.is_empty());
    Ok(())
}

/// A layout first loaded by a retry, after the attach's own read failed and
/// sized the fallback, sizes every window and not only the shown one.
#[tokio::test(flavor = "current_thread")]
async fn a_layout_loaded_by_a_retry_sizes_every_window() -> Result<(), AttachError> {
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(attached_with_three_panes()).await?;
    settle_read(&mut state, &mut client, &mut out).await;
    assert!(state.arrangement_unloaded(), "the first read failed");
    let content = state.content(None);
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        [(left(), (content.w, content.h))]
    );

    settle_layout(
        &mut state,
        &mut client,
        &mut out,
        Some(one_pane_then_a_split()),
    )
    .await;
    let sent = sizes_sent(&mut client, &mut server).await;
    for tile in split_tiles(content, right(), third()) {
        assert!(sent.contains(&tile), "the hidden window is sized: {sent:?}");
    }
    Ok(())
}

/// The input path settles a withheld pass too: a batch that moves the view
/// while the layout does not fit sends nothing, and the first one after it
/// fits sizes every pane even though no tile changed across the batch.
#[tokio::test(flavor = "current_thread")]
async fn input_after_a_viewport_too_small_sizes_every_pane_once_it_fits() -> Result<(), AttachError>
{
    let (mut state, mut client, mut server, mut out, _) =
        attach_awaiting_arrangement(attached_with_two_panes()).await?;
    use_shipped_settings(&mut state);
    settle_layout(&mut state, &mut client, &mut out, Some(side_by_side())).await;
    drop(frames_sent(&mut client, &mut server).await);
    // Zoom and back: the layout is reported changed, and ends as it began.
    let zoom_and_back = || {
        ["C-a", "z", "C-a", "z"]
            .into_iter()
            .map(chord_press)
            .collect::<Vec<_>>()
    };

    state.viewport_dims = (4, 30);
    let sidebar = state.sidebar();
    state.size_workspace_panes(&mut client, sidebar).await?;
    dispatch(&mut state, &mut client, &mut out, zoom_and_back()).await;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    assert!(!state.sizing_withheld.is_empty());

    state.viewport_dims = (100, 30);
    dispatch(&mut state, &mut client, &mut out, zoom_and_back()).await;
    let content = state.content(state.sidebar());
    assert_eq!(
        sizes_sent(&mut client, &mut server).await,
        split_tiles(content, left(), right())
    );
    assert!(state.sizing_withheld.is_empty());
    dispatch(&mut state, &mut client, &mut out, zoom_and_back()).await;
    assert_eq!(sizes_sent(&mut client, &mut server).await, []);
    Ok(())
}
