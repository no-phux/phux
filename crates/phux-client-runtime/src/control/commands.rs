//! Consumer commands and outbound frame construction.

mod outbound;
mod selection;
mod spawn;
mod undo_close;

pub use spawn::WorkflowSubmission;

pub(super) use outbound::OutboundFrame;

use super::subscriptions::{KindPolicy, Origin, STREAMED};
use std::collections::HashSet;

use phux_protocol::caps::ServerFeature;
use phux_protocol::wire::frame::InputMode;

use super::{
    AttachTarget, Command, ControlPlane, Event, FrameKind, Observation, Pending, ResourceId,
    ResourceKind, Status,
};

/// Foreign sessions whose streams stay up after a switch away from them.
const WARM_SESSIONS: usize = 2;

impl ControlPlane {
    // ----- frames out and events out --------------------------------------

    /// Every event queued since the last drain, in order, preceded by one
    /// [`Event::TerminalChanged`] per terminal that changed.
    /// The drain accepts the agent publications in it.
    pub fn take_events(&mut self) -> Vec<Event> {
        let events = self.drain_events();
        self.agent_delivery.accept_drained(&events);
        events
    }

    fn drain_events(&mut self) -> Vec<Event> {
        self.events_dropped = 0;
        self.clipboard_event_bytes = 0;
        self.drop_dead_document_wakes();
        let mut events: Vec<Event> = self
            .damaged
            .drain(..)
            .map(|terminal_id| Event::TerminalChanged { terminal_id })
            .collect();
        events.append(&mut self.events);
        events
    }

