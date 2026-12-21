//! Outer-terminal viewport reads, the SIGWINCH frame builder, and the
//! per-leaf PTY reflow emitters.

use std::collections::HashMap;
use std::io::{self, IsTerminal};
use std::os::fd::AsFd;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{FrameKind, ViewportInfo};

use crate::attach::connection::Connection;
use crate::attach::outcome::AttachError;
use crate::attach::surface_leaf::SurfaceLeaves;
use crate::layout::{ArrangementDoc, LayoutState, Slot};

use super::session_io::send_unless_peer_gone;

/// What a sizing pass did with the tiles it computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "a withheld pass is owed again once the layout fits"]
pub(super) enum Sizing {
    /// Every changed pane that takes a size was sent one.
    Sent,
    /// The viewport is under the layout's minimum, so the tiles are not
    /// sizes: nothing was sent for that window.
    Withheld,
}

impl Sizing {
    /// Both passes together: withheld if either was.
    pub(super) fn and(self, other: Self) -> Self {
        if self == Self::Withheld { self } else { other }
    }
}

/// The zoom- and sidebar-honoring per-leaf rects (empty without a seeded
/// tree), via the paint path's memoized tiling since it runs every batch.
pub(super) fn view_rects(
    workspace: &ArrangementDoc,
    zoomed: Option<&ResourceId>,
    content: crate::layout::Rect,
    viewport_dims: (u16, u16),
) -> HashMap<ResourceId, crate::layout::Rect> {
    workspace
        .render_group(zoomed)
        .filter(|ls| ls.tree.is_some())
        .map_or_default(|ls| {
            crate::attach::paint::with_tiling(ls.as_ref(), content, viewport_dims, |tiling| {
                tiling.rects.clone()
            })
        })
}

/// Emit `RESIZE_TERMINAL` for each pane whose rect changed from `prev_rects`
/// (after a zoom or sidebar toggle), before repainting. `cell_px` rides
/// every resize when the server applies it.
pub(super) async fn emit_view_reflow(
    conn: &mut Connection,
    leaves: SurfaceLeaves<'_>,
    workspace: &ArrangementDoc,
    zoomed: Option<&ResourceId>,
    prev_rects: &HashMap<ResourceId, crate::layout::Rect>,
    content: crate::layout::Rect,
    cell_px: Option<(u16, u16)>,
) -> Result<Sizing, AttachError> {
    let Some(ls) = workspace.render_group(zoomed) else {
        return Ok(Sizing::Sent);
    };
    emit_layout_reflow(
        conn,
        leaves,
        ls.as_ref(),
        &workspace.slots,
        prev_rects,
        content,
        cell_px,
    )
    .await
}

/// `resized` and, after each resized slot's shown tab, its hidden tabs at
/// the same size, so switching tabs never reflows a program.
fn with_hidden_tabs(
    resized: Vec<(ResourceId, crate::layout::Rect)>,
    slots: &[Slot],
) -> Vec<(ResourceId, crate::layout::Rect)> {
    let mut out = Vec::with_capacity(resized.len());
    for (id, rect) in resized {
        let hidden = slots
            .iter()
            .filter(|slot| slot.showing() == &id)
            .flat_map(|slot| slot.strip.iter().filter(|tab| **tab != id))
            .map(|tab| (tab.clone(), rect));
        out.extend(std::iter::once((id.clone(), rect)).chain(hidden));
    }
    out
}

