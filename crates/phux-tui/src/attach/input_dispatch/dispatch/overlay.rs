//! Modal overlay capture, commits, and async picker queries.

use super::{
    AttachError, EventEnv, FrameKind, InputEvent, MouseAction, MouseButton, MouseEvent,
    OverlayOutcome, StageOutcome, copy_search, focused_pane_rect, published_terminal,
    scroll_focused_pane_viewport, snap_scrolled_viewport,
};

impl<W: crate::attach::RenderSink> EventEnv<'_, '_, W> {
    /// A non-passthrough overlay captures all input; the resolver is reset,
    /// so a chord typed into a prompt lands verbatim.
    pub(super) async fn capture_into_overlay(
        &mut self,
        ev: &InputEvent,
    ) -> Result<StageOutcome, AttachError> {
        if !self.ctx.overlays.is_active() || self.ctx.overlays.top_is_passthrough() {
            return Ok(StageOutcome::PASS);
        }
        let layout_changed = match ev {
            InputEvent::Key(key_event) => self.handle_overlay_key(key_event).await?,
            InputEvent::Mouse(mouse) => self.handle_overlay_mouse(mouse).await?,
            InputEvent::Paste(paste) => {
                self.ctx.resolver.reset();
                if let Ok(text) = std::str::from_utf8(&paste.data) {
                    self.ctx.overlays.handle_paste(text);
                }
                self.send_changed_path_query().await?;
                false
            }
            // Focus events are consumed without reaching the pane underneath.
            _ => false,
        };
        Ok(StageOutcome::consumed(layout_changed))
    }

    /// Feed one key event to the top overlay and run whatever it commits.
    pub(super) async fn handle_overlay_key(
        &mut self,
        key_event: &phux_protocol::input::key::KeyEvent,
    ) -> Result<bool, AttachError> {
        self.ctx.resolver.reset();
        let was_active = self.ctx.overlays.is_active();
        let was_copy = self.ctx.overlays.copy_selection().is_some();
        // An overlay may commit an action (e.g. the
        // rename prompt returning `rename-tab { name }`); run
        // it through the same path as a keybinding.
        let outcome = self.ctx.overlays.handle_key(key_event);
        self.release_abandoned_listing();
        let ran = self.apply_overlay_outcome(outcome).await?;
        self.send_changed_path_query().await?;
        self.release_abandoned_path();
        // On dismiss, repaint everything: the overlay scribbled
        // over pane cells and we need a coherent base for the
        // next RESOURCE_OUTPUT.
        let dismissed = was_active && !self.ctx.overlays.is_active();
        // Leaving copy mode from the keyboard returns to the live screen,
        // as tmux does; a mouse drag-copy keeps the history it was read in.
        let snapped = was_copy
            && self.ctx.overlays.copy_selection().is_none()
            && snap_scrolled_viewport(
                self.ctx.engine_kernel,
                self.panes,
                self.focused_resource.as_ref(),
            );
        Ok(ran || dismissed || snapped)
    }

    /// Escape on the `go-to-directory` placeholder cancels its listing:
    /// once no stacked overlay awaits the pending request, forget it, so the
    /// late reply is dropped as stale instead of opening a picker.
    pub(super) fn release_abandoned_listing(&mut self) {
        let pending = self
            .ctx
            .pending_directory
            .as_ref()
            .map(|pending| pending.request_id);
        if pending.is_some_and(|id| !self.ctx.overlays.awaits(id)) {
            *self.ctx.pending_directory = None;
        }
    }

    /// Query the serving/satellite host as the search field changes. Every
    /// edit gets a fresh request id, so delayed results cannot replace newer
    /// results or resurrect a dismissed picker.
    pub(super) async fn send_changed_path_query(&mut self) -> Result<(), AttachError> {
        let Some((root, query)) = self.ctx.overlays.path_search() else {
            return Ok(());
        };
        let (root, query) = (root.to_owned(), query.to_owned());
        let Some(pending) = self.ctx.pending_path.as_mut() else {
            return Ok(());
        };
        if pending.root == root && pending.query == query {
            return Ok(());
        }
        let request_id = *self.ctx.next_request_id;
        *self.ctx.next_request_id = request_id.wrapping_add(1);
        pending.request_id = request_id;
        pending.root.clone_from(&root);
        pending.query.clone_from(&query);
        self.conn
            .send(&FrameKind::PathQuery {
                request_id,
                root,
                recursive: !query.is_empty(),
                query,
                host: crate::attach::path_picker::host(pending),
            })
            .await
    }

    pub(super) fn release_abandoned_path(&mut self) {
        if self.ctx.overlays.path_search().is_none() {
            *self.ctx.pending_path = None;
        }
    }

