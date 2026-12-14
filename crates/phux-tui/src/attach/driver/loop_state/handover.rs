//! The session-switch hand-over. The paint hold keeps the previous frame up
//! until the new session's layout and visible bootstraps land, then paints
//! it in one DEC 2026 frame (bounded by a deadline). The carried peer caches
//! seed the new sidebar so it does not paint empty and refill.

use std::collections::{HashMap, HashSet};

use phux_client::agent_meta::AgentRecord;
use phux_protocol::ids::{ResourceId, SessionId};

use super::{RepaintLevel, SidebarReservation, view_rects};
use crate::layout::ArrangementDoc;

/// Longest a switch keeps the previous frame up waiting for the new
/// session's view. Past it the view paints with whatever has landed and the
/// rest fills in place, as a first attach does.
pub(super) const SWITCH_PAINT_HOLD: std::time::Duration = std::time::Duration::from_millis(350);

/// Server-wide peer caches carried across a session switch, sparing the
/// first frame; the new entry's sweeps re-read them all.
#[derive(Debug, Default)]
pub(in super::super) struct CarriedPeers {
    /// The serving machine's label from the whoami read.
    serving_host: Option<String>,
    /// Peer sessions' arrangements, plus the session being left, whose
    /// layout this client held locally.
    layouts: HashMap<SessionId, ArrangementDoc>,
    /// Every agent record this client knew: the old session's own panes and
    /// the foreign ones.
    agents: HashMap<ResourceId, AgentRecord>,
    /// Foreign panes whose agent asked for a human.
    attention: HashSet<ResourceId>,
    project_tags: HashMap<SessionId, String>,
    hosts: Vec<phux_protocol::wire::info::HostInventory>,
    /// Attached session names, oldest first, for `last-session`.
    session_history: Vec<String>,
    /// Visited panes, for `navigate-back` and `navigate-forward`.
    visits: crate::attach::focus::Visits,
    /// Unseen marks and the `next-unseen` walk.
    unseen: crate::attach::unseen::UnseenMarks,
}

impl super::SessionLoop {
    /// Keep the previous session's frame on the glass until this entry's
    /// view is ready (see the module docs).
    pub(in super::super) fn hold_paint_for_switch(&mut self) {
        self.paint_hold = Some(tokio::time::Instant::now() + SWITCH_PAINT_HOLD);
    }

    /// Whether a switch is still holding the previous frame.
    pub(super) const fn paint_held(&self) -> bool {
        self.paint_hold.is_some()
    }

    /// The hold's deadline, for the `select!` timer arm.
    pub(super) const fn paint_hold_deadline(&self) -> Option<tokio::time::Instant> {
        self.paint_hold
    }

    /// The new view can paint whole: the layout read settled (or none was
    /// sent), no attach barrier is held, and every pane the view tiles has a
    /// published grid.
    fn switch_view_ready(&self, sidebar: Option<SidebarReservation>) -> bool {
        let layout_settled = self.layout_read_complete
            || (self.bootstrap_outbound.is_none() && !self.arrangement_read_owed);
        if !layout_settled || self.pending_attach_ready.is_some() {
            return false;
        }
        view_rects(
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            self.content(sidebar),
            self.viewport_dims,
        )
        .keys()
        .all(|id| {
            self.mirror.panes.contains_key(id)
                && crate::attach::pane_state::published_terminal(&self.mirror.engine_kernel, id)
                    .is_some()
        })
    }

