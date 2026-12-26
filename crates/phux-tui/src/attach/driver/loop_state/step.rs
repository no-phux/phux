//! One loop iteration: settle the view, then park on the wake-up sources.

use super::{
    AtomicBool, AttachError, Connection, Ordering, RepaintLevel, SYNC_OUTPUT_WATCHDOG,
    SidebarReservation, Signal, StatusBarPainter, Step, desired_mouse_capture, mark_focused_seen,
    peer_gone, sync_hover_tracking, sync_mouse_capture, update_which_key_deadline,
};
use crate::attach::driver::terminal::{
    outer_title, program_cursor_color, sync_outer_cursor_color, sync_outer_title,
    terminal_reset_on_signal,
};

mod kitty_heal;
mod off_loop;
use off_loop::{OffLoop, next_off_loop};

impl super::SessionLoop {
    // ---- one loop iteration -------------------------------------------

    /// Settle the per-iteration view state, then park on every wake-up
    /// source until one of them fires.
    pub(in super::super) async fn step<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        needs_resync: Option<&AtomicBool>,
    ) -> Result<Step, AttachError> {
        let sidebar = self.sidebar();
        self.settle_iteration(out, sidebar, needs_resync)?;
        self.settle_find(out, sidebar);
        let picked = self.pick_ask.settle(
            &mut self.overlays,
            &self.mirror.panes,
            self.mirror.focused_resource.as_ref(),
            &self.settings.theme,
        );
        if self.start_lua(conn) | picked {
            if self.overlays.is_active() {
                self.paint_overlay(out, sidebar);
            } else {
                self.repaint_view(out, sidebar, RepaintLevel::Full);
            }
        }
        self.send_open_url_answers(conn).await?;
        self.send_clipboard_refusals(conn).await?;
        self.raise_agent_question(out, sidebar);
        if self.raise_lua_question() {
            self.paint_overlay(out, sidebar);
        }
        self.retry_lua_focus();
        let mut stepped = self.select_next_event(conn, out, sidebar).await;
        if matches!(stepped, Ok(Step::Continue)) && self.kept_typing_is_due() {
            let sidebar = self.sidebar();
            stepped = self.dispatch_batch(conn, out, sidebar, Vec::new()).await;
        }
        // Whatever woke the loop may have completed a held switch's view.
        self.release_paint_hold_if_ready(out, self.sidebar());
        match stepped {
            // A write into a server that already hung up defers to the read
            // side (as `send_unless_peer_gone` does): the next `recv` drains
            // what it sent, then reports the EOF.
            Err(err) if peer_gone(&err) && conn.write_hit_closed_peer() => {
                tracing::debug!(
                    ?err,
                    "write found the server gone; the read side names the ending"
                );
                Ok(Step::Continue)
            }
            stepped => stepped,
        }
    }

    /// Bring the outer terminal's modes, the attention ladder, and any
    /// dropped-backlog resync up to date before the loop parks.
    pub(super) fn settle_iteration<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        needs_resync: Option<&AtomicBool>,
    ) -> Result<(), AttachError> {
        // Capture follows focus. Closed panes are pruned so a
        // recycled ResourceId can never inherit a stale opt-out.
        if !self.mouse_optout.is_empty() {
            self.mouse_optout
                .retain(|id| self.mirror.panes.contains_key(id));
        }
        self.settle_focus_seen(out, sidebar);
        // Dimming follows focus the same way; an open overlay repaints the
        // panes from their forgotten fronts on its own next paint.
        let focused = self.mirror.focused_resource.as_ref();
        if crate::attach::sync_dim(&mut self.mirror.panes, focused) && !self.overlays.is_active() {
            self.repaint_view(out, sidebar, RepaintLevel::Panes);
        }
        // The standing `[sync]` mark follows the tab in view.
        if crate::attach::sync_input::settle(&self.mirror.workspace) && !self.overlays.is_active() {
            self.repaint_view(out, sidebar, RepaintLevel::Chrome);
        }
        // Re-derive outer mouse tracking from the focused pane's opt-out every
        // iteration; a no-op when nothing changed.
        let want_capture = desired_mouse_capture(
            self.settings.mouse_capture,
            self.mirror.focused_resource.as_ref(),
            &self.mouse_optout,
        );
        sync_mouse_capture(out, want_capture).map_err(AttachError::Io)?;
        // Both menus and visible any-motion applications need unpressed motion.
        let hover = self.overlays.wants_pointer_hover() || self.application_wants_hover(sidebar);
        sync_hover_tracking(out, hover).map_err(AttachError::Io)?;
        // The host's window title names the session and the tab in view.
        let ws = &self.mirror.workspace;
        let window = ws.groups.get(ws.active).map_or_else(String::new, |w| {
            crate::attach::pane_state::display_window_name(
                &w.name,
                w.state.focus.as_ref(),
                &self.mirror.panes,
                &self.mirror.agent_meta.records,
            )
        });
        let title = outer_title(
            &self.settings.outer_title,
            &self.mirror.session_name,
            &window,
        );
        sync_outer_title(out, &title).map_err(AttachError::Io)?;
        // The host's cursor wears the focused pane's program-set colour.
        let cursor_color = self
            .mirror
            .focused_resource
            .as_ref()
            .and_then(|id| {
                crate::attach::pane_state::published_terminal(&self.mirror.engine_kernel, id)
            })
            .and_then(program_cursor_color);
        sync_outer_cursor_color(out, cursor_color).map_err(AttachError::Io)?;
        self.repaint_after_resync(out, sidebar, needs_resync);
        crate::attach::render_prof::tick();
        Ok(())
    }

    /// Hidden tabs and zoomed-away panes must not keep host hover capture on.
    pub(super) fn application_wants_hover(&self, sidebar: Option<SidebarReservation>) -> bool {
        let visible = super::view_rects(
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            self.content(sidebar),
            self.viewport_dims,
        );
        visible
            .keys()
            .chain(crate::attach::floating::floating_pane(&self.mirror.panes))
            .filter(|id| !self.mouse_optout.contains(*id))
            .filter(|id| !crate::attach::pane_state::pane_exited(&self.mirror.panes, id))
            .any(|id| {
                crate::attach::pane_state::published_terminal(&self.mirror.engine_kernel, id)
                    .is_some_and(|terminal| {
                        terminal
                            .mode(libghostty_vt::mode::Mode::ANY_MOUSE)
                            .unwrap_or(false)
                    })
            })
    }

    /// Mark the focused pane seen (demoting its attention-ladder row) and
    /// repaint chrome in place when that changed a row. Checked every
    /// iteration so every way focus moves is covered.
    pub(super) fn settle_focus_seen<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        if !mark_focused_seen(
            &mut self.mirror.panes,
            &mut self.review,
            self.mirror.focused_resource.as_ref(),
        ) {
            return;
        }
        if self.refresh_chrome() {
            self.repaint_view(out, sidebar, RepaintLevel::Chrome);
        }
    }

    /// The stdout writer dropped a stale backlog: repaint from scratch.
    pub(super) fn repaint_after_resync<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        needs_resync: Option<&AtomicBool>,
    ) {
        if !needs_resync.is_some_and(|flag| flag.swap(false, Ordering::AcqRel)) {
            return;
        }
        // The writer dropped bytes the renderers believe landed,
        // so no front buffer describes the screen any more.
        crate::attach::pane_state::invalidate_all_fronts(&mut self.mirror.panes);
        if self.overlays.is_active() {
            self.paint_overlay(out, sidebar);
        } else {
            self.repaint_view(out, sidebar, RepaintLevel::Full);
        }
    }

    /// Arm this iteration's timers and park on every wake-up source. Stdin is
    /// polled before inbound frames; both arms are bounded, so neither starves.
    pub(super) async fn select_next_event<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) -> Result<Step, AttachError> {
        self.arm_esc_flush();
        let flush_sleep = sleep_until_or_pending(self.esc_deadline);
        self.arm_which_key();
        let which_key_sleep = sleep_until_or_pending(self.which_key_deadline);
        let status_tick = sleep_until_or_pending(self.arm_status_tick());
        // The pacer's settle deadline, armed only while a paint is owed, or
        // a held switch's deadline: the release after this step paints it.
        let paint_sleep = sleep_until_or_pending(
            [self.pacer.deadline(), self.paint_hold_deadline()]
                .into_iter()
                .flatten()
                .min(),
        );
        let sync_output_sleep = sleep_until_or_pending(self.sync_output_deadline());
        // Down satellite panes probe the host inventory on a fixed cadence;
        // a kernel deadline (a stalled cut, an overdue recut) shares the arm.
        self.arm_satellite_probe(tokio::time::Instant::now());
        let probe = sleep_until_or_pending(self.next_probe());
        let origin_fade = sleep_until_or_pending(self.next_input_origin_wake());
        let plugin_at = self.plugin_deadline();
        // A coalesced agent notification, or a kitty image heal, comes due.
        let housekeeping = sleep_until_or_pending(self.housekeeping_deadline());
        tokio::select! {
            biased;

            // First, so frames that are always ready cannot starve it.
            () = status_tick => {
                self.status_tick_at = None;
                self.on_status_tick(out, sidebar);
                Ok(Step::Continue)
            }

            n = self.stdin.read(&mut self.stdin_buf) => self.on_stdin_timed(conn, out, sidebar, n).await,

            // An anchored invocation deadline cannot be starved by output.
            done = next_off_loop(&self.jobs, &self.lua.owner, self.peer_reader.as_mut(), self.agent_link.as_deref(), plugin_at, &mut self.hosts_rx) => {
                self.on_off_loop(conn, out, sidebar, done).await
            }

            // Inbound frames, drained in a bounded batch so a burst paints once.
            frame = conn.recv() => {
                phux_perf::echo_hop::record("client_recv");
                let started = std::time::Instant::now();
                let result = self.on_server_frame(conn, out, sidebar, frame).await;
                phux_client::perf::FRAMES_WALL.record_elapsed(started);
                result
            },

            // The pacer window expired: settle every withheld pane in one frame
            // (a no-op while a switch holds; its release paints them all).
            () = paint_sleep => {
                self.settle_withheld_panes(out, sidebar);
                Ok(Step::Continue)
            }

            // An application that never sent `?2026l`: expose the mirror once.
            () = sync_output_sleep => {
                self.on_sync_output_timeout(out, sidebar);
                Ok(Step::Continue)
            }

            // Bare-ESC idle timeout.
            () = flush_sleep => self.on_esc_flush(conn, out, sidebar).await,

            // Which-key idle timeout. The pending prefix stays live, so the
            // next chord executes as if the popup never appeared.
            () = which_key_sleep => {
                self.on_which_key_timeout(out, sidebar);
                Ok(Step::Continue)
            }

            // SIGWINCH.
            _ = self.sigwinch.recv() => self.on_sigwinch(conn, out).await,

            // Check the kernel's deadlines; ask which grey satellite panes can
            // be reattached.
            () = probe => self.on_probe_due(conn).await,

            // Dim, then clear, a transient input-origin badge.
            () = origin_fade => {
                self.on_input_origin_phase(out, sidebar);
                Ok(Step::Continue)
            }

            // Post the agent notifications that waited out the coalesce
            // window; re-send kitty images the outer terminal may have lost.
            () = housekeeping => {
                self.on_housekeeping_due(out, sidebar);
                Ok(Step::Continue)
            }

            // SIGINT (130), SIGTERM (143), then SIGHUP (129). One arm, in
            // that order, so a biased select still prefers an earlier signal.
            code = recv_shutdown_signal(&mut self.sigint, &mut self.sigterm, &mut self.sighup) => {
                self.shutdown_on_signal(code).await
            }
        }
    }

    /// Stdin readiness, with its echo-hop mark and input wall time.
    async fn on_stdin_timed<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        n: std::io::Result<usize>,
    ) -> Result<Step, AttachError> {
        if n.as_ref().is_ok_and(|read| *read > 0) {
            phux_perf::echo_hop::record("stdin");
        }
        let started = std::time::Instant::now();
        let result = self.on_stdin(conn, out, sidebar, n).await;
        phux_client::perf::INPUT_WALL.record_elapsed(started);
        result
    }

    /// Off-loop work finished: hand it to its own handler.
    async fn on_off_loop<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        done: OffLoop,
    ) -> Result<Step, AttachError> {
        match done {
            OffLoop::Job(done) => self.on_job_done(conn, out, sidebar, done).await,
            OffLoop::PeerReads(done) => self.on_peer_reads_done(conn, out, sidebar, done).await,
            OffLoop::Agent(due) => self.on_agent_due(conn, out, sidebar, due).await,
            OffLoop::Lua => self.on_lua(conn, out, sidebar).await,
            OffLoop::Plugin => {
                self.plugin_sessions.poll_at = None;
                self.dispatch_batch(conn, out, sidebar, Vec::new()).await
            }
            OffLoop::Hosts(hosts) => {
                self.on_hosts(out, sidebar, hosts);
                Ok(Step::Continue)
            }
        }
    }

    /// SIGWINCH: resize the view, then keep looping.
    async fn on_sigwinch<W: crate::attach::RenderSink>(
        &mut self,
        conn: &mut Connection,
        out: &mut W,
    ) -> Result<Step, AttachError> {
        self.on_resize(conn, out).await?;
        Ok(Step::Continue)
    }

    /// (Dis)arm which-key from the resolver's current pending state.
    fn arm_which_key(&mut self) {
        update_which_key_deadline(
            &mut self.which_key_deadline,
            self.settings.resolver.pending_at_prefix(),
            self.settings.which_key.enabled,
            self.overlays.is_active(),
            tokio::time::Instant::now(),
            self.settings.which_key.delay,
        );
    }

    /// The status-bar repaint cadence, kept across iterations: a pane that
    /// outputs faster than it would otherwise put the tick off forever. `None`
    /// for a bar with no polling widget.
    fn arm_status_tick(&mut self) -> Option<tokio::time::Instant> {
        let interval = self
            .settings
            .status_bar
            .as_ref()
            .and_then(StatusBarPainter::min_poll_interval)?;
        Some(
            *self
                .status_tick_at
                .get_or_insert_with(|| tokio::time::Instant::now() + interval),
        )
    }

    /// The sooner of the satellite probe and the kernel's next deadline: a
    /// bootstrap cut in flight or an awaited recut, checked even when frames
    /// stop arriving.
    fn next_probe(&self) -> Option<tokio::time::Instant> {
        let kernel = self
            .mirror
            .engine_kernel
            .next_deadline_in_ms()
            .map(|ms| tokio::time::Instant::now() + std::time::Duration::from_millis(ms));
        [self.satellite_probe_at, kernel]
            .into_iter()
            .flatten()
            .min()
    }

    /// A stalled Terminal or agent cut asks for a fresh bootstrap, then a due
    /// satellite probe runs. A stalled document never costs a rebootstrap.
    async fn on_probe_due(&mut self, conn: &mut Connection) -> Result<Step, AttachError> {
        let mirror = &mut self.mirror;
        mirror
            .engine_kernel
            .expire_bootstrap_staging_now(&mut mirror.kernel_effects);
        if crate::attach::server_frame::emitted_resync_required(&mirror.kernel_effects) {
            self.request_rebootstrap(conn).await?;
        }
        if self
            .satellite_probe_at
            .is_some_and(|at| at <= tokio::time::Instant::now())
        {
            return self.probe_satellites(conn).await;
        }
        Ok(Step::Continue)
    }

    /// Ask which grey satellite panes can be reattached, then keep looping.
    async fn probe_satellites(&mut self, conn: &mut Connection) -> Result<Step, AttachError> {
        self.satellite_probe_at = None;
        self.request_host_inventory(conn).await?;
        Ok(Step::Continue)
    }

    /// When the oldest unfinished `?2026` block exposes its pane's mirror.
    fn sync_output_deadline(&self) -> Option<tokio::time::Instant> {
        self.mirror
            .panes
            .values()
            .filter_map(|slot| slot.sync_output_since)
            .map(|since| since + SYNC_OUTPUT_WATCHDOG)
            .min()
    }

    /// Arm the bare-ESC timer only while silence would settle what was typed,
    /// anchored to the first iteration that saw it.
    pub(super) fn arm_esc_flush(&mut self) {
        if let Some(wait) = self.parser.flush_after() {
            self.esc_deadline
                .get_or_insert_with(|| tokio::time::Instant::now() + wait);
        } else {
            self.esc_deadline = None;
        }
    }
}

/// The first of SIGINT, SIGTERM, or SIGHUP, as a shell-conventional code.
async fn recv_shutdown_signal(
    sigint: &mut Signal,
    sigterm: &mut Signal,
    sighup: &mut Signal,
) -> i32 {
    tokio::select! {
        biased;

        // Restore the terminal explicitly (Drop wouldn't fire on `exit(130)`).
        // `phux-roz`: this fires when the user hits Ctrl-C in the outer shell
        // after `phux attach` has entered the alt screen.
        _ = sigint.recv() => 130,

        // `kill <pid>` from a sibling tool, supervisor, or the user's
        // tmux/screen wrapping us.
        _ = sigterm.recv() => 143,

        _ = sighup.recv() => 129,
    }
}

/// A `sleep_until` future for an armed deadline, or a never-resolving one.
async fn sleep_until_or_pending(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending::<()>().await,
    }
}

/// Restore the terminal explicitly (Drop wouldn't fire on `exit()`), then
/// exit with the shell-conventional code for the signal.
#[allow(clippy::exit, reason = "signal-driven graceful exit; Drop won't run")]
pub(super) fn exit_on_signal(code: i32) -> ! {
    terminal_reset_on_signal();
    std::process::exit(code);
}
