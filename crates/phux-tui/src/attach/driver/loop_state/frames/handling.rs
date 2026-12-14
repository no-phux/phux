//! Frame application and initial layout settlement.

use super::super::{
    AttachError, FrameEnv, FrameKind, FrameOutcome, ResourceId, SidebarReservation,
    handle_server_frame, undelivered_notices,
};

impl super::super::SessionLoop {
    /// Hand one inbound frame to the shared server-frame handler.
    pub(in crate::attach::driver::loop_state) fn handle_frame<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        frame: FrameKind,
        sidebar: Option<SidebarReservation>,
        defer_paint: bool,
    ) -> Result<FrameOutcome, AttachError> {
        self.plugin_sessions.observe_path_error(&frame);
        let retired_terminal = match &frame {
            FrameKind::ResourceClosed { terminal_id, .. } => Some(terminal_id.clone()),
            _ => None,
        };
        // A held switch defers every pane paint to the hold's release.
        let defer_paint = defer_paint || self.paint_held();
        let focus_trail = self.focus_history.visits.trail();
        let env = FrameEnv {
            status_bar: self.settings.status_bar.as_mut(),
            sidebar,
            viewport_dims: self.viewport_dims,
            overlay_active: self.overlays.is_active(),
            defer_paint,
            focus_trail: &focus_trail,
        };
        let float_result = self.lua.float_result(&frame);
        let mut outcome = handle_server_frame(&mut self.mirror, env, out, frame)?;
        if let Some(answer) = float_result {
            answer(&self.mirror.panes);
        }
        self.plugin_sessions
            .observe_legacy_presentation(&self.mirror.workspace, &self.mirror.panes);
        if outcome.layout_replaced {
            crate::attach::input_dispatch::DragGrab::retire_divider(&mut self.drag);
        }
        let depth = self.overlays.depth();
        self.deliver_clipboard_writes(out, &mut outcome)?;
        self.deliver_clipboard_reads(out, &mut outcome)?;
        self.ask_open_url(&mut outcome);
        // A prompt goes up over panes whose program may print nothing more:
        // paint it now, even from a frame whose panes wait for the pacer. A
        // held switch paints it at its release.
        if self.overlays.depth() > depth && !self.paint_held() {
            self.paint_overlay(out, sidebar);
        }
        self.record_frame_damage(&outcome);
        self.retire_closed_terminal_input(retired_terminal, &mut outcome);
        self.settle_layout_outcome(&mut outcome);
        Ok(outcome)
    }

    /// Account for painted/fenced damage and output held beneath overlays.
    fn record_frame_damage(&mut self, outcome: &FrameOutcome) {
        for terminal_id in &outcome.authoritative_damage {
            let fenced = self
                .input_replay
                .as_ref()
                .is_some_and(|journal| journal.borrow().delivery_fenced(terminal_id));
            if fenced {
                self.delivery_fence_paint_pending
                    .insert(terminal_id.clone());
                if outcome.painted_output.as_ref() != Some(terminal_id) {
                    self.pacer.withhold(terminal_id);
                }
            }
        }
        if let Some(terminal_id) = outcome.painted_output.as_ref() {
            self.clear_delivery_fence_after_paint(terminal_id);
        }
        // Deferred output under floating overlays is owed to the pacer.
        if outcome.painted_output.is_none() && self.overlay_floats() {
            for terminal_id in &outcome.authoritative_damage {
                self.pacer.withhold(terminal_id);
            }
        }
    }

    /// Retire replay state only for the terminal the server actually closed.
    fn retire_closed_terminal_input(
        &mut self,
        terminal_id: Option<ResourceId>,
        outcome: &mut FrameOutcome,
    ) {
        if let Some(terminal_id) = terminal_id {
            self.plugin_sessions.cancel_closed_legacy(&terminal_id);
            self.review.forget(&terminal_id);
            self.delivery_fence_paint_pending.remove(&terminal_id);
            if let Some(journal) = self.input_replay.as_ref() {
                let reports = journal
                    .borrow_mut()
                    .retire_terminal(&terminal_id, "the terminal closed");
                outcome.notices.extend(undelivered_notices(reports));
            }
        }
    }

    /// Adopt the initial read and replay held edits only onto a loaded layout.
    /// A successful retry must settle edits retained across an earlier failure.
    pub(in crate::attach::driver::loop_state) fn settle_layout_outcome(
        &mut self,
        outcome: &mut FrameOutcome,
    ) {
        if outcome.layout_get_answered {
            self.layout_read_complete = true;
            self.heal_initial_layout(outcome);
        }
        if (outcome.layout_get_answered || outcome.layout_replaced)
            && self.flush_deferred_arrangement_edits()
        {
            outcome.layout_replaced = true;
            outcome.emit_set_metadata = true;
        }
    }

    /// An absent record seeds missing members; an unread record is not
    /// absent, and an existing record keeps its views hidden.
    fn heal_initial_layout(&mut self, outcome: &mut FrameOutcome) {
        // #1207: heal a missing layout (and save it) instead of hiding
        // panes. A member the record leaves out was closed on purpose and
        // stays unarranged (R15); an unread record is not absent, so it is
        // never healed over.
        let key_absent = !outcome.layout_replaced && !self.arrangement_unloaded();
        if key_absent && self.place_unplaced_panes() {
            outcome.layout_replaced = true;
            outcome.emit_set_metadata = true;
        } else if key_absent && !self.mirror.workspace.groups.is_empty() {
            outcome.emit_set_metadata = true;
        }
    }

    /// Apply hidden-view edits queued while the layout read was outstanding.
    /// `true` when the adopted workspace changed and must be saved.
    pub(in crate::attach::driver::loop_state) fn flush_deferred_arrangement_edits(
        &mut self,
    ) -> bool {
        if !self.layout_read_complete || self.arrangement_unloaded() {
            return false;
        }
        let mut next_focus = self.mirror.focused_resource.clone();
        let members = self.mirror.reopenable_members(self.peers.focused_session);
        let changed = crate::attach::input_dispatch::apply_deferred_arrangement_edits(
            &mut self.deferred_arrangement_edits,
            &mut self.mirror.workspace,
            &mut self.mirror.geometry,
            &members,
            &self.mirror.panes,
            &mut self.mirror.zoomed,
            &mut next_focus,
        );
        if changed {
            self.focus_history
                .transition(&mut self.mirror.focused_resource, next_focus);
            self.mirror.predict.suspend();
            if let Some(focused) = self.mirror.focused_resource.as_ref() {
                super::super::reanchor_predict_to_pane(
                    &mut self.mirror.predict,
                    &self.mirror.panes,
                    focused,
                );
            }
        }
        changed
    }
}
