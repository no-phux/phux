//! Construction, observation, and the connection lifecycle.

use super::subscriptions::{KERNEL_KNOWN, Origin, STREAMED};
#[cfg(feature = "engine")]
use super::{Arc, EngineError, Publication, Scroll};
use super::{
    BootstrapLimits, ControlOptions, ControlPlane, EngineHandle, Event, HashMap, HashSet,
    HistoryCacheConfig, InputReplayJournal, Instant, ResourceId, RolePolicy, ServerInfo,
    SessionRecovery, Status, Topology, ViewportInfo, agent_delivery, approvals, extensions,
    geometry, global_metadata, org_plane, organization, roster, topology,
};

impl ControlPlane {
    /// A control plane that has opened no connection.
    #[must_use]
    pub fn new(now: Instant, options: ControlOptions) -> Self {
        let offered_caps = options.client_caps();
        Self {
            attach_target: options.attach.clone(),
            viewport: geometry::ViewportIntent {
                desired: ViewportInfo::new(options.viewport.0, options.viewport.1),
                pending: false,
            },
            options,
            offered_caps,
            connection_epoch: 0,
            observed_time: now,
            live_connection_epoch: None,
            status: Status::Idle,
            handshake_ready: false,
            attached_once: false,
            detach_requested: false,
            attach_ended: false,
            error: None,
            round_trip: None,
            server: None,
            engine: None,
            engine_config: None,
            history_config: None,
            terminal_theme: None,
            #[cfg(feature = "engine")]
            publication: Arc::new(Publication::new()),
            topology: None,
            listings: topology::Listings::default(),
            active_attach_id: None,
            subscriptions: super::subscriptions::Subscriptions::default(),
            attached_session: None,
            pending_attach: None,
            selected_session: None,
            warm_sessions: Vec::new(),
            prefetched: HashSet::new(),
            preserve_terminal_geometry: HashSet::new(),
            terminal_roles: HashMap::new(),
            geometry_bootstrapped: HashSet::new(),
            attach_size: None,
            agent_catalog: Vec::new(),
            agent_delivery: agent_delivery::AgentDelivery::default(),
            own_client_id: None,
            pending: HashMap::new(),
            request_seq: 1,
            input_replay: InputReplayJournal::new(),
            typed: super::typed::TypedInput::default(),
            delivery_fences: HashMap::new(),
            input_delivery_ids: HashMap::new(),
            live_asks: HashMap::new(),
            pane_shells: HashSet::new(),
            answers: HashMap::new(),
            command_states: HashMap::new(),
            input_deadlines: HashMap::new(),
            input_delivery_seq: 1,
            clock_origin: now,
            outbound: Vec::new(),
            events: Vec::new(),
            clipboard_event_bytes: 0,
            clipboard_focus: None,
            clipboard_pastes: HashSet::new(),
            events_dropped: 0,
            damaged: Vec::new(),
            extensions: extensions::Extensions::default(),
            roster: roster::RosterRecovery::default(),
            project_tag_pending: None,
            global_watch: global_metadata::GlobalWatch::default(),
            organization: organization::OrganizationReplica::new(),
            org: org_plane::OrgLane::default(),
            approvals: approvals::ApprovalWatch::default(),
        }
    }

    /// Override the history cache policy before opening the connection.
    /// Bindings with explicit cache and prefetch limits use this builder;
    /// ordinary runtime clients derive policy from [`ControlOptions`].
    #[must_use]
    pub fn with_history_config(mut self, config: HistoryCacheConfig) -> Self {
        self.set_history_config(config);
        self
    }

    /// The same override, for a binding that reaches an already-built plane
    /// through its runtime client rather than a builder.
    pub(crate) fn set_history_config(&mut self, config: HistoryCacheConfig) {
        self.history_config = Some(config.normalized());
    }

    /// Install (or clear, with `None`) the client-side terminal theme.
    /// It applies to every replica now and on every later
    /// connection, and outlives reconnects; an application's own OSC colour
    /// changes still win over it.
    pub fn set_terminal_theme(&mut self, theme: Option<crate::engine::TerminalTheme>) {
        self.terminal_theme = theme;
        if let Some(engine) = &self.engine {
            engine.set_terminal_theme(theme);
        }
    }

    // ----- observation -------------------------------------------------

    /// How many connections this plane has opened. Zero before the first
    /// dial; every later value fences the state one connection built.
    #[must_use]
    pub const fn connection_epoch(&self) -> u64 {
        self.connection_epoch
    }

