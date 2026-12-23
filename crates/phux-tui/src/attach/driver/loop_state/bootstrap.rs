//! First paint, subscriptions, and the acknowledged-input journal.

use super::{
    AttachClaim, AttachEnd, AttachError, AttachMoment, AttachTarget, Connection, FrameKind,
    FrameStep, LoopExit, Notice, RepaintAccumulator, RepaintLevel, SidebarReservation, Sizing,
    ToastOverlay, WithheldWindows, apply_initial_notice, attach_participants, detached_loop_exit,
    emit_bootstrap_workspace_reflow, finish_onboarding_claim, send_attach, send_unless_peer_gone,
    undelivered_notices,
};
use crate::attach::driver::keyboard::ASK_KITTY;

async fn bind_bootstrap_participants(
    conn: &mut Connection,
    attached: &FrameKind,
) -> Result<(), AttachError> {
    if conn.multistream_enabled()
        && let FrameKind::Attached { snapshot, .. } = attached
    {
        for terminal_id in attach_participants(snapshot) {
            conn.bind_terminal(&terminal_id).await?;
        }
    }
    Ok(())
}

impl super::SessionLoop {
    // ---- bootstrap ----------------------------------------------------

    /// Replay the `ATTACHED` frame through `handle_server_frame` and set up
    /// the first paint. `Some(exit)` ⇒ the replayed frame ended the attach.
    pub(in super::super) async fn bootstrap<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        initial_attached: FrameKind,
        initial_notice: Option<Notice>,
    ) -> Result<Option<LoopExit>, AttachError> {
        self.recover_retired_couriers(conn);
        bind_bootstrap_participants(conn, &initial_attached).await?;
        let moment = self
            .onboarding_claim
            .as_ref()
            .map_or(AttachMoment::None, AttachClaim::moment);
        // The sidebar reservation for this bootstrap frame (recomputed
        // per-iteration in the loop below to track `toggle-sidebar`).
        let sidebar = self.sidebar();
        // Single replayed frame — no burst to coalesce, paint it.
        let outcome = self.handle_frame(out, initial_attached, sidebar, false)?;
        if outcome.exit {
            let end = outcome
                .exit_reason
                .unwrap_or(AttachEnd::Detached { reason: None });
            return Ok(Some(detached_loop_exit(end, false, "")));
        }
        // Asked once for each session, since each has a decoder of its own.
        out.write_all(ASK_KITTY).map_err(AttachError::Io)?;
        crate::attach::terminal_probe::note_asked();
        // Defer outbound writes to the recv-arm drain: a last-pane
        // RESOURCE_CLOSED may already be queued and must fold first.
        self.bootstrap_outbound = Some(outcome.subscribe_layout);
        self.vcs.apply_snapshot(outcome.pane_cwds);
        if let Some((list, focused)) = outcome.sessions {
            self.peers.sessions = list;
            self.peers.focused_session = Some(focused);
        }
        self.adopt_carried_local_agents();
        self.fold_inventory(outcome.inventory);
        self.resolve_cross_session_pick();
        // The peer sweep is deferred to the first drain (`sweep_pending`) so
        // the first paint never queues behind peer traffic.
        if outcome.own_client_id.is_some() {
            self.own_client_id = outcome.own_client_id;
        }
        // Seed the tab strip and sidebar from the bootstrap layout; peer zones
        // start empty and fill as sweep replies land.
        self.refresh_chrome();
        // Only a reconnect carries a notice, and it follows a server restart.
        if initial_notice.is_some() {
            crate::attach::restore_hint::look_again();
        }
        self.seed_initial_notice(initial_notice, moment);
        // No bootstrap stream will arrive to paint an empty session.
        if self.mirror.workspace.groups.is_empty() {
            self.repaint_view(out, sidebar, RepaintLevel::Full);
        }
        self.show_intro(out, sidebar, moment);
        Ok(None)
    }

    /// Size every workspace pane to its current chrome-inset layout. Used
    /// once the attach knows its arrangement, after a late stream binding,
    /// and on every outer resize. Windows that are not shown are sized too,
    /// so that selecting one is a paint and never a resize.
    pub(super) async fn size_workspace_panes(
        &mut self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
    ) -> Result<(), AttachError> {
        if self.sizing_awaits_first_read() {
            return Ok(());
        }
        let withheld = self.size_windows(conn, sidebar, None).await?;
        if !withheld.is_empty() && self.sizing_withheld.is_empty() {
            tracing::warn!(
                cols = self.viewport_dims.0,
                rows = self.viewport_dims.1,
                "viewport too small for the layout; pane sizes are kept until it fits",
            );
        }
        self.sizing_withheld = withheld;
        self.size_floating_pane(conn, sidebar).await
    }

    /// Size in full each window an earlier pass withheld, and only those:
    /// the others hold the sizes they were sent. Whether the shown window
    /// was one of them, so that its caller has no diff left to send.
    pub(super) async fn settle_withheld_windows(
        &mut self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
    ) -> Result<bool, AttachError> {
        if self.sizing_withheld.is_empty() {
            return Ok(false);
        }
        let owed = std::mem::take(&mut self.sizing_withheld);
        let shown_owed = self.shown_window().is_some_and(|id| owed.contains(&id));
        self.sizing_withheld = self.size_windows(conn, sidebar, Some(&owed)).await?;
        Ok(shown_owed)
    }

    /// Size the windows `only` names, or all of them, and return those the
    /// viewport cannot hold.
    async fn size_windows(
        &self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
        only: Option<&[[u8; 16]]>,
    ) -> Result<WithheldWindows, AttachError> {
        emit_bootstrap_workspace_reflow(
            conn,
            self.mirror.surface_leaves(),
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            self.content(sidebar),
            self.resize_cell_px,
            only,
        )
        .await
    }

    /// The identity of the window on screen.
    fn shown_window(&self) -> Option<[u8; 16]> {
        let workspace = &self.mirror.workspace;
        workspace
            .groups
            .get(workspace.active)
            .map(|window| window.id)
    }

    /// Record a pass over the shown window only: one withheld is owed again
    /// for that window, and says nothing of the windows it did not tile.
    pub(super) fn note_view_sizing(&mut self, sizing: Sizing) {
        if sizing != Sizing::Withheld {
            return;
        }
        if let Some(shown) = self.shown_window()
            && !self.sizing_withheld.contains(&shown)
        {
            self.sizing_withheld.push(shown);
        }
    }

    /// Whether this attach's first arrangement read is still to come. That
    /// read sizes every pane when it settles, whatever it finds.
    const fn initial_arrangement_read_pending(&self) -> bool {
        self.arrangement.is_some() && self.arrangement_read_owed && !self.layout_read_complete
    }

    /// Whether no pane may be sized yet. Until the attach's first read
    /// settles, the workspace is the one-pane fallback `ATTACHED` carried,
    /// and its tiles are not the session's: a SIGWINCH, key or frame that
    /// gets in first must not send them. The read's settle sizes every pane
    /// from the dimensions current then.
    pub(super) const fn sizing_awaits_first_read(&self) -> bool {
        self.bootstrap_outbound.is_some() || self.initial_arrangement_read_pending()
    }

    /// Size the floating overlay's PTY to its box interior, which
    /// follows the content rect rather than any layout tile.
    pub(super) async fn size_floating_pane(
        &self,
        conn: &mut Connection,
        sidebar: Option<SidebarReservation>,
    ) -> Result<(), AttachError> {
        let Some(id) = crate::attach::floating::floating_pane(&self.mirror.panes) else {
            return Ok(());
        };
        let inner = crate::attach::floating::floating_box(self.content(sidebar)).inner;
        if crate::attach::reflow::below_leaf_floor(inner) || !conn.can_route_terminal(id) {
            return Ok(());
        }
        send_unless_peer_gone(
            conn,
            &FrameKind::ResizeTerminal {
                terminal_id: id.clone(),
                cols: inner.w,
                rows: inner.h,
                cell_px: self.resize_cell_px,
            },
        )
        .await
    }

    /// Open every subscription this attach lives on: agent events, the
    /// config-reload doorbell, the arrangement link, and each bootstrap
    /// pane's `phux.agent/v1` record.
    pub(super) async fn subscribe_bootstrap(
        &mut self,
        conn: &mut Connection,
        subscribe_layout: bool,
    ) -> Result<(), AttachError> {
        // Server-scoped (`terminal: None`) so we see control events for every
        // pane, not just one.
        conn.send(&FrameKind::SubscribeEvents {
            terminal: None,
            after_seq: None,
        })
        .await?;
        self.peers.subscribe_global_session_keys(conn).await?;
        if subscribe_layout && let Some(session) = self.peers.focused_session {
            self.layout_read_complete = false;
            self.open_arrangement_link(session);
        }
        // Read + watch every bootstrap pane's agent record.
        self.sync_agent_meta(conn).await?;
        self.adopt_input_replay(conn).await
    }

    /// Open the attach-lifetime subscriptions, from the recv-arm drain (see
    /// `bootstrap_outbound`), and size the panes if no arrangement read will.
    pub(in super::super) async fn emit_deferred_bootstrap_outbound(
        &mut self,
        conn: &mut Connection,
    ) -> Result<(), AttachError> {
        let Some(subscribe_layout) = self.bootstrap_outbound.take() else {
            return Ok(());
        };
        let sidebar = self.sidebar();
        self.subscribe_bootstrap(conn, subscribe_layout).await?;
        // `ATTACHED` carried a one-pane fallback, not the arrangement. Sizing
        // from it would give the focused pane the whole content area and
        // then, when the read lands, its tile: two reflows of its program on
        // every attach, and the wrong size left behind if this client dies
        // in between. The read is settled in this same drain and sizes every
        // pane once, whether it finds a layout, finds none, or fails. Only
        // an attach with no read to wait for has the fallback as its layout.
        if !self.initial_arrangement_read_pending() {
            self.size_workspace_panes(conn, sidebar).await?;
        }
        self.offer_agent(conn).await?;
        // First attach of this process or after a reconnect: offer what a
        // restart ended.
        if let Some(job) = crate::attach::restore_hint::job(self.control_dial.as_deref()) {
            let _ = self.jobs.start(job);
        }
        // Initial ATTACHED bypasses fold_frame_outcome. Its declared agents
        // still need explicit streams, but only after the first close drain.
        let agents = self
            .mirror
            .engine_kernel
            .agent_sessions()
            .filter(|agent| {
                agent
                    .parent
                    .is_some_and(|parent| self.mirror.engine_kernel.active_attach_contains(parent))
            })
            .map(|agent| agent.terminal_id.clone())
            .collect::<Vec<_>>();
        self.attach_discovered_panes(conn, &agents).await
    }

    /// Install the ADR-0053 replay journal the CLI's reconnect loop owns.
    pub(in super::super) fn set_input_replay(
        &mut self,
        journal: Option<
            std::rc::Rc<std::cell::RefCell<crate::attach::input_replay::InputReplayJournal>>,
        >,
    ) {
        self.input_replay = journal;
    }

    /// Adopt this connection into the acknowledged-input journal.
    /// Survivors are resent under their original operation ids; anything that
    /// cannot be replayed resolves as a status-bar notice.
    pub(super) async fn adopt_input_replay(
        &mut self,
        conn: &mut Connection,
    ) -> Result<(), AttachError> {
        let Some(journal) = self.input_replay.clone() else {
            return Ok(());
        };
        let mut reports = journal
            .borrow_mut()
            .begin_connection(conn.server_id(), true);
        let (more, replay_frames) = journal.borrow_mut().next_frames(&mut self.next_request_id);
        reports.extend(more);
        self.show_notices(undelivered_notices(reports));
        crate::attach::input_dispatch::send_replay_frames(conn, journal.as_ref(), &replay_frames)
            .await
    }

    /// The reply to one of the journal's `APPLY_INPUT` attempts;
    /// non-delivery raises a notice and the next queued operation is sent.
    pub(super) async fn resolve_input_replay(
        &mut self,
        conn: &mut Connection,
        request_id: u32,
        result: &phux_protocol::wire::frame::CommandResult,
        repaint: &mut RepaintAccumulator,
    ) -> Result<(), AttachError> {
        let Some(journal) = self.input_replay.clone() else {
            return Ok(());
        };
        let mut reports: Vec<_> = journal
            .borrow_mut()
            .resolve(request_id, result)
            .into_iter()
            .collect();
        let (more, next_frames) = journal.borrow_mut().next_frames(&mut self.next_request_id);
        reports.extend(more);
        self.plugin_sessions.observe_reports(&reports);
        if self.show_notices(undelivered_notices(reports)) {
            repaint.raise_chrome();
        }
        crate::attach::input_dispatch::send_replay_frames(conn, journal.as_ref(), &next_frames)
            .await
    }

    /// Seed the post-reconnect (or return-onboarding) notice now that the bar
    /// painter exists; the first bar paint shows it and the tick expires it.
    pub(super) fn seed_initial_notice(
        &mut self,
        initial_notice: Option<Notice>,
        moment: AttachMoment,
    ) {
        let return_notice_available = initial_notice.is_none() && moment == AttachMoment::Return;
        let initial_notice = initial_notice.or_else(|| {
            return_notice_available.then(|| Notice::info(crate::attach::onboarding::RETURN_NOTICE))
        });
        let notice_accepted =
            apply_initial_notice(self.settings.status_bar.as_mut(), initial_notice);
        if moment == AttachMoment::Return && (!return_notice_available || !notice_accepted) {
            self.onboarding_claim.take();
        }
    }

    /// The introduction toast: passthrough, so the first key dismisses it and
    /// still reaches the resolver/pane.
    pub(super) fn show_intro<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        moment: AttachMoment,
    ) {
        if moment != AttachMoment::Intro {
            return;
        }
        self.overlays.push(Box::new(ToastOverlay::passthrough(
            crate::attach::onboarding::ONBOARDING_TITLE,
            crate::attach::onboarding::hint_lines(
                Some(&self.settings.keybindings),
                self.sidebar_enabled,
            ),
            &self.settings.theme,
        )));
        // The intro commits when its paint reaches the sink, not when a
        // return notice is published, so it skips `finish_paint`.
        self.paint_overlay_layer(out, sidebar);
        let paint_accepted = out.flush().is_ok();
        finish_onboarding_claim(self.onboarding_claim.take(), paint_accepted);
    }

    /// The engine rejected a generation: re-ATTACH in-connection while the
    /// frozen replica stays visible.
    pub(super) async fn request_rebootstrap(
        &mut self,
        conn: &mut Connection,
    ) -> Result<FrameStep, AttachError> {
        let session_id = self.peers.focused_session.ok_or_else(|| {
            AttachError::Protocol(
                "engine requested rebootstrap before ATTACHED identified the session".to_owned(),
            )
        })?;
        conn.unbind_all_terminals();
        self.pending_stream_binds.clear();
        let attach_id = send_attach(conn, AttachTarget::ById(session_id)).await?;
        tracing::warn!(
            attach_id,
            session = %self.mirror.session_name,
            "engine generation rejected; requested replacement bootstrap"
        );
        Ok(FrameStep::Rebootstrap)
    }

    pub(in crate::attach::driver) fn set_control_dial(&mut self, dial: crate::attach::Dial) {
        self.mirror.geometry.clear();
        self.drag = None;
        self.control_dial = Some(Box::new(dial));
    }

    /// Run background jobs on `jobs` instead of this loop's own facility.
    pub(in crate::attach::driver) fn set_jobs(&mut self, jobs: super::Jobs) {
        self.jobs = jobs;
    }
}
