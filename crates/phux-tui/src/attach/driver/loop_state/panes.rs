//! Satellite pane adoption and the orphan kills that follow a refused attach.

use super::{
    AttachError, Command, Connection, FrameKind, FrameOutcome, HashMap, HashSet, HostAnswers,
    ParkedAdopt, PendingSplit, PendingWindow, ResourceId, SATELLITE_PROBE_INTERVAL, SatelliteHost,
    send_unless_peer_gone,
};
use crate::attach::pane_state::{pane_exited, pane_satellite_down};

/// The satellite panes a frame's parked windows and splits were spawned as;
/// each proves its satellite answered a relayed spawn.
pub(in super::super) fn spawned_satellite_panes(parked: &[ParkedAdopt]) -> Vec<ResourceId> {
    parked
        .iter()
        .filter_map(ParkedAdopt::pane)
        .cloned()
        .collect()
}

/// The panes this client spawned for windows/splits still awaiting attach.
pub(in super::super) fn parked_spawned_panes(
    windows: &HashMap<u32, PendingWindow>,
    splits: &HashMap<u32, PendingSplit>,
) -> Vec<crate::attach::actions::SpawnedPane> {
    let windows = windows.values().filter_map(PendingWindow::spawned_pane);
    let splits = splits.values().filter_map(PendingSplit::spawned_pane);
    windows.chain(splits).cloned().collect()
}

/// Request ids of windows and splits whose spawn has not answered yet.
pub(in super::super) fn unanswered_spawns(
    windows: &HashMap<u32, PendingWindow>,
    splits: &HashMap<u32, PendingSplit>,
) -> HashSet<u32> {
    let windows = windows
        .iter()
        .filter(|(_, window)| window.adopt.is_none())
        .map(|(id, _)| *id);
    let splits = splits
        .iter()
        .filter(|(_, split)| split.awaiting_spawn())
        .map(|(id, _)| *id);
    windows.chain(splits).collect()
}

impl super::SessionLoop {
    /// Attach discovered layout leaves or agent children, coalescing pending
    /// requests for the same resource.
    pub(super) async fn attach_discovered_panes(
        &mut self,
        conn: &mut Connection,
        terminal_ids: &[ResourceId],
    ) -> Result<(), AttachError> {
        for terminal_id in terminal_ids {
            // A document, tree, or surface has no stream this client decodes
            // (a newer server refuses its attach): only Terminals and agent
            // record streams are attached.
            let kind = self.mirror.surface_leaves().kind(terminal_id);
            if kind.is_some_and(|kind| kind != phux_protocol::ResourceKind::AgentSession) {
                continue;
            }
            if self
                .mirror
                .pending_resource_ops
                .values()
                .any(|pending| pending == terminal_id)
            {
                continue;
            }
            let request_id = self.take_request_id();
            // Correlate the refusal: it is the only evidence a restored leaf
            // names a resource that died with a previous server.
            self.mirror
                .pending_resource_ops
                .insert(request_id, terminal_id.clone());
            self.send_attach_resource(conn, request_id, terminal_id)
                .await?;
        }
        Ok(())
    }

    /// `ATTACH_RESOURCE` one resource under `request_id`. Only a Terminal
    /// opens a QUIC stream bind; agents use the control lane and a safe cursor.
    pub(super) async fn send_attach_resource(
        &mut self,
        conn: &mut Connection,
        request_id: u32,
        terminal_id: &ResourceId,
    ) -> Result<(), AttachError> {
        let is_agent = self.mirror.engine_kernel.resource_kind(terminal_id)
            == Some(phux_protocol::ResourceKind::AgentSession);
        if conn.multistream_enabled() && !is_agent {
            self.track_pending_stream_bind(request_id, terminal_id.clone())?;
        }
        let role = crate::attach::attach_role::pane_attach_role();
        let command = if is_agent {
            let after_seq = self
                .mirror
                .engine_kernel
                .agent_stream_info(terminal_id)
                .map(|stream| stream.last_seq);
            Command::attach_agent_session(terminal_id.clone(), role, after_seq)
        } else {
            Command::attach_terminal(terminal_id.clone(), role)
        };
        let frame = FrameKind::Command {
            request_id,
            command,
        };
        if let Err(error) = send_unless_peer_gone(conn, &frame).await {
            self.pending_stream_binds.remove(&request_id);
            return Err(error);
        }
        Ok(())
    }

