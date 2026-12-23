//! View geometry snapshots, repaint classification, and PTY reflow.

use super::super::{
    AttachError, Connection, HashMap, RepaintLevel, ResourceId, SidebarReservation,
    current_viewport_or_default, emit_moved_tiles, emit_view_reflow, host_cell_px, resize_cell_px,
    view_rects,
};
use super::PriorView;

/// How much of the view a batch that reported `layout_changed` must redraw:
///
/// * same panes on the same cells (only focus moved): [`RepaintLevel::Chrome`];
/// * same rectangles holding different panes: [`RepaintLevel::Panes`], drawn
///   in place with no clear, so a tab click does not flash on a terminal
///   without DEC 2026. Taken only when the new tiling covers every old cell
///   and every pane has a published replica;
/// * anything else: [`RepaintLevel::Full`].
///
/// The rect diff cannot see overlay boxes, so `SessionLoop::classify_repaint`
/// forces `Full` first when the batch dismissed a modal or toggled the
/// floating overlay.
pub(in crate::attach::driver::loop_state) fn classify_repaint(
    before: &HashMap<ResourceId, crate::layout::Rect>,
    after: &HashMap<ResourceId, crate::layout::Rect>,
    pane_paints: impl Fn(&ResourceId) -> bool,
) -> RepaintLevel {
    if before == after {
        return RepaintLevel::Chrome;
    }
    if super::same_rects(before, after) && after.keys().all(pane_paints) {
        return RepaintLevel::Panes;
    }
    RepaintLevel::Full
}

/// Whether two tilings paint the same rectangles, ignoring which pane holds
/// each (a pane swap, or a switch between same-shaped windows). Order-free.
pub(in crate::attach::driver::loop_state) fn same_rects(
    a: &HashMap<ResourceId, crate::layout::Rect>,
    b: &HashMap<ResourceId, crate::layout::Rect>,
) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let sorted = |m: &HashMap<ResourceId, crate::layout::Rect>| {
        let mut rects: Vec<(u16, u16, u16, u16)> =
            m.values().map(|r| (r.y, r.x, r.w, r.h)).collect();
        rects.sort_unstable();
        rects
    };
    sorted(a) == sorted(b)
}

impl super::super::SessionLoop {
    /// How much of the view a batch that reported `layout_changed` must
    /// redraw. A dismissed modal or toggled floating overlay forces
    /// [`RepaintLevel::Full`]; otherwise [`classify_repaint`]'s rect diff,
    /// with [`RepaintLevel::Rows`] for a pane whose viewport scrolled.
    pub(super) fn classify_repaint(
        &self,
        prior: &PriorView,
        sidebar: Option<SidebarReservation>,
    ) -> RepaintLevel {
        // A floating box came or went, or a modal was dismissed, over
        // unchanged tiles: only a full clear-and-recompose removes the box and
        // restores the pane cells it covered.
        let floating = crate::attach::floating::floating_pane(&self.mirror.panes).is_some();
        if prior.floating != floating || (prior.overlay && !self.overlays.is_active()) {
            return RepaintLevel::Full;
        }
        let after = view_rects(
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            self.content(sidebar),
            self.viewport_dims,
        );
        // A placeholder tile blanks and redraws its whole rect, so it paints
        // in place like a published pane.
        let kernel = &self.mirror.engine_kernel;
        let level = super::classify_repaint(&prior.rects, &after, |id| {
            self.mirror.surface_leaves().contains(id)
                || (self.mirror.panes.contains_key(id)
                    && crate::attach::pane_state::published_terminal(kernel, id).is_some())
        });
        if level == RepaintLevel::Chrome && self.viewport_offsets(&after) != prior.viewports {
            return RepaintLevel::Rows;
        }
        level
    }

    /// The history viewport offset of every pane the view draws: the tiled
    /// panes in `rects` plus the floating overlay's pane. A pane with no
    /// published grid has no offset and is left out.
    pub(super) fn viewport_offsets(
        &self,
        rects: &HashMap<ResourceId, crate::layout::Rect>,
    ) -> HashMap<ResourceId, u64> {
        rects
            .keys()
            .chain(crate::attach::floating::floating_pane(&self.mirror.panes))
            .filter_map(|id| {
                let terminal =
                    crate::attach::pane_state::published_terminal(&self.mirror.engine_kernel, id)?;
                let offset = terminal.scrollbar().ok()?.offset;
                Some((id.clone(), offset))
            })
            .collect()
    }