/// Emit `RESIZE_TERMINAL` for each pane whose tile changed size between two
/// [`view_rects`] of the same window; nothing while `rects` does not fit.
pub(super) async fn emit_moved_tiles(
    conn: &mut Connection,
    leaves: SurfaceLeaves<'_>,
    slots: &[Slot],
    prev_rects: &HashMap<ResourceId, crate::layout::Rect>,
    rects: &HashMap<ResourceId, crate::layout::Rect>,
    cell_px: Option<(u16, u16)>,
) -> Result<Sizing, AttachError> {
    if rects
        .values()
        .any(|rect| crate::attach::reflow::below_leaf_floor(*rect))
    {
        return Ok(Sizing::Withheld);
    }
    let moved = rects
        .iter()
        .filter(|(terminal_id, rect)| {
            prev_rects
                .get(*terminal_id)
                .is_none_or(|prev| (prev.w, prev.h) != (rect.w, rect.h))
        })
        .map(|(id, rect)| (id.clone(), *rect))
        .collect();
    for (terminal_id, rect) in &with_hidden_tabs(moved, slots) {
        if !resizable(conn, leaves, terminal_id) {
            continue;
        }
        conn.send(&FrameKind::ResizeTerminal {
            terminal_id: terminal_id.clone(),
            cols: rect.w,
            rows: rect.h,
            cell_px,
        })
        .await?;
    }
    Ok(Sizing::Sent)
}

/// Size every window of the workspace, shown or not: a window switch is a
/// paint, never a resize. A window the viewport cannot hold is skipped and
/// reported as [`Sizing::Withheld`].
pub(super) async fn emit_bootstrap_workspace_reflow(
    conn: &mut Connection,
    leaves: SurfaceLeaves<'_>,
    workspace: &ArrangementDoc,
    zoomed: Option<&ResourceId>,
    content: crate::layout::Rect,
    cell_px: Option<(u16, u16)>,
) -> Result<Sizing, AttachError> {
    let no_previous_rects = HashMap::new();
    let mut sizing = Sizing::Sent;
    for (index, window) in workspace.groups.iter().enumerate() {
        let window_sizing = if index == workspace.active {
            emit_view_reflow(
                conn,
                leaves,
                workspace,
                zoomed,
                &no_previous_rects,
                content,
                cell_px,
            )
            .await?
        } else {
            let previous = &no_previous_rects;
            emit_layout_reflow(
                conn,
                leaves,
                &window.state,
                &workspace.slots,
                previous,
                content,
                cell_px,
            )
            .await?
        };
        sizing = sizing.and(window_sizing);
    }
    Ok(sizing)
}

/// Emit the resize diff for one concrete window layout. A layout the
/// viewport cannot hold sends nothing: its tiles are whatever was left over,
/// and a program resized to one would reflow its text for no view.
async fn emit_layout_reflow(
    conn: &mut Connection,
    leaves: SurfaceLeaves<'_>,
    layout: &LayoutState,
    slots: &[Slot],
    prev_rects: &HashMap<ResourceId, crate::layout::Rect>,
    content: crate::layout::Rect,
    cell_px: Option<(u16, u16)>,
) -> Result<Sizing, AttachError> {
    let diff = crate::attach::reflow::compute_reflow(layout, prev_rects, content);
    if diff.too_small {
        tracing::debug!(
            cols = content.w,
            rows = content.h,
            "viewport too small for current layout; pane sizes withheld",
        );
        return Ok(Sizing::Withheld);
    }
    for (terminal_id, new_rect) in &with_hidden_tabs(diff.changed, slots) {
        // A leaf a persisted layout names before its ATTACH_RESOURCE is
        // confirmed has no QUIC stream yet, and may name a pane that died
        // with a previous server. It is sized once its stream binds.
        if !resizable(conn, leaves, terminal_id) {
            tracing::debug!(
                ?terminal_id,
                "reflow: skipping a leaf with no terminal stream"
            );
            continue;
        }
        send_unless_peer_gone(
            conn,
            &FrameKind::ResizeTerminal {
                terminal_id: terminal_id.clone(),
                cols: new_rect.w,
                rows: new_rect.h,
                cell_px,
            },
        )
        .await?;
    }
    Ok(Sizing::Sent)
}

/// Whether `RESIZE_TERMINAL` may name `terminal_id`: a routable stream that
/// is not a document or surface leaf (whose geometry is its own).
fn resizable(conn: &Connection, leaves: SurfaceLeaves<'_>, terminal_id: &ResourceId) -> bool {
    conn.can_route_terminal(terminal_id) && !leaves.contains(terminal_id)
}