    /// Park each window/split spawned on a satellite and attach its pane; the
    /// reply opens it or bells with the host name.
    pub(super) async fn attach_spawned_panes(
        &mut self,
        conn: &mut Connection,
        parked: Vec<ParkedAdopt>,
    ) -> Result<(), AttachError> {
        for adopt in parked {
            let Some(terminal_id) = adopt.pane().cloned() else {
                continue;
            };
            let request_id = self.take_request_id();
            self.park_adopt(request_id, adopt);
            self.send_attach_resource(conn, request_id, &terminal_id)
                .await?;
        }
        Ok(())
    }

    /// Best-effort kill of spawned satellite panes whose attach was refused.
    pub(super) async fn kill_orphaned_spawns(
        &mut self,
        conn: &mut Connection,
        panes: Vec<ResourceId>,
    ) -> Result<(), AttachError> {
        for frame in self
            .orphan_kills
            .kill_frames(panes, &mut self.next_request_id)
        {
            send_unless_peer_gone(conn, &frame).await?;
        }
        Ok(())
    }

    /// Act on the orphans one frame left: kill what is reachable, remember
    /// bound ones an unreachable satellite stranded, and kill strays on each
    /// satellite that just answered a spawn (`answered`).
    pub(super) async fn settle_orphans(
        &mut self,
        conn: &mut Connection,
        outcome: &mut FrameOutcome,
        answered: &[ResourceId],
    ) -> Result<(), AttachError> {
        self.kill_orphaned_spawns(conn, std::mem::take(&mut outcome.kill_orphans))
            .await?;
        self.orphan_kills.record_unreachable(
            std::mem::take(&mut outcome.unreachable_strays),
            std::time::Instant::now(),
        );
        self.orphan_kills.forget_reissued(answered);
        let hosts: Vec<SatelliteHost> = answered
            .iter()
            .filter_map(ResourceId::host)
            .cloned()
            .collect();
        self.retry_stray_kills(conn, &hosts, std::time::Instant::now())
            .await
    }

    /// An inventory reply is the satellite recovery signal: unreachable hosts
    /// stay grey; reached hosts are un-greyed and re-attached in place.
    pub(super) async fn replay_returned_satellites(
        &mut self,
        conn: &mut Connection,
        answers: &HostAnswers,
    ) -> Result<(), AttachError> {
        let mut changed = false;
        for host in &answers.unreachable {
            changed |= crate::attach::pane_state::mark_satellite_down(
                &mut self.mirror.panes,
                host.as_str(),
            );
        }
        let mut replay = Vec::new();
        for host in &answers.reachable {
            replay.extend(crate::attach::pane_state::satellite_panes_returned(
                &mut self.mirror.panes,
                host.as_str(),
            ));
        }
        if changed || !replay.is_empty() {
            self.peer_presentation.chrome_dirty = true;
        }
        self.attach_discovered_panes(conn, &replay).await
    }

    /// Arm [`SATELLITE_PROBE_INTERVAL`] while any satellite pane
    /// is down and no host inventory is already in flight.
    pub(super) fn arm_satellite_probe(&mut self, now: tokio::time::Instant) {
        if !self.peers.inventory_in_flight()
            && self.mirror.panes.values().any(|slot| slot.satellite_down)
        {
            self.satellite_probe_at
                .get_or_insert(now + SATELLITE_PROBE_INTERVAL);
        } else {
            self.satellite_probe_at = None;
        }
    }

    /// Kill the strays on `hosts` (known to answer at `answered_at`), skipping
    /// any this client now references.
    pub(super) async fn retry_stray_kills(
        &mut self,
        conn: &mut Connection,
        hosts: &[SatelliteHost],
        answered_at: std::time::Instant,
    ) -> Result<(), AttachError> {
        if hosts.is_empty() {
            return Ok(());
        }
        let due = self
            .orphan_kills
            .take_answered(hosts, answered_at, std::time::Instant::now());
        let strays = self.unreferenced_strays(due);
        for frame in self
            .orphan_kills
            .stray_kill_frames(strays, &mut self.next_request_id)
        {
            send_unless_peer_gone(conn, &frame).await?;
        }
        Ok(())
    }

