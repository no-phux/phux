//! Pane input forwarding and paste protection.

use super::{
    AttachError, EventEnv, InputEvent, Mode, PasteEvent, ResourceId, clear_attention_on_input,
    mint_input_operation_id, published_terminal, send_replay_frames, snap_scrolled_viewport,
};
use crate::attach::kept_typing::{Due, focused};
use phux_client_core::input_replay::{
    ReplayDisposition, ReplayReport, UserPasteDelivery, operation_id_hex, user_paste_delivery,
};

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    /// A key press headed for the pane snaps a scrolled viewport back to the
    /// live screen (tmux).
    pub(super) fn snap_focused_viewport(&mut self) -> bool {
        let target = self.input_target();
        snap_scrolled_viewport(self.ctx.engine_kernel, self.panes, target.as_ref())
    }

    /// The pane keyboard input reaches: the floating overlay while one is
    /// open, else the active window's focused leaf.
    pub(super) fn input_target(&self) -> Option<ResourceId> {
        crate::attach::floating::floating_pane(self.panes)
            .or_else(|| {
                self.ctx
                    .workspace
                    .active_group()
                    .and_then(|w| w.focus.as_ref())
            })
            .cloned()
    }

    /// Ghostty's paste protection: a paste the focused pane would take as
    /// typed input (see [`crate::attach::paste_safety`]) waits behind a
    /// confirmation overlay instead of reaching the pane.
    pub(super) fn hold_unsafe_paste(&mut self, paste: &PasteEvent) -> bool {
        let Some(pane) = self.input_target() else {
            return false;
        };
        if self.ctx.is_surface_leaf(&pane) {
            return false;
        }
        let bracketed = published_terminal(self.ctx.engine_kernel, &pane)
            .and_then(|terminal| terminal.mode(Mode::BRACKETED_PASTE).ok())
            .unwrap_or(false);
        if !crate::attach::paste_safety::needs_confirmation(&paste.data, bracketed) {
            return false;
        }
        let lines = crate::attach::paste_safety::line_count(&paste.data);
        self.ctx
            .overlays
            .push(Box::new(crate::render::overlay::ConfirmOverlay::paste(
                paste.clone(),
                lines,
                bracketed,
                self.ctx.theme,
            )));
        true
    }

    /// Give typing kept from a closing pane to the pane that has the keyboard
    /// now, or leave it out when the server took too long to answer.
    pub(super) async fn settle_kept_typing(&mut self) -> Result<bool, AttachError> {
        let ctx = &mut *self.ctx;
        let due = ctx
            .kept_typing
            .due(ctx.workspace, self.panes, ctx.expected_closes);
        match due {
            None => return Ok(false),
            Some(Due::Late) => {
                if let Some(pane) = focused(ctx.workspace) {
                    ctx.expected_closes.remove(pane);
                }
                ctx.kept_typing
                    .leave_out("no answer about closing the pane");
                return Ok(false);
            }
            Some(Due::HandOver) => {}
        }
        let mut changed = false;
        let mut is_asking = false;
        for event in self.ctx.kept_typing.take() {
            // This pane may need to ask before a paste where the last did not;
            // what follows the paste then goes to the question, as it does live.
            if is_asking {
                changed |= self.capture_into_overlay(&event).await?.layout_changed;
            } else if matches!(&event, InputEvent::Paste(paste) if self.hold_unsafe_paste(paste)) {
                is_asking = true;
                changed = true;
            } else {
                changed |= self.snap_focused_viewport();
                changed |= self.forward_to_focused_pane(event).await?;
            }
        }
        Ok(changed)
    }

    /// Forward key/paste input to the focused pane. Input
    /// before ATTACHED, or to an exited or unreachable pane, is dropped.
    /// The outer window's focus reports aren't forwarded: the driver's
    /// `report_focus` tells the panes, as it does for every focus move.
    pub(super) async fn forward_to_focused_pane(
        &mut self,
        ev: InputEvent,
    ) -> Result<bool, AttachError> {
        if matches!(ev, InputEvent::Focus(_)) {
            return Ok(false);
        }
        let Some(pane) = self.input_target() else {
            tracing::debug!("dropping input received before ATTACHED");
            return Ok(false);
        };
        if self.ctx.typing_held() {
            tracing::debug!(terminal = ?pane, "dropping input: another pane is opening");
            let _ = crate::attach::actions::write_bell(self.out);
            return Ok(false);
        }
        if self.ctx.expected_closes.contains(&pane) && self.ctx.kept_typing.keep(&ev) {
            return Ok(false);
        }
        // A retained pane's process exited; there is nothing to
        // type into, and the server would refuse it anyway. A held popup
        // failure closes on any key; Return alone closes a pane.
        if crate::attach::pane_state::pane_exited(self.panes, &pane) {
            if matches!(ev, InputEvent::Key(_)) && self.dismiss_floating().await? {
                return Ok(true);
            }
            if is_bare_return(&ev) {
                return self.close_exited(&pane).await;
            }
            tracing::debug!(terminal = ?pane, "dropping input: the pane's process exited");
            return Ok(false);
        }
        // A down satellite keeps its slot and its last
        // snapshot, and takes no new input until the link returns.
        if crate::attach::pane_state::pane_satellite_down(self.panes, &pane) {
            tracing::debug!(terminal = ?pane, "dropping input: satellite unreachable");
            return Ok(false);
        }
        // Typing into a pane answers its pending question; looking does not.
        let layout_changed = matches!(ev, InputEvent::Key(_) | InputEvent::Paste(_))
            && clear_attention_on_input(self.panes, &pane);
        let acknowledged = matches!(ev, InputEvent::Paste(_));
        // Synchronized input: keys and pastes also go to the tab's other
        // panes that can take them. Mouse and focus stay with the one pane.
        let shared = if matches!(ev, InputEvent::Key(_) | InputEvent::Paste(_)) {
            crate::attach::sync_input::others(self.ctx.workspace, &pane)
        } else {
            Vec::new()
        };
        for other in shared {
            let closed = crate::attach::pane_state::pane_exited(self.panes, &other)
                || crate::attach::pane_state::pane_satellite_down(self.panes, &other);
            if !closed {
                self.send_terminal_input(other, ev.clone(), acknowledged)
                    .await?;
            }
        }
        self.send_terminal_input(pane, ev, acknowledged).await?;
        Ok(layout_changed)
    }

    /// Keep later input behind an acknowledged operation for this Terminal.
    /// Outside that short ordering window, latency-sensitive atoms retain the
    /// ordinary fire-and-forget path.
    pub(super) async fn send_terminal_input(
        &mut self,
        pane: ResourceId,
        event: InputEvent,
        acknowledged: bool,
    ) -> Result<(), AttachError> {
        // A document or surface leaf takes no terminal input: typing there
        // is a no-op.
        if self.ctx.is_surface_leaf(&pane) {
            tracing::debug!(terminal = ?pane, "dropping input: a placeholder leaf");
            return Ok(());
        }
        // A Terminal with no stream to carry it yet (attach unconfirmed under
        // QUIC) would fail the send: drop the event, audibly, not fatally.
        if !self.conn.can_route_terminal(&pane) {
            tracing::debug!(terminal = ?pane, "dropping input: the pane has no stream yet");
            let _ = crate::attach::actions::write_bell(self.out);
            return Ok(());
        }
        let journal = self.ctx.input_replay;
        let must_order = journal.is_some_and(|journal| journal.borrow().must_order_after(&pane));
        let should_queue = if let InputEvent::Paste(paste) = &event {
            // Borrow the bytes before moving the event. A large clipboard,
            // satellite, or old peer keeps its single atomic raw frame, but
            // never overtakes unresolved acknowledged input.
            let can_acknowledge = pane.is_local()
                && journal.is_some_and(|journal| journal.borrow().active())
                && acknowledged;
            let fenced = journal.is_some_and(|journal| journal.borrow().delivery_fenced(&pane));
            match user_paste_delivery(&paste.data, can_acknowledge, must_order, fenced) {
                UserPasteDelivery::Acknowledged => true,
                UserPasteDelivery::Raw => false,
                UserPasteDelivery::Refused(message) => {
                    self.refuse_terminal_input(message);
                    return Ok(());
                }
            }
        } else {
            must_order
        };
        let Some(journal) = journal.filter(|_| should_queue) else {
            return self.conn.send(&event.into_frame(pane)).await;
        };
        let (reports, frames) = {
            let mut journal = journal.borrow_mut();
            if let Err(report) = journal.submit(mint_input_operation_id(), pane, vec![event]) {
                tracing::warn!(line = %report.notice_line(), "acknowledged input refused locally");
                return Ok(());
            }
            journal.next_frames(&mut *self.ctx.next_request_id)
        };
        journal.borrow_mut().defer_reports(reports);
        send_replay_frames(self.conn, journal, &frames).await
    }

    /// Surface a policy refusal without pretending a raw send was delivered.
    fn refuse_terminal_input(&mut self, message: &str) {
        if let Some(journal) = self.ctx.input_replay {
            journal.borrow_mut().defer_reports(vec![ReplayReport {
                disposition: ReplayDisposition::Refused,
                operation_id: operation_id_hex(&mint_input_operation_id()),
                message: message.to_owned(),
            }]);
        } else {
            self.ctx
                .overlays
                .push(Box::new(crate::render::overlay::ToastOverlay::passthrough(
                    "Paste not delivered",
                    vec![message.to_owned()],
                    self.ctx.theme,
                )));
        }
    }
}

/// Return pressed with no modifier held.
fn is_bare_return(ev: &InputEvent) -> bool {
    use phux_protocol::input::key::{KeyAction, PhysicalKey};
    matches!(ev, InputEvent::Key(key) if key.action == KeyAction::Press
        && key.key == PhysicalKey::Enter
        && key.mods.is_empty())
}