    /// Feed one mouse event to the top overlay and run whatever it commits.
    pub(super) async fn handle_overlay_mouse(
        &mut self,
        mouse: &MouseEvent,
    ) -> Result<bool, AttachError> {
        // Copy mode tracks pane-local cells; modals keep viewport coords.
        let routed = if self.ctx.overlays.copy_selection().is_some() {
            let rect = focused_pane_rect(self.ctx, self.focused_resource.as_ref());
            let mut m = *mouse;
            m.x = (m.x - f64::from(rect.x)).max(0.0);
            m.y = (m.y - f64::from(rect.y)).max(0.0);
            m
        } else {
            *mouse
        };
        let was_active = self.ctx.overlays.is_active();
        let was_copy = self.ctx.overlays.copy_selection().is_some();
        let outcome = self.ctx.overlays.handle_mouse(&routed);
        // A click that selected nothing leaves copy mode with no copy: on an
        // exited pane, it closes the pane.
        let clicked = was_copy
            && matches!(outcome, OverlayOutcome::None)
            && self.ctx.overlays.copy_selection().is_none()
            && (mouse.action, mouse.button) == (MouseAction::Release, MouseButton::Left);
        let ran = self.apply_overlay_outcome(outcome).await?;
        if let Some(pane) = self.focused_resource.clone().filter(|_| clicked)
            && self.close_exited(&pane).await?
        {
            return Ok(true);
        }
        // Clicking a menu away must repaint the cells it covered.
        let dismissed = was_active && !self.ctx.overlays.is_active();
        Ok(ran || dismissed)
    }

    /// Report the focused pane's viewport position to copy-mode after
    /// anything that may have scrolled it.
    fn sync_copy_viewport_top(&mut self) {
        if let Some(fid) = self.focused_resource.as_ref()
            && let Some(top) = published_terminal(self.ctx.engine_kernel, fid)
                .and_then(crate::attach::copy::viewport_screen_top)
        {
            self.ctx.overlays.set_copy_viewport_top(top);
        }
    }

    /// Run one [`OverlayOutcome`] the overlay stack produced, returning
    /// `true` iff it changed layout state the caller must repaint.
    pub(super) async fn apply_overlay_outcome(
        &mut self,
        outcome: OverlayOutcome,
    ) -> Result<bool, AttachError> {
        match outcome {
            OverlayOutcome::RunAction(resolved) => {
                self.run_resolved_from(&resolved, phux_plugin::ActionSource::TuiPalette)
                    .await
            }
            OverlayOutcome::Copy(req) => {
                // Resolve against the focused pane and copy via
                // OSC 52; client-local.
                if let Some(fid) = self.focused_resource.as_ref()
                    && let Some(terminal) = published_terminal(self.ctx.engine_kernel, fid)
                {
                    let lines =
                        crate::attach::copy::copy_to_host_clipboard(self.out, terminal, req)?;
                    if lines > 0 {
                        let plural = if lines == 1 { "" } else { "s" };
                        *self.ctx.rename_notice = Some(format!("copied {lines} line{plural}"));
                    }
                }
                // Repaint: the selection highlight comes off the pane's cells.
                Ok(true)
            }
            OverlayOutcome::ScrollViewport(delta) => {
                let scrolled = scroll_focused_pane_viewport(
                    self.ctx.engine_kernel,
                    self.panes,
                    self.focused_resource.as_ref(),
                    delta,
                );
                self.sync_copy_viewport_top();
                Ok(scrolled)
            }
            // The settings page wrote the file. The driver owns
            // the settings this batch is still borrowing, so hand the
            // reload up exactly as the `reload-config` action does.
            OverlayOutcome::ReloadConfig => {
                *self.ctx.reload_request = true;
                Ok(false)
            }
            OverlayOutcome::Search(req) => {
                let result = copy_search(
                    self.ctx.engine_kernel,
                    self.panes,
                    self.focused_resource.as_ref(),
                    &req,
                );
                self.ctx.overlays.apply_copy_search(result);
                self.sync_copy_viewport_top();
                // The cursor, selection, or viewport moved: repaint.
                Ok(true)
            }
            OverlayOutcome::Motion(req) => {
                if let Some(fid) = self.focused_resource.as_ref()
                    && let Some(terminal) = published_terminal(self.ctx.engine_kernel, fid)
                {
                    let rows: Vec<Vec<u32>> = (0..req.pane_rows)
                        .map(|row| {
                            crate::attach::copy::viewport_row_cells(terminal, row, req.pane_cols)
                        })
                        .collect();
                    self.ctx.overlays.apply_copy_motion(req.motion, &rows);
                }
                Ok(true)
            }
            OverlayOutcome::Paste(paste) => {
                self.forward_to_focused_pane(InputEvent::Paste(paste)).await
            }
            OverlayOutcome::SetClipboard(text) => {
                crate::attach::copy::write_host_clipboard(self.out, &text.0)?;
                Ok(false)
            }
            // Overlay consumed the event but nothing else to do.
            OverlayOutcome::None => Ok(false),
        }
    }
}
