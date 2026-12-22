//! The legacy `ATTACHED` / `GET_STATE` snapshot (R06): windows synthesized
//! from the windowless model for clients that still read them.
//!
//! Each session with at least one live Terminal reports exactly one window,
//! named `window-0`, whose wire id is interned from the session handle (so
//! it is stable across calls and carried through an upgrade) and whose panes
//! are the session's live Terminal members in membership order. An empty
//! session reports no window. `keep_empty` equals `lifetime == Persistent`.
//! A Terminal is listed while its engine is live or its activation is
//! current; a record whose execution ended with no engine left (ended by a
//! restart, awaiting `restore`) is not, since a legacy client could do
//! nothing with it. The designated Intake is listed only while it holds such
//! a Terminal: older clients know nothing of it.

use std::collections::HashMap;

use phux_core::ids::{ResourceId, SessionId};
use phux_core::resource::ResourceKind;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use super::ServerState;

/// The synthesized window's active pane given the session's `recent`
/// member: that member, else the first listed one.
fn active_pane(recent: Option<ResourceId>, members: &[ResourceId]) -> Option<ResourceId> {
    recent.or_else(|| members.first().copied())
}

impl ServerState {
    /// A session's Terminal members a legacy client can use, in membership
    /// order.
    pub(crate) fn legacy_panes_of(&self, session: SessionId) -> Vec<ResourceId> {
        self.sessions
            .terminal_members(session)
            .into_iter()
            .filter(|id| self.resource_is_visible(*id))
            .collect()
    }

    /// The session's `recent` member (R14) when it is one of `members`,
    /// reported as `SESSION_STATE.recent_input`.
    fn recent_member(&self, session: SessionId, members: &[ResourceId]) -> Option<ResourceId> {
        self.sessions
            .registry
            .session(session)
            .and_then(|s| s.recent)
            .and_then(|key| self.sessions.registry.resource_id(&key))
            .filter(|p| members.contains(p))
    }

    /// A Process is visible only in organization inventory: it has no
    /// stream to attach to or focus, even during a current activation.
    pub(super) fn resource_is_visible(&self, resource: ResourceId) -> bool {
        self.resources().handle(resource).is_some()
            || self
                .sessions
                .registry
                .record(resource)
                .filter(|r| r.kind != ResourceKind::Process)
                .and_then(|r| r.activation.as_ref())
                .is_some_and(|a| a.state.is_current())
    }

    /// Build the `ATTACHED` [`SessionSnapshot`], interning wire
    /// ids as needed. Focus falls back to the session's default pane; an
    /// empty session carries `0` sentinels. `None` if `focus_session` is
    /// unknown.
    pub(crate) fn build_session_snapshot(
        &mut self,
        focus_session: SessionId,
    ) -> Option<SessionSnapshot> {
        let mut attached_counts: HashMap<SessionId, u16> = HashMap::new();
        for c in self.clients.attached.values() {
            let count = attached_counts.entry(c.session).or_insert(0);
            *count = count.saturating_add(1);
        }

        let mut session_ids: Vec<(SessionId, phux_core::Stamp)> = self
            .sessions
            .registry
            .sessions()
            .map(|(id, s)| (id, s.created))
            .collect();
        // Creation order, so the listing does not shuffle with slotmap reuse.
        session_ids.sort_by_key(|(id, created)| (*created, self.idspace.session_wire(*id)));

        let mut sessions = Vec::with_capacity(session_ids.len());
        let mut windows = Vec::new();
        let mut panes = Vec::new();

        for (sid, _) in session_ids {
            let Some(record) = self.sessions.registry.session(sid).cloned() else {
                continue;
            };
            let mut members = self.legacy_panes_of(sid);
            // Clients act on the first pane when none is current.
            members.sort_by_key(|pane| self.is_closed_away(*pane));
            if self.hidden_intake(sid, focus_session, &members) {
                continue;
            }
            let session_wire = self.idspace.intern_session(sid);
            let window_wire = (!members.is_empty()).then(|| self.idspace.intern_window(sid));
            let created_at_unix_secs =
                i64::try_from(record.created.as_millis() / 1000).unwrap_or(i64::MAX);
            let recent = self.recent_member(sid, &members);
            let recent_input = recent.map(|p| self.idspace.intern_resource(p));
            sessions.push(
                SessionInfo::new(session_wire, record.name.clone())
                    .with_active_window(window_wire)
                    .with_created_at_unix_secs(created_at_unix_secs)
                    .with_window_count(u16::from(window_wire.is_some()))
                    .with_attached_client_count(attached_counts.get(&sid).copied().unwrap_or(0))
                    .with_lifetime(Some(crate::org_wire::lifetime(record.lifetime)))
                    .with_key(phux_protocol::ids::SessionKey::new(*record.key.as_bytes()))
                    .with_attrs(crate::org_wire::attrs(&record.attrs))
                    .with_recent_input(recent_input)
                    .with_touched(self.sessions.touched_at(sid)),
            );
            let Some(window_wire) = window_wire else {
                continue;
            };
            let active = active_pane(recent, &members).map(|p| self.idspace.intern_resource(p));
            windows.push(
                WindowInfo::new(window_wire, session_wire, "window-0".to_owned())
                    .with_index(0)
                    .with_active_resource(active),
            );
            panes.extend(self.snapshot_terminal_rows(members, window_wire, session_wire));
        }
        panes.extend(self.snapshot_other_rows());

        self.sessions.registry.session(focus_session)?;
        let focused_session_wire = self.idspace.intern_session(focus_session);
        let (focused_window_wire, focused_pane_wire) = self.snapshot_focus(focus_session);
        let mut snapshot =
            SessionSnapshot::new(focused_session_wire, focused_window_wire, focused_pane_wire)
                .with_sessions(sessions)
                .with_windows(windows)
                .with_resources(panes);
        if self.has_remote_listener_report() {
            snapshot = snapshot.with_listeners(self.remote_listeners());
        }
        Some(snapshot)
    }

