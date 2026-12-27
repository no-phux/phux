//! Stdin parsing, dispatch batches, and post-input side effects.

use super::super::{
    AttachError, CarriedSidebar, Connection, FrameKind, LoopExit, Notice, RepaintAccumulator,
    SidebarReservation, Step, input_expects_a_reply, view_rects,
};
use super::PriorView;

impl super::super::SessionLoop {
    /// One stdin read: EOF detaches cleanly, bytes become an input batch.
    pub(in crate::attach::driver::loop_state) async fn on_stdin<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        read: std::io::Result<usize>,
    ) -> Result<Step, AttachError> {
        let n = read.map_err(AttachError::Io)?;
        if n == 0 {
            // Stdin EOF — outer terminal closed. Detach cleanly.
            if !self.detach_pending {
                conn.send(&FrameKind::Detach).await?;
                conn.unbind_all_terminals();
                self.pending_stream_binds.clear();
                self.detach_pending = true;
            }
            return Ok(Step::Continue);
        }
        let mut events = std::mem::take(&mut self.input_events);
        self.parser.feed_into(&self.stdin_buf[..n], &mut events);
        crate::attach::cursor_shape::hear_cursor_shape(&mut self.parser);
        // What is pending now came with this read, and waits its own time.
        self.esc_deadline = None;
        self.send_clipboard_reply(conn).await?;
        self.refresh_default_colors(conn, out, sidebar).await?;
        let step = self.dispatch_batch(conn, out, sidebar, events).await?;
        // A prompt answered in this batch may have allowed a read.
        self.flush_clipboard_query(out)?;
        Ok(step)
    }

    /// The bare-ESC flush runs the same batch handling as a stdin read.
    pub(in crate::attach::driver::loop_state) async fn on_esc_flush<
        W: crate::attach::RenderSink,
    >(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) -> Result<Step, AttachError> {
        let mut events = std::mem::take(&mut self.input_events);
        self.parser.flush_into(&mut events);
        self.dispatch_batch(conn, out, sidebar, events).await
    }

    /// Dispatch one batch of decoded input events, then reflow and repaint
    /// whatever it moved. The buffer comes back drained (see `input_events`).
    pub(in crate::attach::driver::loop_state) async fn dispatch_batch<
        W: crate::attach::RenderSink,
    >(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        events: Vec<phux_protocol::input::InputEvent>,
    ) -> Result<Step, AttachError> {
        // Common (a partial CSI, an idle flush); nothing below can change.
        if !self.has_pending_dispatch(&events) {
            self.input_events = events;
            return Ok(Step::Continue);
        }
        if let Some(focused) = self.note_host_focus(&events) {
            self.focus_reports.set_outer(focused);
            self.on_host_focus(out, sidebar, focused);
        }
        // Computed before dispatch drains `events`; armed after, so it keys to
        // the pane focus landed on.
        let expects_reply = events.iter().any(input_expects_a_reply);
        // Pre-dispatch view, so zoom and sidebar toggles, and a resized or
        // rearranged window, can reflow PTYs.
        let rects = view_rects(
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            self.content(sidebar),
            self.viewport_dims,
        );
        let prior = PriorView {
            zoomed: self.mirror.zoomed.clone(),
            sidebar,
            active_window: self.mirror.workspace.active,
            floating: crate::attach::floating::floating_pane(&self.mirror.panes).is_some(),
            overlay: self.overlays.is_active(),
            viewports: self.viewport_offsets(&rects),
            rects,
        };
        let layout_changed = self.dispatch_and_ship(conn, out, sidebar, events).await?;
        // Reply grace keyed to the focused pane only, so a flood elsewhere
        // stays paced. Cleared by time, never by a paint.
        if expects_reply {
            self.pacer.note_input(
                self.mirror.focused_resource.as_ref(),
                tokio::time::Instant::now(),
            );
        }
        // A `toggle-sidebar` in this batch takes effect this iteration.
        let sidebar = self.sidebar();
        if let Some(exit) = self.take_session_switch() {
            return Ok(exit);
        }
        self.reflow_after_input(conn, sidebar, &prior, layout_changed)
            .await?;
        self.finish_input_side_effects(conn, out, sidebar, &prior, layout_changed)
            .await?;
        // A hidden-view action can request a retry on an otherwise quiet wire.
        let mut repaint = RepaintAccumulator::default();
        self.settle_arrangement_read(conn, out, sidebar, &mut repaint)
            .await?;
        self.drain_repaint(out, sidebar, &mut repaint);
        Ok(Step::Continue)
    }

    /// Whether typing kept from a closing pane can go to the next one now.
    pub(in crate::attach::driver::loop_state) fn kept_typing_is_due(&self) -> bool {
        let mirror = &self.mirror;
        mirror
            .kept_typing
            .due(&mirror.workspace, &mirror.panes, &mirror.expected_closes)
            .is_some()
    }

    fn has_pending_dispatch(&self, events: &[phux_protocol::input::InputEvent]) -> bool {
        !events.is_empty()
            || self.kept_typing_is_due()
            || !self.lua.ops.is_empty()
            || self.plugin_sessions.busy()
            || self
                .lua
                .owner
                .needs_retirement(self.settings.catalog.generation)
    }

    /// Always uncork and return the reusable event buffer, even on a failed send.
    async fn dispatch_and_ship<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        mut events: Vec<phux_protocol::input::InputEvent>,
    ) -> Result<bool, AttachError> {
        conn.cork();
        let dispatched = self.dispatch_input(conn, out, sidebar, &mut events).await;
        let shipped = conn.uncork().await;
        if shipped.is_ok() {
            phux_perf::echo_hop::record("send");
        }
        self.input_events = events;
        let changed = dispatched?;
        shipped?;
        Ok(changed)
    }

    /// Tell the bar whether the resolver is waiting at the prefix and which
    /// key mode is active; true when either changed since the last batch.
    fn sync_key_chip(&mut self) -> bool {
        let resolver = &self.settings.resolver;
        let pending = resolver.pending_at_prefix();
        let mode = resolver.active_mode();
        let Some(bar) = self.settings.status_bar.as_mut() else {
            return false;
        };
        let prefix_changed = bar.set_prefix_pending(pending);
        bar.set_key_mode(mode) | prefix_changed
    }

    /// A committed `switch-session` ends this loop before any repaint.
    fn take_session_switch(&mut self) -> Option<Step> {
        let target = self.switch_request.take()?;
        let kept = &mut self.mirror.kept_typing;
        kept.leave_out("you went to another session");
        let notice = kept.notice.take().map(Notice::warn);
        Some(Step::Exit(LoopExit::SwitchTo {
            target,
            sidebar: CarriedSidebar {
                enabled: self.sidebar_enabled,
                width: (self.settings.sidebar.width != self.configured_sidebar_width)
                    .then_some(self.settings.sidebar.width),
            },
            orphan_kills: self.orphans_for_switch(),
            review: std::mem::take(&mut self.review),
            peers: self.peers_for_switch(),
            notice,
        }))
    }
    /// Watches, chrome, overlay, inventory, config reload, and a host handoff.
    async fn finish_input_side_effects<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        prior: &PriorView,
        layout_changed: bool,
    ) -> Result<(), AttachError> {
        // The key chip follows the resolver (pending prefix, active key
        // mode): a bar-only paint when nothing else repaints the row.
        let chip_changed = self.sync_key_chip();
        if layout_changed {
            // An input action may have split/closed panes;
            // keep the agent-metadata watches in step with the set.
            self.sync_agent_meta(conn).await?;
            self.refresh_chrome();
            // Redraw only what the batch actually moved: a focus change is
            // chrome, a same-shaped window switch redraws the panes without a
            // whole-screen clear, and only a moved layout clears.
            let level = self.classify_repaint(prior, sidebar);
            self.repaint_view(out, sidebar, level);
        } else if chip_changed {
            self.paint_bar_row(out, sidebar);
        }
        if self.overlays.is_active() {
            self.paint_overlay(out, sidebar);
        }
        // One `GET_STATE` per batch when an action wanted a fresher inventory.
        if std::mem::take(&mut self.host_refresh_request) {
            self.request_host_inventory(conn).await?;
        }
        // Last, so the repaint reflects the new theme/bar.
        if self.reload_request {
            self.reload_request = false;
            self.reload_config(out, sidebar);
            Self::query_default_colors(out)?;
        }
        self.handoff_requested_host(conn).await;
        Ok(())
    }

    /// Leave for another machine. Detach first so the server
    /// records a detach rather than a dropped client, then restore the
    /// terminal exactly as a detach does and become `phux attach` there.
    async fn handoff_requested_host(&mut self, conn: &mut Connection) {
        // This client ends here, so what is typed gets to its pane first.
        if self.mirror.kept_typing.deadline().is_some() {
            return;
        }
        let Some((host, session)) = self.host_switch_request.take() else {
            return;
        };
        let _ = conn.send(&FrameKind::Detach).await;
        let visits = crate::attach::hosts::recorded_origin()
            .map(|origin| self.focus_history.visits.handoff(origin.host_name()));
        super::super::super::terminal::hand_off_to_host(&host, &session, visits.as_deref());
    }
}
