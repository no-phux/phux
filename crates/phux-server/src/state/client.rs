use std::collections::HashMap;

use phux_core::ids::{ResourceId, SessionId};
use phux_protocol::caps::{BootstrapLimits, BootstrapProfile, ClientCapabilities};
use thiserror::Error;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::ServerState;
use crate::mailbox::Outbound;

/// Server-assigned client id, monotonic from 1, used only for routing
/// inside [`super::ServerState`] (not the wire `ClientId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClientId(pub u64);

/// A `RESIZE_TERMINAL` a view set: `(cols, rows)` and the cell pixel size.
pub(crate) type ExplicitSize = ((u16, u16), Option<(u16, u16)>);

/// An attached client: routing identity plus outbound mailbox.
#[derive(Debug)]
pub(crate) struct AttachedClient {
    /// Server-assigned client id.
    pub id: ClientId,
    /// The session this client is observing.
    pub session: SessionId,
    /// Outbound mailbox, drained by the per-client write task.
    pub tx: mpsc::Sender<Outbound>,
    /// Capabilities from HELLO; outbound bytes are downsampled
    /// to them. Without a HELLO, the permissive default.
    pub client_caps: ClientCapabilities,
    /// Immutable Terminal profile selected for this HELLO, if one was offered.
    /// Sessions containing only other kinds do not need one.
    pub bootstrap_profile: Option<BootstrapProfile>,
    /// Immutable payload limits selected for this HELLO.
    pub bootstrap_limits: BootstrapLimits,
    /// Current outer viewport; shared-Terminal geometry applies the
    /// `defaults.window-size` policy across subscribers' viewports.
    pub viewport: Option<phux_protocol::wire::frame::ViewportInfo>,
    /// Viewport-clock stamp of the last `viewport` set, so cell-pixel
    /// resolution can prefer the newest report.
    pub viewport_seq: u64,
    /// Viewport-clock stamp of the last time this view was used (input,
    /// focus, attach or resize), for the `active` window-size policy.
    pub active_seq: u64,
    /// Viewport-clock stamp of this view's size-lock claim
    /// (`phux.view.size-lock/v1`), 0 when unlocked. The newest claim among a
    /// Terminal's views holds it.
    pub size_lock_seq: u64,
    /// The last size and cell size this view set on each Terminal with
    /// `RESIZE_TERMINAL`, put back when it claims the size lock.
    pub explicit_sizes: HashMap<ResourceId, ExplicitSize>,
    /// Panes this view reports showing (`phux.in-view/v1`).
    pub in_view: std::collections::HashSet<phux_protocol::ids::ResourceId>,
    /// The session attach declared `VIEWER` (ADR-0127); panes it spawns are
    /// observe-only too.
    pub viewer: bool,
    /// The connection-local SESSION ATTACH publication, if still in progress.
    pub(crate) publication_gate: Option<CancellationToken>,
}

/// Errors from [`super::ServerState::attach`] (not the client-side
/// `AttachError`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AttachError {
    /// No session with that name was found in the registry.
    #[error("unknown session: {0}")]
    UnknownSession(String),
    /// The session a live handle named was removed before the attach.
    #[error("the session ended before the attach")]
    SessionGone,
    /// The given [`ClientId`] is already attached.
    #[error("client {} is already attached", .0.0)]
    AlreadyAttached(ClientId),
    /// The session cannot fit the bounded aggregate attach preflight.
    #[error("session exceeds aggregate attach resource limits")]
    ResourceLimit,
    /// A session containing Terminals requires a negotiated Terminal profile.
    #[error("session contains Terminals but HELLO selected no Terminal profile")]
    TerminalProfileUnavailable,
}

impl ServerState {
    /// The attached clients, read-only (writes stay in `state`).
    #[must_use]
    pub const fn attached(&self) -> &HashMap<ClientId, AttachedClient> {
        &self.clients.attached
    }

    /// Clone the cancellation root for one live client transport.
    #[must_use]
    pub(crate) fn client_connection_cancellation(
        &self,
        client_id: ClientId,
    ) -> Option<CancellationToken> {
        self.clients
            .connection_cancellations
            .get(&client_id)
            .cloned()
    }

    /// [`Self::attach`] with default capabilities and bootstrap contract.
    #[cfg(test)]
    pub(crate) fn attach_default_caps(
        &mut self,
        client_id: ClientId,
        session_name: &str,
        tx: mpsc::Sender<Outbound>,
    ) -> Result<SessionId, AttachError> {
        self.attach(
            client_id,
            session_name,
            tx,
            ClientCapabilities::default(),
            BootstrapProfile::SynthesizedVtRaw,
            BootstrapLimits::default(),
        )
    }

    /// Whether `client_id` holds an agent-event subscription.
    #[cfg(test)]
    pub(crate) fn has_event_subscription(&self, client_id: ClientId) -> bool {
        self.clients.event_subscriptions.contains_key(&client_id)
    }

    /// Whether `client_id` holds an L3 metadata subscription on `(scope, key)`.
    #[cfg(test)]
    pub(crate) fn has_metadata_subscription(
        &self,
        client_id: ClientId,
        scope: &phux_protocol::wire::frame::Scope,
        key: &str,
    ) -> bool {
        self.metadata
            .subscribers_for(scope, key)
            .contains(&client_id)
    }
}

#[cfg(test)]
mod connection_cancellation_tests {
    use super::*;

    #[test]
    fn connection_cancellation_survives_detach_and_is_removed_on_forget() {
        let mut state = ServerState::new();
        let client = state.clients_mut().new_client_id();
        let token = CancellationToken::new();
        state.set_client_connection_cancellation(client, token.clone());

        state.detach(client);
        let registered = state
            .client_connection_cancellation(client)
            .expect("detach preserves connection-scoped cancellation");
        registered.cancel();
        assert!(token.is_cancelled());

        state.forget_connection(client);
        assert!(state.client_connection_cancellation(client).is_none());
    }
}