    /// The strays nothing in this client references now; an adopted one is
    /// forgotten, not killed.
    pub(super) fn unreferenced_strays(
        &self,
        strays: Vec<super::super::orphans::Stray>,
    ) -> Vec<super::super::orphans::Stray> {
        strays
            .into_iter()
            .filter(|stray| {
                let pane = stray.pane();
                let adopted = crate::attach::server_frame::pane_is_referenced(
                    &self.mirror.workspace,
                    &self.mirror.pending_windows,
                    &self.mirror.pending_splits,
                    pane,
                );
                if adopted {
                    tracing::debug!(?pane, "a stray satellite pane was adopted; not killing it");
                }
                !adopted
            })
            .collect()
    }

    /// Take over the orphan record from an earlier entry on this connection.
    pub(in super::super) fn set_orphan_kills(&mut self, kills: super::super::orphans::OrphanKills) {
        self.orphan_kills = kills;
    }

    /// Hand the orphan record to the next loop entry; windows and splits
    /// still opening become strays (no kill is sent on the way out).
    pub(super) fn orphans_for_switch(&mut self) -> super::super::orphans::OrphanKills {
        let mut kills = std::mem::take(&mut self.orphan_kills);
        kills.park_for_switch(
            parked_spawned_panes(&self.mirror.pending_windows, &self.mirror.pending_splits),
            unanswered_spawns(&self.mirror.pending_windows, &self.mirror.pending_splits),
            std::time::Instant::now(),
        );
        kills
    }

    /// Park a spawned satellite pane's window or split under `request_id`,
    /// in the map its kind's replies are looked up in.
    pub(super) fn park_adopt(&mut self, request_id: u32, adopt: ParkedAdopt) {
        match adopt {
            ParkedAdopt::Window(window) => {
                self.mirror.pending_windows.insert(request_id, window);
            }
            ParkedAdopt::Split(split) => {
                self.mirror.pending_splits.insert(request_id, split);
            }
        }
    }

    /// Remember the focused pane as a visit, once a switch's view is up so
    /// its interim focus is not one.
    pub(in super::super) fn note_visit(&mut self) {
        let focus = self
            .mirror
            .workspace
            .active_group()
            .and_then(|group| group.focus.clone());
        if let Some(pane) = focus.filter(|_| !self.paint_held()) {
            (self.focus_history.visits).visit(pane, &self.mirror.session_name);
        }
    }

    /// Tell the panes where keyboard focus went since the last call: a pane,
    /// tab or session switch, a floating pane opening or closing, a pane
    /// closing, or the outer window's own focus. `leaving` is the switch or
    /// detach that takes focus from every pane here. Best effort: a report
    /// the connection won't carry is logged, never fatal.
    pub(in super::super) async fn report_focus(&mut self, conn: &mut Connection, leaving: bool) {
        let keyboard = if leaving {
            None
        } else {
            crate::attach::floating::floating_pane(&self.mirror.panes)
                .or_else(|| {
                    self.mirror
                        .workspace
                        .active_group()
                        .and_then(|group| group.focus.as_ref())
                })
                .cloned()
        };
        let surfaces = crate::attach::surface_leaf::SurfaceLeaves::new(
            &self.mirror.engine_kernel,
            &self.mirror.leaves,
        );
        let owed = self.focus_reports.owed(keyboard.as_ref(), |id| {
            conn.can_route_terminal(id)
                && !pane_exited(&self.mirror.panes, id)
                && !pane_satellite_down(&self.mirror.panes, id)
                && !surfaces.contains(id)
        });
        for (pane, event) in owed {
            if let Err(err) = conn
                .send(&phux_protocol::input::InputEvent::Focus(event).into_frame(pane))
                .await
            {
                tracing::debug!(?err, "focus report not sent");
            }
        }
        self.report_in_view(conn, leaving).await;
    }
}