/// The current viewport, or 80x24 (logged) if the query fails.
pub(super) fn current_viewport_or_default() -> ViewportInfo {
    match current_viewport() {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(error = %err, "tcgetwinsize failed; falling back to 80x24");
            ViewportInfo::new(80, 24)
        }
    }
}

/// Per-cell pixel fallback; MUST equal the server's `DEFAULT_CELL_PX` so
/// `INPUT_MOUSE` positions quantize back to the same cell (docs/protocol.md#input).
pub(super) const HOST_CELL_PX_FALLBACK: (u16, u16) = (8, 16);

/// The host's per-cell pixel size, floored exactly as the server derives it.
pub(super) fn host_cell_px(viewport: &ViewportInfo) -> (u16, u16) {
    resize_cell_px(viewport).unwrap_or(HOST_CELL_PX_FALLBACK)
}

/// The cell size each `RESIZE_TERMINAL` carries: the one the host
/// actually reported, or `None` without usable pixel metrics (the server
/// then keeps the pane's last cell size).
pub(super) fn resize_cell_px(viewport: &ViewportInfo) -> Option<(u16, u16)> {
    if viewport.cols == 0 || viewport.rows == 0 {
        return None;
    }
    let w = viewport.pixel_w? / viewport.cols;
    let h = viewport.pixel_h? / viewport.rows;
    (w > 0 && h > 0).then_some((w, h))
}

