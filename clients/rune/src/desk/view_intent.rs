//! A presentation request keeps its observed server and, once available,
//! its exact publication. A retry never upgrades that authority: a request
//! still waiting on its first source stays in its epoch, and no request
//! moves to another server. Once captured, a local terminal streaming on a
//! new generation (a resize, a lagged reader, a fresh subscription, a
//! reconnect to the same server) is captured again: a server incarnation
//! never reuses a local terminal id. A satellite's id carries no such
//! promise through its hub, so its request ends instead.

use phux_client_runtime::control::Status;
use phux_client_runtime::publication::Publication;
use phux_client_runtime::{
    Client, ViewId,
    engine::{EngineError, ViewSource},
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::AttachTarget;
use std::sync::{Arc, Weak};

#[derive(Debug)]
pub(super) struct ViewIntent {
    server: Option<Vec<u8>>,
    epoch: u64,
    owner: Weak<Publication>,
    phase: SourcePhase,
}

#[derive(Debug)]
enum SourcePhase {
    Waiting,
    Subscribing(u32),
    Captured(ViewSource),
    Refused,
}

impl ViewIntent {
    pub(super) fn new(
        client: &Client,
        terminal: &ResourceId,
        server: Option<Vec<u8>>,
        epoch: u64,
    ) -> Self {
        let mut intent = Self {
            server,
            epoch,
            owner: Arc::downgrade(client.publication()),
            phase: SourcePhase::Waiting,
        };
        intent.capture(client, terminal);
        intent
    }
    #[cfg(test)]
    pub(super) fn from_source(
        client: &Client,
        server: Vec<u8>,
        epoch: u64,
        source: ViewSource,
    ) -> Self {
        Self {
            server: Some(server),
            epoch,
            owner: Arc::downgrade(client.publication()),
            phase: SourcePhase::Captured(source),
        }
    }
    #[cfg(test)]
    pub(super) fn set_subscribing(&mut self, request: u32) {
        self.phase = SourcePhase::Subscribing(request);
    }

    pub(super) fn owns_client(&self, client: &Client) -> bool {
        Weak::ptr_eq(&self.owner, &Arc::downgrade(client.publication()))
    }
    /// Whether this request was made of server incarnation `server`.
    pub(super) fn of_server(&self, server: Option<&[u8]>) -> bool {
        self.server.as_deref() == server
    }
    pub(super) const fn has_source(&self) -> bool {
        matches!(self.phase, SourcePhase::Captured(_))
    }

    pub(super) fn source_ready(&mut self, client: &Client, terminal: &ResourceId) -> bool {
        if matches!(self.phase, SourcePhase::Subscribing(_)) {
            return false;
        }
        self.capture(client, terminal);
        self.has_source()
    }

    fn capture(&mut self, client: &Client, terminal: &ResourceId) {
        if !self.owns_client(client) {
            self.phase = SourcePhase::Refused;
            return;
        }
        if self.has_source() || self.refused() {
            return;
        }
        match client.view_source(terminal, self.server.as_deref(), self.epoch) {
            Ok(source) => self.phase = SourcePhase::Captured(source),
            Err(EngineError::ProjectionUnavailable) => {}
            Err(_) => self.phase = SourcePhase::Refused,
        }
    }

    /// A view on the captured source. `epoch` is the window's current
    /// qualified epoch, where a stale source is captured again.
    pub(super) fn open(
        &mut self,
        client: &Client,
        terminal: &ResourceId,
        epoch: u64,
    ) -> Option<ViewId> {
        self.capture(client, terminal);
        match self.create(client) {
            Err(EngineError::StaleViewSource) if self.renew(client, terminal, epoch) => {
                self.create(client).ok()
            }
            result => result.ok(),
        }
    }

    fn create(&mut self, client: &Client) -> Result<ViewId, EngineError> {
        let SourcePhase::Captured(source) = &self.phase else {
            return Err(EngineError::ProjectionUnavailable);
        };
        let result = client.create_view(source);
        if let Err(error) = &result
            && !matches!(
                error,
                EngineError::ProjectionUnavailable | EngineError::StaleViewSource
            )
        {
            self.phase = SourcePhase::Refused;
        }
        result
    }

    /// The captured terminal streams on a new generation. A local terminal
    /// of the same server is the same terminal: capture it again in the
    /// window's epoch. A reconnect the window has not observed yet keeps the
    /// old source until it has; another server or a satellite ends the
    /// request.
    fn renew(&mut self, client: &Client, terminal: &ResourceId, epoch: u64) -> bool {
        let server = client.with_control(|control| control.server().map(|s| s.id.clone()));
        if !terminal.is_local() || server != self.server {
            self.phase = SourcePhase::Refused;
            return false;
        }
        match client.view_source(terminal, self.server.as_deref(), epoch) {
            Ok(source) => {
                self.epoch = epoch;
                self.phase = SourcePhase::Captured(source);
                true
            }
            // Between streams (a session switched away and back): the
            // subscription brings it back.
            Err(EngineError::ProjectionUnavailable) => {
                self.epoch = epoch;
                self.phase = SourcePhase::Waiting;
                false
            }
            Err(_) => false,
        }
    }
    pub(super) fn subscribe(&mut self, client: &Client, terminal: &ResourceId) {
        if !matches!(self.phase, SourcePhase::Waiting) || !self.owns_client(client) {
            return;
        }
        client.with_control(|control| {
            if control.status() == Status::Attached
                && control.connection_epoch() == self.epoch
                && control.server().map(|server| server.id.as_slice()) == self.server.as_deref()
            {
                let request = control.attach_terminal(terminal);
                if request != 0 {
                    self.phase = SourcePhase::Subscribing(request);
                }
            }
        });
    }

    /// A rejected stream is terminal for this request. A fresh choice may
    /// try again; draining the same unchanged inventory must not retry it.
    pub(super) fn subscription_answer(&mut self, request: u32, rejected: bool) -> bool {
        if matches!(self.phase, SourcePhase::Subscribing(id) if id == request) {
            self.phase = if rejected {
                SourcePhase::Refused
            } else {
                SourcePhase::Waiting
            };
            return true;
        }
        false
    }

    /// A refused stream this request never asked for: the runtime's own
    /// replay after a reconnect. A request already showing a source would
    /// keep its last frame for good, so it ends, and the caller says why;
    /// one still waiting asks again itself.
    pub(super) fn stream_refused(&mut self) -> bool {
        if !self.has_source() {
            return false;
        }
        self.phase = SourcePhase::Refused;
        true
    }

    /// Session selection follows the exact resource in this id space, never
    /// an old session name that may now denote another session. A document
    /// is no pane, so its own inventory row names its session.
    pub(super) fn select_terminal_session(&self, client: &Client, terminal: &ResourceId) {
        if self.refused() || terminal.local_id().is_none() || !self.owns_client(client) {
            return;
        }
        client.with_control(|control| {
            if control.status() == Status::Attached
                && control.connection_epoch() == self.epoch
                && control.server().map(|server| server.id.as_slice()) == self.server.as_deref()
                && let Some(session) = control
                    .topology()
                    .and_then(|topology| resource_session(topology, terminal))
                && control.selected_session() != Some(session)
            {
                control.attach_session(AttachTarget::ById(phux_protocol::ids::SessionId::new(
                    session,
                )));
            }
        });
    }

    /// A move selects its explicit durable destination, not the terminal's
    /// possibly still-unrefreshed previous membership.
    pub(super) fn select_session(
        &self,
        client: &Client,
        session: &phux_protocol::ids::SessionKey,
    ) -> bool {
        if self.refused() || !self.owns_client(client) {
            return false;
        }
        select_keyed_session(client, self.server.as_deref(), self.epoch, session)
    }

    pub(super) const fn refused(&self) -> bool {
        matches!(self.phase, SourcePhase::Refused)
    }
}

/// Exact destination selection shared by source-owning UI continuations.
pub(super) fn select_keyed_session(
    client: &Client,
    server: Option<&[u8]>,
    epoch: u64,
    session: &phux_protocol::ids::SessionKey,
) -> bool {
    client.with_control(|control| {
        if control.status() != Status::Attached
            || control.connection_epoch() != epoch
            || control.server().map(|server| server.id.as_slice()) != server
        {
            return false;
        }
        let Some(id) = control
            .topology()
            .and_then(|topology| topology.session_keyed(session))
            .map(|session| session.id)
        else {
            return false;
        };
        if control.selected_session() != Some(id) {
            control.attach_session(AttachTarget::ById(phux_protocol::ids::SessionId::new(id)));
        }
        control.selected_session() == Some(id)
    })
}

/// The live session `resource` belongs to: its pane's, or for a resource that
/// is no pane (a document), its inventory row's.
pub(super) fn resource_session(
    topology: &phux_client_runtime::control::Topology,
    resource: &ResourceId,
) -> Option<u32> {
    topology
        .pane(resource)
        .map(|pane| pane.session_id)
        .or_else(|| {
            topology
                .resources
                .iter()
                .find(|row| &row.id == resource && row.session_id != 0)
                .map(|row| row.session_id)
        })
}