    /// Where the session is.
    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }

    /// The last failure message.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The latest measured round trip to the server on this connection.
    #[must_use]
    pub const fn round_trip(&self) -> Option<std::time::Duration> {
        self.round_trip
    }

    /// The driver measured a round trip.
    pub(crate) const fn note_round_trip(&mut self, round_trip: std::time::Duration) {
        self.round_trip = Some(round_trip);
    }

    /// What `HELLO_OK` negotiated on the latest connection.
    #[must_use]
    pub const fn server(&self) -> Option<&ServerInfo> {
        self.server.as_ref()
    }

    /// Whether any connection ever attached: after that, drops reconnect
    /// indefinitely.
    #[must_use]
    pub const fn attached_once(&self) -> bool {
        self.attached_once
    }

    /// The latest session graph.
    #[must_use]
    pub const fn topology(&self) -> Option<&Topology> {
        self.topology.as_ref()
    }

    /// The TCP ports `terminal_id`'s process tree listens on, kept current
    /// by its `phux.ports/v1` subscription ([`Topology::listening_ports`]);
    /// `None` until [`Self::follow_ports`] asked for it and the read landed.
    #[must_use]
    pub fn listening_ports(
        &self,
        terminal_id: &ResourceId,
    ) -> Option<&[phux_core::process::ListeningPort]> {
        self.topology.as_ref()?.listening_ports(terminal_id)
    }

    /// The home session whose pumps the active connection-level attach opened.
    #[must_use]
    pub const fn attached_session(&self) -> Option<u32> {
        self.attached_session
    }

    /// The session currently selected by the consumer.
    #[must_use]
    pub const fn selected_session(&self) -> Option<u32> {
        self.selected_session
    }

    /// The latest successful attach's client id, meaningful only while attached.
    #[must_use]
    pub const fn attached_client_id(&self) -> Option<phux_protocol::ids::ClientId> {
        if matches!(self.status(), Status::Attached) {
            self.own_client_id
        } else {
            None
        }
    }

    /// The engine host, once `HELLO_OK` selected a profile.
    #[must_use]
    pub const fn engine(&self) -> Option<&EngineHandle> {
        self.engine.as_ref()
    }

    /// The published grid frames.
    #[cfg(feature = "engine")]
    #[must_use]
    pub const fn publication(&self) -> &Arc<Publication> {
        &self.publication
    }

    /// Scroll and publish a terminal while routing any resulting history
    /// request through this control plane.
    #[cfg(feature = "engine")]
    pub fn scroll(&mut self, terminal_id: &ResourceId, scroll: Scroll) -> Result<(), EngineError> {
        let engine = self.engine.clone().ok_or(EngineError::Stopped)?;
        let outcome = engine.scroll(terminal_id, scroll)?;
        self.process_outcome(outcome, true)
            .map_err(|error| EngineError::Engine(error.to_string()))
    }

    /// Scroll an independent presentation and route its history requests.
    #[cfg(feature = "engine")]
    pub fn scroll_view(&mut self, view: crate::ViewId, scroll: Scroll) -> Result<(), EngineError> {
        let engine = self.engine.clone().ok_or(EngineError::Stopped)?;
        let outcome = engine.scroll_view(view, scroll)?;
        self.process_outcome(outcome, true)
            .map_err(|error| EngineError::Engine(error.to_string()))
    }

    /// Draw `text` in `view` ahead of the server's echo (see
    /// [`EngineHandle::predict_view_text`]). The caller sends the input
    /// itself; a guess the program never echoes is erased when it expires.
    ///
    /// [`EngineHandle::predict_view_text`]: crate::engine::EngineHandle::predict_view_text
    #[cfg(feature = "engine")]
    pub fn predict_view_text(&self, view: crate::ViewId, text: &str) -> Result<bool, EngineError> {
        let engine = self.engine.as_ref().ok_or(EngineError::Stopped)?;
        engine.predict_view_text(view, text.to_owned())
    }

    /// Pin an independent presentation and route its history requests.
    #[cfg(feature = "engine")]
    pub fn pin_viewport_view(
        &mut self,
        view: crate::ViewId,
        anchor: u64,
    ) -> Result<(), EngineError> {
        let engine = self.engine.clone().ok_or(EngineError::Stopped)?;
        let outcome = engine.pin_view(view, anchor)?;
        self.process_outcome(outcome, true)
            .map_err(|error| EngineError::Engine(error.to_string()))
    }

    /// Pin the viewport at a tracked anchor and route history prefetch.
    #[cfg(feature = "engine")]
    pub fn pin_viewport(
        &mut self,
        terminal_id: &ResourceId,
        anchor: u64,
    ) -> Result<(), EngineError> {
        let engine = self.engine.clone().ok_or(EngineError::Stopped)?;
        let outcome = engine.pin_viewport(terminal_id, anchor)?;
        self.process_outcome(outcome, true)
            .map_err(|error| EngineError::Engine(error.to_string()))
    }

    /// Return the viewport to the live tail and route resulting effects.
    #[cfg(feature = "engine")]
    pub fn follow_live(&mut self, terminal_id: &ResourceId) -> Result<(), EngineError> {
        let engine = self.engine.clone().ok_or(EngineError::Stopped)?;
        let outcome = engine.follow_live(terminal_id)?;
        self.process_outcome(outcome, true)
            .map_err(|error| EngineError::Engine(error.to_string()))
    }

    /// The desired viewport in cells, not the server's applied geometry.
    #[must_use]
    pub const fn viewport(&self) -> (u16, u16) {
        (self.viewport.desired.cols, self.viewport.desired.rows)
    }

    /// Whether this connection's viewport takes part in window-size policy.
    #[must_use]
    pub const fn votes_on_geometry(&self) -> bool {
        self.viewport.desired.cols != 0 && self.viewport.desired.rows != 0
    }

    /// The payload limits inbound frames must be decoded under.
    #[must_use]
    pub(crate) fn decode_limits(&self) -> Option<BootstrapLimits> {
        self.server.as_ref().map(|server| server.limits)
    }

    /// Whether frames are waiting to be sent.
    #[must_use]
    pub(crate) fn has_outbound(&self) -> bool {
        !self.outbound.is_empty() || self.typed_resend_ready()
    }

    /// Whether events are waiting to be drained.
    #[must_use]
    pub(crate) const fn has_events(&self) -> bool {
        !self.events.is_empty() || !self.damaged.is_empty()
    }

    // ----- connection lifecycle ---------------------------------------

    /// Whether `terminal_id` belongs to the active session attach.
    #[must_use]
    pub fn active_attach_contains(&self, terminal_id: &ResourceId) -> bool {
        self.subscriptions.has(terminal_id, Origin::SessionAttach)
            && self
                .engine
                .as_ref()
                .is_none_or(|engine| !engine.is_closed(terminal_id))
    }

    /// Whether a terminal belongs to any stream pump admitted by this
    /// control plane, including a manual binding's explicit operations.
    #[must_use]
    pub fn terminal_is_admitted(&self, terminal_id: &ResourceId) -> bool {
        self.subscriptions.has_any(terminal_id, STREAMED)
            && self
                .engine
                .as_ref()
                .is_none_or(|engine| !engine.is_closed(terminal_id))
    }

    /// Reserve a per-terminal pump queued by a manual binding with its role.
    pub fn admit_external_attach(
        &mut self,
        terminal_id: &ResourceId,
        role_policy: Option<RolePolicy>,
    ) -> bool {
        let kind = self.resource_kind_of(terminal_id);
        if kind == phux_protocol::ResourceKind::Process || self.terminal_is_admitted(terminal_id) {
            return false;
        }
        self.terminal_roles
            .insert(terminal_id.clone(), role_policy.unwrap_or_default());
        self.subscriptions
            .insert(terminal_id, kind, Origin::AttachResource)
    }

    /// Release one explicitly withdrawn terminal from both the attach
    /// inventory and the engine owner.
    pub fn release_terminal(&mut self, terminal_id: &ResourceId) -> bool {
        if self.clipboard_focus.as_ref() == Some(terminal_id) {
            self.clipboard_focus = None;
            self.events
                .retain(|event| !matches!(event, Event::ClipboardWrite { .. }));
            self.clipboard_event_bytes = 0;
        }
        self.preserve_terminal_geometry.remove(terminal_id);
        self.prefetched.remove(terminal_id);
        self.terminal_roles.remove(terminal_id);
        self.geometry_bootstrapped.remove(terminal_id);
        let known = self.subscriptions.remove_all(terminal_id, KERNEL_KNOWN);
        // Detach discards undrained publications. A later
        // `AgentSessionDeclared` clears that fence so the same id can commit
        // again. The stamp is taken here, before the kernel forgets the stream.
        let _ = self.agent_delivery.retire(terminal_id);
        let detached = self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.detach(terminal_id.clone()));
        known || detached
    }

    /// A transport is up: reset every per-connection correlation and queue
    /// `HELLO`. Frames still queued from the previous connection are
    /// discarded, as they were built against per-connection state.
    pub fn connection_opened(&mut self) {
        self.round_trip = None;
        self.park_agent_delivery();
        if self.options.session_recovery == SessionRecovery::CallerValidated {
            // The attach target stays: HELLO_OK re-attaches it at once on the
            // same server incarnation, which never reuses a session id, and
            // drops it otherwise (`requalify_attach_target`).
            self.preserve_terminal_geometry.clear();
        }
        self.invalidate_questions();
        self.roster = roster::RosterRecovery::default();
        self.geometry_bootstrapped.clear();
        if self.options.session_recovery == SessionRecovery::CallerValidated {
            // The hint rides the session's re-ATTACH, which has yet to send it.
            self.unsend_attach_size();
        } else {
            // A hint, sent or not, was for the connection that just ended.
            self.attach_size = None;
        }
        self.connection_epoch = self.connection_epoch.saturating_add(1);
        self.live_connection_epoch = Some(self.connection_epoch);
        self.typed_connection_opened();
        self.outbound.clear();
        // Anything the consumer has not drained belongs to the connection
        // that just ended, and feeding it against fresh per-connection
        // state would be a protocol error.
        self.subscriptions.clear(Origin::AttachResource);
        self.terminal_roles.clear();
        self.subscriptions.clear(Origin::OwnSpawn);
        self.command_states.clear();
        self.handshake_ready = false;
        self.attach_ended = false;
        self.active_attach_id = None;
        self.subscriptions.clear(Origin::SessionAttach);
        self.attached_session = None;
        self.pending_attach = None;
        self.selected_session = None;
        self.warm_sessions.clear();
        self.forget_prefetches();
        self.input_replay.connection_lost();
        self.org_connection_lost();
        self.approvals_connection_ended();
        self.reset_extension_correlations("the connection ended before the server answered");
        self.fail_pending("connection replaced before the server answered", true);
        self.push_event(Event::ConnectionOpened {
            connection_epoch: self.connection_epoch,
        });
        self.set_status(Status::Connecting);
        self.queue_frame(&crate::handshake::hello(
            self.options.client_name.clone(),
            self.offered_caps.with_typed_resume(self.typed_resume()),
        ));
    }

    /// The transport dropped; the driver will walk the ladder.
    pub fn connection_lost(&mut self, message: Option<String>) {
        self.typed_connection_lost();
        self.park_agent_delivery();
        self.live_connection_epoch = None;
        self.handshake_ready = false;
        self.input_replay.connection_lost();
        self.org_connection_lost();
        self.approvals_connection_ended();
        self.reset_extension_correlations("the connection ended before the server answered");
        self.fail_native_pending("the connection ended before the server answered");
        self.strand_once_only_spawns(
            "the connection ended before the spawn was confirmed; check its panes before retrying",
        );
        if let Some(message) = &message {
            self.error = Some(message.clone());
        }
        self.push_event(Event::ConnectionLost { message });
        if !self.status.is_terminal() {
            self.set_status(Status::Connecting);
        }
    }

    /// The session ends in failure: no retry can help.
    pub fn fail(&mut self, message: impl Into<String>) {
        self.live_connection_epoch = None;
        self.handshake_ready = false;
        self.error = Some(message.into());
        self.strand_in_flight("the connection failed before the operation completed");
        self.approvals_connection_ended();
        self.fail_pending("the connection failed before the server answered", false);
        self.set_status(Status::Failed);
    }

    /// Strand every durable, organization, and extension operation still
    /// waiting on a server that will never answer it.
    fn strand_in_flight(&mut self, reason: &str) {
        self.strand_durable(reason);
        self.org_strand(reason);
        self.strand_extensions(reason);
    }

    /// The session ends at the consumer's request.
    pub fn close(&mut self) {
        self.discard_agent_delivery();
        self.live_connection_epoch = None;
        self.handshake_ready = false;
        self.strand_in_flight("the client closed before the operation completed");
        self.fail_pending("the client closed before the server answered", false);
        if let Some(engine) = &self.engine {
            engine.reset_connection();
        }
        self.active_attach_id = None;
        self.subscriptions.clear(Origin::SessionAttach);
        self.attached_session = None;
        self.pending_attach = None;
        self.selected_session = None;
        self.warm_sessions.clear();
        self.subscriptions.clear(Origin::AttachResource);
        self.terminal_roles.clear();
        self.subscriptions.clear(Origin::AgentDeclared);
        self.command_states.clear();
        self.preserve_terminal_geometry.clear();
        self.prefetched.clear();
        self.geometry_bootstrapped.clear();
        self.set_status(Status::Closed);
    }
}