    /// Resize PTYs whose tile changed because this batch moved the view. A
    /// window withheld earlier is settled here in full instead.
    pub(super) async fn reflow_after_input(
        &mut self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
        prior: &PriorView,
        layout_changed: bool,
    ) -> Result<(), AttachError> {
        // Client-local geometry (zoom, sidebar) changed.
        let view_moved = self.mirror.zoomed != prior.zoomed || sidebar != prior.sidebar;
        // This window's own layout moved (a window switch is not a resize),
        // or windows were rearranged on the way to another one.
        let same_window = self.mirror.workspace.active == prior.active_window;
        let layout_moved = layout_changed
            && (same_window || !self.sizing_withheld.is_empty())
            && !self.detach_pending;
        if !view_moved && !layout_moved {
            return Ok(());
        }
        if self.sizing_awaits_first_read() {
            return Ok(());
        }
        if !self.detach_pending && self.settle_withheld_windows(conn, sidebar).await? {
            return Ok(());
        }
        if !view_moved && !same_window {
            return Ok(());
        }
        let sizing = if view_moved {
            emit_view_reflow(
                conn,
                self.mirror.surface_leaves(),
                &self.mirror.geometry.project(&self.mirror.workspace),
                self.mirror.zoomed.as_ref(),
                &prior.rects,
                self.content(sidebar),
                self.resize_cell_px,
            )
            .await?
        } else {
            // Resize exactly the panes whose tile changed.
            let rects = view_rects(
                &self.mirror.geometry.project(&self.mirror.workspace),
                self.mirror.zoomed.as_ref(),
                self.content(sidebar),
                self.viewport_dims,
            );
            let leaves = self.mirror.surface_leaves();
            emit_moved_tiles(
                conn,
                leaves,
                &self.mirror.workspace.slots,
                &prior.rects,
                &rects,
                self.resize_cell_px,
            )
            .await?
        };
        self.note_view_sizing(sizing);
        Ok(())
    }

    /// Adopt the outer terminal's new size: tell the server, reflow every
    /// PTY, and rebuild the viewport from the authoritative snapshot.
    pub(in crate::attach::driver::loop_state) async fn on_resize<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
    ) -> Result<(), AttachError> {
        let previous_dims = self.viewport_dims;
        let viewport = current_viewport_or_default();
        self.viewport_dims = (viewport.cols.max(1), viewport.rows.max(1));
        // The new width decides whether the strip still fits, so a reservation
        // made for the old one would size the panes beside a strip that is gone.
        let sidebar = self.sidebar();
        // Same cell grid: the server updates pixels without a resync, and the
        // mirror still matches the screen. Clearing here would leave it blank.
        let grid_unchanged = self.viewport_dims == previous_dims;
        self.cell_px_dims = host_cell_px(&viewport);
        // No window-size vote; the pane targets carry the tiles.
        self.resize_cell_px = resize_cell_px(&viewport);
        self.size_workspace_panes(conn, sidebar).await?;
        // A real reflow clears; the server's resync snapshot refills it. A
        // held switch keeps the old frame, and a same-grid resize is left on
        // screen (no snapshot comes to refill a clear).
        if !grid_unchanged && !self.paint_held() {
            let _ = out.write_all(b"\x1b[2J\x1b[H");
        }
        crate::attach::pane_state::invalidate_all_fronts(&mut self.mirror.panes);
        // A pointer-pinned overlay (context menu) is stale now: drop it before
        // the repaint so it cannot capture keys invisibly.
        if self.overlays.dismiss_stale_on_resize() {
            tracing::debug!("resize: dropped a pinned overlay whose geometry went stale");
        }
        if self.overlays.is_active() {
            // Survivors adopt the focused pane's new size (copy mode clamps
            // against it).
            self.sync_overlays(sidebar);
            self.paint_overlay(out, sidebar);
        } else {
            let _ = out.flush();
        }
        Ok(())
    }
}