/// Read the controlling-TTY size via `tcgetwinsize` and return the
/// matching [`ViewportInfo`]. Pixel dimensions are reported when the
/// kernel provides them.
pub(super) fn current_viewport() -> Result<ViewportInfo, AttachError> {
    let stdout = io::stdout();
    if !stdout.is_terminal() {
        // Fall back to a sane default if stdout isn't a TTY (rare for the
        // attach path; the early TTY check should have caught this).
        return Ok(ViewportInfo::new(80, 24));
    }
    let size = rustix::termios::tcgetwinsize(stdout.as_fd())
        .map_err(|err| AttachError::Terminal(format!("tcgetwinsize: {err}")))?;
    let pixel_w = if size.ws_xpixel == 0 {
        None
    } else {
        Some(size.ws_xpixel)
    };
    let pixel_h = if size.ws_ypixel == 0 {
        None
    } else {
        Some(size.ws_ypixel)
    };
    Ok(ViewportInfo::new(size.ws_col, size.ws_row).with_pixels(pixel_w, pixel_h))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A resized slot brings its hidden tabs to the same size, so showing
    /// one never reflows its program.
    #[test]
    fn hidden_slot_tabs_follow_their_slot_s_size() {
        let tid = ResourceId::local;
        let rect = crate::layout::Rect {
            x: 0,
            y: 1,
            w: 40,
            h: 20,
        };
        let slot = Slot {
            strip: vec![tid(2), tid(3)],
            default: 0,
            shown: 0,
        };
        let resized = with_hidden_tabs(vec![(tid(2), rect), (tid(1), rect)], &[slot]);
        assert_eq!(resized, [(tid(2), rect), (tid(3), rect), (tid(1), rect)]);
    }
    use crate::attach::surface_leaf::LeafBook;
    use tokio::net::UnixStream;

    /// A restored workspace reflow must include off-screen windows. They are
    /// not painted yet, but their first ordinary paint must not depend on a
    /// later window switch doing a corrective resize.
    #[tokio::test]
    async fn restored_workspace_reflow_sizes_panes_in_every_window() {
        let first = ResourceId::local(1);
        let second = ResourceId::local(2);
        let document = ResourceId::local(3);
        let mut workspace = ArrangementDoc::single(first.clone());
        // A document leaf beside the first pane tiles a placeholder: it
        // takes no RESIZE_TERMINAL, and the terminals size as before.
        let tree = crate::layout::split_at(
            &crate::layout::LayoutNode::Leaf(first),
            &ResourceId::local(1),
            &document,
            crate::layout::SplitDir::Horizontal,
            0.5,
        )
        .expect("split");
        workspace.active_group_mut().expect("window").tree = Some(tree);
        workspace.add_group("2".to_owned(), second.clone());
        workspace.select(0);
        // The graph names it; no document bootstrap reaches this client.
        let (kernel, ..) = crate::attach::pane_state::published_test_state(&[]);
        let mut book = LeafBook::default();
        book.learn(&[phux_protocol::wire::info::ResourceInfo::resource(
            document.clone(),
            phux_protocol::ResourceKind::Document,
        )]);

        let viewport = (100, 30);
        let content = crate::layout::Rect {
            x: 0,
            y: 0,
            w: viewport.0,
            h: viewport.1,
        };
        let (client_stream, server_stream) = UnixStream::pair().expect("pair");
        let mut client = Connection::from_stream(client_stream);
        let mut server = Connection::from_stream(server_stream);
        let (sent, received) = tokio::join!(
            emit_bootstrap_workspace_reflow(
                &mut client,
                SurfaceLeaves::new(&kernel, &book),
                &workspace,
                None,
                content,
                Some((9, 18)),
            ),
            async {
                [
                    server.recv().await.expect("first resize frame"),
                    server.recv().await.expect("second resize frame"),
                ]
            },
        );

        drop(client);
        assert_eq!(sent.expect("bootstrap reflow sends"), Sizing::Sent);
        assert!(
            server.recv().await.is_err(),
            "nothing follows the two terminal resizes"
        );
        drop(server);
        let resized: HashMap<_, _> = received
            .into_iter()
            .map(|frame| match frame {
                FrameKind::ResizeTerminal {
                    terminal_id,
                    cols,
                    rows: 30,
                    cell_px: Some((9, 18)),
                } => (terminal_id, cols),
                other => panic!("expected a 30-row resize at 9x18 px, got {other:?}"),
            })
            .collect();
        assert!(resized[&ResourceId::local(1)] < 100, "{resized:?}");
        assert_eq!(resized.get(&second), Some(&100), "{resized:?}");
        assert!(!resized.contains_key(&document), "{resized:?}");
    }

    /// The resize cell size is the host's reported cell, only
    /// when the server applies it and the host reports pixel metrics.
    #[test]
    fn resize_cell_px_needs_real_metrics() {
        let metered = ViewportInfo::new(100, 30).with_pixels(Some(900), Some(540));
        assert_eq!(resize_cell_px(&metered), Some((9, 18)));
        assert_eq!(resize_cell_px(&ViewportInfo::new(100, 30)), None);
        assert_eq!(
            host_cell_px(&ViewportInfo::new(100, 30)),
            HOST_CELL_PX_FALLBACK
        );
    }

    #[tokio::test]
    async fn reflow_write_after_peer_close_preserves_final_exit_frame() {
        let terminal_id = ResourceId::local(1);
        let workspace = ArrangementDoc::single(terminal_id.clone());
        let (client_stream, server_stream) = UnixStream::pair().expect("pair");
        let mut client = Connection::from_stream(client_stream);
        let mut server = Connection::from_stream(server_stream);
        server
            .send(&FrameKind::ResourceClosed {
                terminal_id: terminal_id.clone(),
                exit_status: Some(7),
                reason: phux_protocol::wire::frame::CloseReason::Exited,
                signal: None,
            })
            .await
            .expect("queue final close");
        drop(server);

        let (kernel, ..) = crate::attach::pane_state::published_test_state(&[]);
        let book = LeafBook::default();
        emit_view_reflow(
            &mut client,
            SurfaceLeaves::new(&kernel, &book),
            &workspace,
            None,
            &HashMap::new(),
            crate::layout::Rect {
                x: 0,
                y: 0,
                w: 100,
                h: 30,
            },
            None,
        )
        .await
        .map(drop)
        .expect("a peer-gone resize must leave the read side in charge");
        let close = client.recv().await.expect("read final close");
        drop(client);
        assert!(matches!(
            close,
            FrameKind::ResourceClosed {
                terminal_id: closed,
                exit_status: Some(7),
                ..
            } if closed == terminal_id
        ));
    }
}