    fn hidden_intake(&self, session: SessionId, focus: SessionId, members: &[ResourceId]) -> bool {
        members.is_empty()
            && session != focus
            && self.registry().session_key(session) == Some(self.org().authority().intake_session())
            && self.session_resources(session).is_empty()
    }

    fn snapshot_terminal_rows(
        &mut self,
        members: Vec<ResourceId>,
        window: phux_protocol::ids::WindowId,
        session: phux_protocol::ids::SessionId,
    ) -> Vec<ResourceInfo> {
        let mut rows = Vec::new();
        for pid in members {
            let Some(terminal) = self.registry().terminal(pid).cloned() else {
                continue;
            };
            let wire = self.idspace.intern_resource(pid);
            let title = self
                .registry()
                .record(pid)
                .and_then(|record| record.name.clone())
                .or(terminal.title);
            let cwd = Some(terminal.cwd.to_string_lossy().into_owned()).filter(|s| !s.is_empty());
            let exit = self.retained().exit(pid);
            let lifecycle = if exit.is_some() {
                phux_protocol::wire::frame::ResourceLifecycle::Exited
            } else {
                phux_protocol::wire::frame::ResourceLifecycle::Running
            };
            let input_holder = self.leases().holder(pid).map(|holder| {
                phux_protocol::ids::ClientId::new(u32::try_from(holder.0).unwrap_or(u32::MAX))
            });
            let viewers = self
                .clients()
                .viewers_of(&wire)
                .into_iter()
                .map(|viewer| {
                    phux_protocol::ids::ClientId::new(u32::try_from(viewer.0).unwrap_or(u32::MAX))
                })
                .collect();
            rows.push(
                ResourceInfo::new(wire, window, terminal.dims.0, terminal.dims.1)
                    .with_title(title)
                    .with_program_title(terminal.program_title)
                    .with_cwd(cwd)
                    .with_lifecycle(lifecycle)
                    .with_exit(exit)
                    .with_input_holder(input_holder)
                    .with_viewers(viewers)
                    .with_session(Some(session)),
            );
        }
        rows
    }

    /// Non-Terminal resources have no synthetic window or Terminal role.
    fn snapshot_other_rows(&mut self) -> Vec<ResourceInfo> {
        let mut panes = Vec::new();
        let others: Vec<(ResourceId, phux_core::ResourceDescriptor)> = self
            .sessions
            .registry
            .resources()
            .filter(|(_, r)| r.kind != ResourceKind::Terminal)
            .map(|(id, r)| (id, r.clone()))
            .collect();
        for (id, descriptor) in others {
            if !self.resource_is_visible(id) {
                continue;
            }
            let wire = self.idspace.intern_resource(id);
            let parent = descriptor.parent.map(|p| self.idspace.intern_resource(p));
            let session = self
                .sessions
                .registry
                .session_of(id)
                .map(|s| self.idspace.intern_session(s));
            let agent = descriptor.agent.as_ref().map(|facet| {
                phux_protocol::wire::info::AgentFacet::new(
                    facet.provider.clone(),
                    facet.state.clone().unwrap_or_else(|| "unknown".to_owned()),
                )
                .with_native_id(facet.native_id.clone())
            });
            let producer = matches!(
                descriptor.kind,
                ResourceKind::AccessibilityTree
                    | ResourceKind::PixelSurface
                    | ResourceKind::Document
            )
            .then(|| self.resource_producer(id).is_some());
            let name = self
                .sessions
                .registry
                .record(id)
                .and_then(|r| r.name.clone());
            panes.push(
                ResourceInfo::resource(wire, crate::id_bridge::wire_kind(descriptor.kind))
                    .with_title(name)
                    .with_parent(parent)
                    .with_agent(agent)
                    .with_session(session)
                    .with_producer_connected(producer)
                    .with_control(self.resource_control(id)),
            );
        }
        panes
    }

    fn snapshot_focus(
        &mut self,
        focus_session: SessionId,
    ) -> (phux_protocol::ids::WindowId, phux_protocol::ids::ResourceId) {
        let members = self.session_resources(focus_session);
        let focus_pane = self
            .active_resource_of_session(focus_session)
            .filter(|resource| members.contains(resource))
            .or_else(|| members.first().copied());
        // An empty session carries the `0` sentinels.
        focus_pane.map_or_else(
            || {
                (
                    phux_protocol::ids::WindowId::new(0),
                    phux_protocol::ids::ResourceId::local(0),
                )
            },
            |pane| {
                (
                    if self.registry().terminal(pane).is_some() {
                        self.idspace.intern_window(focus_session)
                    } else {
                        phux_protocol::ids::WindowId::new(0)
                    },
                    self.idspace.intern_resource(pane),
                )
            },
        )
    }
}