    /// A document wake reads only its own generation, so one whose slot moved
    /// on (a newer wake follows) or retired (close, detach, release, reset,
    /// engine rebuild) would read nothing: the drain drops it here, one place
    /// for every retirement path. Without the engine there are no wakes.
    #[cfg_attr(
        not(feature = "engine"),
        allow(
            clippy::unused_self,
            clippy::needless_pass_by_ref_mut,
            clippy::missing_const_for_fn
        )
    )]
    fn drop_dead_document_wakes(&mut self) {
        #[cfg(feature = "engine")]
        {
            let publication = &self.publication;
            self.events.retain(|event| match event {
                Event::DocumentPublished {
                    resource_id,
                    generation,
                } => publication.generation(resource_id) == Some(*generation),
                _ => true,
            });
        }
    }

    /// Drain the events exactly as [`ControlPlane::take_events`] does, and
    /// sample the state they lead to in the same step.
    pub fn take_observation(&mut self) -> Observation {
        let events_dropped = self.events_dropped > 0;
        Observation {
            events: self.take_events(),
            events_dropped,
            connection_epoch: self.connection_epoch,
            status: self.status,
            last_error: self.error.clone(),
            topology: self.topology.clone(),
        }
    }

    /// Drain like [`Self::take_observation`], sampling the session graph only
    /// when the batch can change it.
    ///
    /// A burst of terminal output otherwise copies the whole graph on the
    /// caller's thread while the control lock is held. The caller keeps the
    /// graph it already applied.
    pub fn take_activity(&mut self) -> Observation {
        let events_dropped = self.events_dropped > 0;
        let events = self.take_events();
        let topology = if events.iter().any(Event::changes_session_graph) {
            self.topology.clone()
        } else {
            None
        };
        Observation {
            events,
            events_dropped,
            connection_epoch: self.connection_epoch,
            status: self.status,
            last_error: self.error.clone(),
            topology,
        }
    }

    // ----- the common surface --------------------------------------------

    /// Select a session, switching a healthy connection with per-terminal
    /// attach/detach commands instead of redialing it.
    ///
    /// Returns whether the driver must resync for a lookup-only attach.
    /// Creation and ensure are separate journaled intents.
    /// The connection-level attach remains the home session and its pumps
    /// stay open; only foreign-session panes need explicit subscriptions.
    pub fn attach_session(&mut self, target: AttachTarget) -> bool {
        if matches!(target, AttachTarget::CreateIfMissing { .. }) {
            self.error = Some(selection::CREATION_IS_NOT_ATTACH.into());
            return false;
        }
        self.org.pending_attach = None;
        if self.status != Status::Attached {
            self.attach_target = Some(target);
            return self.handshake_ready;
        }
        let Some(session_id) = self.session_id_for_target(&target) else {
            return false;
        };
        // Once resolved, follow this identity even when the lookup name changes.
        let target = AttachTarget::ById(phux_protocol::ids::SessionId::new(session_id));
        self.attach_target = Some(target.clone());
        if self.selected_session == Some(session_id) {
            return false;
        }
        // A browsing connection has no server-side session attach yet; anchor
        // it with `ATTACH` on the live socket so the server counts this client
        // and tracks its view state, instead of falling back to per-terminal
        // subscriptions alone.
        if self.attached_session.is_none() && self.active_attach_id.is_none() {
            let terminals = self.session_terminals(session_id);
            self.selected_session = Some(session_id);
            self.pending_attach = Some((session_id, terminals));
            self.queue_session_attach(target);
            return false;
        }
        self.switch_live_session(session_id);
        false
    }

    fn session_id_for_target(&self, target: &AttachTarget) -> Option<u32> {
        let topology = self.topology.as_ref()?;
        match target {
            AttachTarget::ByName(name) => topology.session_named(name).map(|session| session.id),
            AttachTarget::ById(id) => topology
                .sessions
                .iter()
                .any(|session| session.id == id.get())
                .then_some(id.get()),
            _ => None,
        }
    }

    fn switch_live_session(&mut self, session_id: u32) {
        self.warm(session_id);
        let target = self.session_terminals(session_id);
        let mut kept = self
            .attached_session
            .map_or_default(|id| self.session_terminals(id));
        for id in &self.warm_sessions {
            kept.extend(self.session_terminals(*id));
        }
        self.adopt_prefetches(&target);
        let leftovers = self.foreign_subscriptions_outside(&target, &kept);
        let additions = self.new_foreign_subscriptions(session_id, target);
        self.selected_session = Some(session_id);
        for id in leftovers {
            self.detach_terminal(&id);
        }
        for id in additions {
            self.attach_terminal(&id);
        }
    }

    /// The session being left joins the warm ones, newest first; the
    /// oldest past [`WARM_SESSIONS`] falls out, and its streams with it.
    /// The home session's streams ride the attach and never count.
    fn warm(&mut self, next: u32) {
        let leaving = self
            .selected_session
            .filter(|id| Some(*id) != self.attached_session && *id != next);
        self.warm_sessions
            .retain(|id| *id != next && Some(*id) != leaving);
        if let Some(leaving) = leaving {
            self.warm_sessions.insert(0, leaving);
        }
        self.warm_sessions.truncate(WARM_SESSIONS);
    }

    pub(super) fn session_terminals(&self, session_id: u32) -> HashSet<ResourceId> {
        self.topology
            .iter()
            .flat_map(|topology| &topology.panes)
            .filter(|pane| pane.session_id == session_id)
            .map(|pane| pane.terminal_id.clone())
            .collect()
    }

    fn foreign_subscriptions_outside(
        &self,
        target: &HashSet<ResourceId>,
        home: &HashSet<ResourceId>,
    ) -> Vec<ResourceId> {
        self.subscriptions
            .ids(Origin::AttachResource)
            .filter(|id| !target.contains(*id) && !home.contains(*id))
            .cloned()
            .collect()
    }

    fn new_foreign_subscriptions(
        &self,
        session_id: u32,
        target: HashSet<ResourceId>,
    ) -> Vec<ResourceId> {
        if self.attached_session == Some(session_id) {
            return Vec::new();
        }
        target
            .into_iter()
            .filter(|id| !self.subscriptions.has(id, Origin::OwnSpawn))
            .collect()
    }

    /// Subscribe to one terminal's stream on the live socket
    /// (`Command::AttachResource`); the reply is [`Event::TerminalAttached`]
    /// with the returned correlation. Returns zero for a known nonstreaming process.
    pub fn attach_terminal(&mut self, terminal_id: &ResourceId) -> u32 {
        if self.subscriptions.has_any(terminal_id, STREAMED)
            || self.attach_request_for_terminal(terminal_id).is_some()
            || self.pending_attach_includes(terminal_id)
        {
            return 0;
        }
        self.queue_terminal_attach(terminal_id)
    }

    /// Whether a session `ATTACH` currently in flight already admits `terminal_id`.
    #[must_use]
    pub fn terminal_attach_pending(&self, terminal_id: &ResourceId) -> bool {
        self.pending_attach_includes(terminal_id)
    }

    fn pending_attach_includes(&self, terminal_id: &ResourceId) -> bool {
        terminal_id.is_local()
            && self
                .pending_attach
                .as_ref()
                .is_some_and(|(_, terminals)| terminals.contains(terminal_id))
    }

    fn queue_terminal_attach(&mut self, terminal_id: &ResourceId) -> u32 {
        let kind = self.resource_kind_of(terminal_id);
        if kind == ResourceKind::Process {
            return 0;
        }
        let policy = KindPolicy::of(kind);
        self.subscriptions
            .insert(terminal_id, kind, Origin::AttachResource);
        let after_seq = policy
            .resumes_from_cursor
            .then(|| self.agent_after_seq(terminal_id))
            .flatten();
        let size = self.pending_attach_size(terminal_id);
        let mut command =
            policy.attach_command(terminal_id.clone(), self.options.attach_role, after_seq);
        if let Command::AttachResource { size: sent, .. } = &mut command {
            *sent = size;
        }
        let request_id = self.queue_command(command, Pending::AttachTerminal(terminal_id.clone()));
        if size.is_some() {
            self.attach_size_sent(request_id);
        } else {
            self.follow_viewport(terminal_id);
        }
        request_id
    }

    /// `ATTACH_RESOURCE` does not resize; reflow the terminal to this
    /// viewport as a session ATTACH would have. A connection that casts
    /// no geometry vote (a 0x0 viewport) sizes terminals explicitly, and
    /// only a kind the viewport sizes is ever resized.
    pub(super) fn follow_viewport(&mut self, terminal_id: &ResourceId) {
        let policy = KindPolicy::of(self.resource_kind_of(terminal_id));
        if !policy.votes_on_geometry
            || !self.votes_on_geometry()
            || !self.follows_global_geometry(terminal_id)
        {
            return;
        }
        let (cols, rows) = self.viewport();
        self.queue_frame(&FrameKind::ResizeTerminal {
            terminal_id: terminal_id.clone(),
            cols,
            rows,
            cell_px: None,
        });
    }

    /// Drop a per-terminal subscription (`Command::DetachResource`); the
    /// reply is [`Event::TerminalDetached`]. Never for a terminal of the
    /// attached session: its stream rides the session pumps.
    pub fn detach_terminal(&mut self, terminal_id: &ResourceId) -> u32 {
        if self.resource_kind_of(terminal_id) == ResourceKind::Process {
            return 0;
        }
        self.preserve_terminal_geometry.remove(terminal_id);
        self.prefetched.remove(terminal_id);
        self.terminal_roles.remove(terminal_id);
        self.geometry_bootstrapped.remove(terminal_id);
        let was_attached = self
            .subscriptions
            .remove(terminal_id, Origin::AttachResource);
        self.queue_command(
            Command::DetachResource {
                terminal_id: terminal_id.clone(),
            },
            Pending::DetachTerminal {
                terminal_id: terminal_id.clone(),
                was_attached,
            },
        )
    }

    /// Attach a stalled document again for a fresh cut: only that resource
    /// is replaced, never the connection.
    pub(super) fn reattach_document(&mut self, terminal_id: &ResourceId) {
        if !self.options.automatic_lifecycle
            || !self.handshake_ready
            || self.attach_request_for_terminal(terminal_id).is_some()
        {
            return;
        }
        self.queue_terminal_attach(terminal_id);
    }

    pub(super) fn attach_request_for_terminal(&self, terminal_id: &ResourceId) -> Option<u32> {
        self.pending.iter().find_map(|(request_id, pending)| {
            matches!(pending, Pending::AttachTerminal(id) if id == terminal_id)
                .then_some(*request_id)
        })
    }

    /// Terminate a terminal's process (`Command::KillResource`); the reply
    /// is [`Event::TerminalKilled`], and the close itself arrives as
    /// [`Event::TerminalClosed`].
    pub fn kill_terminal(&mut self, terminal_id: &ResourceId) -> u32 {
        self.queue_command(
            Command::KillResource {
                terminal_id: terminal_id.clone(),
                operation_id: None,
            },
            Pending::Kill(terminal_id.clone()),
        )
    }

    /// Request each terminal's graceful termination on an organization peer.
    /// Per-resource outcomes may differ. Older peers receive the advertised
    /// `CLOSE_TAB_RESOURCES` command, which preserves keep-empty sessions.
    /// `None` means no request was queued. Otherwise [`Event::TerminalsClosed`]
    /// reports the requests' outcomes, and lifecycle events report effects.
    pub fn close_terminals(&mut self, ids: Vec<ResourceId>) -> Option<u32> {
        if !self.handshake_ready || ids.is_empty() {
            return None;
        }
        if self.organization_supported() {
            return self.close_terminals_by_record(&ids);
        }
        if !self.server.as_ref()?.has(ServerFeature::CloseTabResources) {
            return None;
        }
        Some(self.queue_command(Command::CloseTabResources { ids }, Pending::Close))
    }

    /// Re-read the session graph on the live socket (`GET_STATE`); the
    /// result is [`Event::TopologyChanged`]. `None` before `HELLO_OK`.
    pub fn refresh_topology(&mut self) -> Option<u32> {
        if !self.handshake_ready {
            return None;
        }
        Some(self.queue_refresh_topology())
    }

    /// Ask the server to end the attach; the session closes when
    /// `DETACHED { Requested }` arrives.
    pub fn detach(&mut self) {
        self.detach_requested = true;
        self.queue_frame(&FrameKind::Detach);
    }

    /// Take the terminal's input lease (`ACQUIRE_INPUT`, ADR-0033). A
    /// cooperative acquire is granted only while the wheel is free and is
    /// otherwise refused `INPUT_LEASE_HELD`; `seize` preempts the holder.
    /// The reply is [`Event::CommandResult`]; the lease change itself
    /// arrives as [`Event::InputHolderChanged`]. Taking over is deliberate:
    /// focus, a second attach, or a reconnect never implies it
    /// (`docs/protocol.md#attach-and-output`).
    pub fn acquire_input(&mut self, terminal_id: &ResourceId, seize: bool) -> u32 {
        self.send_command(Command::AcquireInput {
            terminal_id: terminal_id.clone(),
            mode: if seize {
                InputMode::Seize
            } else {
                InputMode::Cooperative
            },
            ttl_ms: 0,
        })
    }

    /// Give the wheel back (`RELEASE_INPUT`); a no-op when this connection
    /// does not hold it. The reply is [`Event::CommandResult`].
    pub fn release_input(&mut self, terminal_id: &ResourceId) -> u32 {
        self.send_command(Command::ReleaseInput {
            terminal_id: terminal_id.clone(),
        })
    }

    /// Extension point: send any `COMMAND` and receive its reply as
    /// [`Event::CommandResult`]. Returns zero for a subscription or input request
    /// targeting a known process.
    pub fn send_command(&mut self, command: Command) -> u32 {
        if let Command::AcquireInput { terminal_id, .. }
        | Command::ApplyInput { terminal_id, .. }
        | Command::RouteInput { terminal_id, .. }
        | Command::ReleaseInput { terminal_id }
        | Command::SendDocumentInput { terminal_id, .. }
        | Command::DetachResource { terminal_id }
        | Command::AttachResource { terminal_id, .. } = &command
            && self.resource_kind_of(terminal_id) == ResourceKind::Process
        {
            return 0;
        }
        self.queue_command(command, Pending::Extension)
    }

    pub(super) fn queue_command(&mut self, command: Command, pending: Pending) -> u32 {
        let request_id = self.next_request_id();
        self.pending.insert(request_id, pending);
        self.queue_frame(&FrameKind::Command {
            request_id,
            command,
        });
        request_id
    }

    /// Extension point: the next correlation id, for a binding that builds
    /// a frame of its own and wants its reply through [`Event::Frame`].
    pub fn next_request_id(&mut self) -> u32 {
        let id = self.request_seq;
        self.request_seq = self.request_seq.wrapping_add(1).max(1);
        id
    }

    /// Queue one `SET_METADATA` and return its correlation id. The wire has
    /// no success reply; a writer that needs confirmation reads the key back.
    pub fn set_metadata(
        &mut self,
        scope: phux_protocol::wire::frame::Scope,
        key: String,
        value: Vec<u8>,
    ) -> u32 {
        let request_id = self.next_request_id();
        self.queue_frame(&FrameKind::SetMetadata {
            request_id,
            scope,
            key,
            value,
        });
        request_id
    }
}