    /// End the hold once the view is ready, an overlay wants the screen, or
    /// the deadline passed, and paint the new session over the old frame in
    /// one clear-and-recompose.
    pub(super) fn release_paint_hold_if_ready<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        let Some(deadline) = self.paint_hold else {
            return;
        };
        let expired = tokio::time::Instant::now() >= deadline;
        if !expired && !self.overlays.is_active() && !self.switch_view_ready(sidebar) {
            return;
        }
        self.paint_hold = None;
        // The full frame below redraws every pane the hold deferred.
        self.pacer.clear_pending();
        if self.overlays.is_active() {
            self.paint_overlay(out, sidebar);
        } else {
            self.repaint_view(out, sidebar, RepaintLevel::Full);
        }
    }

    /// The peer caches the next entry seeds from, taken as this loop exits
    /// for a switch.
    pub(super) fn peers_for_switch(&mut self) -> CarriedPeers {
        let mut agents = std::mem::take(&mut self.peers.foreign_agents);
        agents.extend(self.mirror.agent_meta.records.drain());
        // The panes being left that need a human stay marked from the next
        // session, which sees them as foreign.
        let mut attention = std::mem::take(&mut self.peers.foreign_attention);
        attention.extend(
            self.mirror
                .panes
                .iter()
                .filter(|(_, slot)| slot.attention)
                .map(|(id, _)| id.clone()),
        );
        let mut layouts = std::mem::take(&mut self.peers.foreign_layouts);
        if let Some(session) = self.peers.focused_session
            && !self.mirror.workspace.groups.is_empty()
        {
            layouts.insert(session, self.mirror.workspace.clone());
        }
        CarriedPeers {
            serving_host: self.peers.serving_host.take(),
            layouts,
            agents,
            attention,
            project_tags: std::mem::take(&mut self.peers.project_tags),
            hosts: std::mem::take(&mut self.peers.hosts),
            session_history: self.focus_history.take_sessions(),
            visits: std::mem::take(&mut self.focus_history.visits),
            unseen: self.unseen.carry(),
        }
    }

    /// Seed this entry's peer caches from a switch's carry. Subscriptions
    /// are not carried: `DETACH` dropped them, and the sweeps re-open them.
    pub(in super::super) fn seed_carried_peers(&mut self, carried: CarriedPeers) {
        if let Some(host) = carried.serving_host {
            self.peers.adopt_serving_host(host);
        }
        self.peers.foreign_layouts = carried.layouts;
        self.peers.foreign_agents = carried.agents;
        self.peers.foreign_attention = carried.attention;
        self.peers.project_tags = carried.project_tags;
        self.peers.hosts = carried.hosts;
        self.focus_history.adopt_sessions(carried.session_history);
        self.focus_history.visits = carried.visits;
        self.unseen = carried.unseen;
    }

    /// Continue the visit history a `switch-host` hand-off passed this
    /// process, landing on its current place when that is here.
    pub(in super::super) fn adopt_handed_off_visits(&mut self) {
        let Some(visits) = crate::attach::focus::take_handed_off() else {
            return;
        };
        if self.pick.resource.is_none() {
            self.pick.resource = visits.here().cloned();
        }
        self.focus_history.visits = visits;
    }

    /// Once `ATTACHED` named this session, move its own panes' carried agent
    /// records from the foreign cache into the local index, and drop the
    /// session's own entry from the peer layouts.
    pub(super) fn adopt_carried_local_agents(&mut self) {
        if let Some(session) = self.peers.focused_session {
            self.peers.foreign_layouts.remove(&session);
        }
        let local: Vec<ResourceId> = self
            .peers
            .foreign_agents
            .keys()
            .filter(|id| self.mirror.panes.contains_key(*id))
            .cloned()
            .collect();
        for id in local {
            if let Some(record) = self.peers.foreign_agents.remove(&id) {
                self.mirror.agent_meta.records.insert(id, record);
            }
        }
        // A carried mark on one of this session's own panes becomes that
        // pane's mark again; left in the foreign set it showed nowhere.
        let own: Vec<ResourceId> = self
            .peers
            .foreign_attention
            .iter()
            .filter(|id| self.mirror.panes.contains_key(*id))
            .cloned()
            .collect();
        for id in own {
            self.peers.foreign_attention.remove(&id);
            if let Some(slot) = self.mirror.panes.get_mut(&id) {
                slot.raise_attention();
            }
        }
    }
}
