//! The server's authorization (`docs/remote.md#who-can-do-what`, ADR-0116,
//! ADR-0125): one grant per connection, minted at HELLO, enforced at every
//! dispatch.
//!
//! [`Authority::Owner`] (all verbs at Global) is minted for the owner's
//! socket in both modes, so its handlers behave as before.
//! [`Authority::Scoped`] is a workload's registry ceiling, minted only in
//! `paired` from the live registry, never from bearer scopes. There is no
//! third mode (ADR-0179): nothing grants a remote peer the owner's authority.
//!
//! `authorize_frame`, `authorize_command`, and `authorize_stream_bind`
//! share [`enforce`] over [`phux_protocol::kinds`]'s classification.
//! [`ScopedPolicy`] is the engine of both modes; an embedder may inject its
//! own through `ServerConfig::policy_engine` (ADR-0072).

mod enforce;
mod engine;
pub mod filter;
mod grant;
mod hold;
mod posture;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

use std::time::Duration;

use jiff::Timestamp;
#[cfg(test)]
use phux_protocol::policy::PeerIdentity;
use phux_protocol::wire::frame::DetachReason;

#[cfg(test)]
use crate::auth::AuthenticatedCredential;

pub use enforce::{Denial, Request, enforce};
pub(crate) use enforce::{
    authorize_command, authorize_frame, authorize_stream_bind, resolve_attach_session,
};
pub use engine::{GrantFuture, PolicyEngine, PolicyError, ScopedPolicy};
pub use grant::{Authority, ConnectionGrant};
pub(crate) use grant::{GroupPoint, principal_name};
pub use hold::Admission;
pub use posture::PostureError;
pub(crate) use posture::{PolicyPosture, PostureInputs, ResumeFallback};

/// The Terminals a batch command (`KILL_RESOURCES`, `CLOSE_TAB_RESOURCES`)
/// names; the guard, holds, and withdrawal all read this list.
#[must_use]
pub(crate) fn batch_terminals(
    command: &phux_protocol::wire::frame::Command,
) -> &[phux_protocol::ids::ResourceId] {
    use phux_protocol::wire::frame::Command;
    match command {
        Command::KillResources { ids, .. }
        | Command::CloseTabResources { ids }
        | Command::HoldClose { ids, .. }
        | Command::ReopenClosed { ids } => ids,
        _ => &[],
    }
}

/// Every Terminal (or document, for held document input) a held command
/// names (ADR-0128).
pub(crate) fn held_terminals(
    command: &phux_protocol::wire::frame::Command,
) -> impl Iterator<Item = &phux_protocol::ids::ResourceId> {
    use phux_protocol::wire::frame::Command;
    let document = match command {
        Command::SendDocumentInput { terminal_id, .. } => Some(terminal_id),
        _ => None,
    };
    batch_terminals(command)
        .iter()
        .chain(enforce::named_terminal(Request::Command(command)))
        .chain(document)
}

/// The sessions `command` ends through the panes it names, sorted: a
/// `HOLD_CLOSE` with `end_session`. Which they are changes when a pane moves,
/// so an approval keeps the ones it was opened for.
pub(crate) fn sessions_ended_through_panes(
    s: &crate::state::ServerState,
    command: &phux_protocol::wire::frame::Command,
) -> Vec<phux_core::SessionKey> {
    use phux_protocol::wire::frame::Command;
    let Command::HoldClose {
        ids,
        end_session: true,
        ..
    } = command
    else {
        return Vec::new();
    };
    let registry = s.registry();
    let mut sessions: Vec<_> = (ids.iter())
        .filter_map(|id| registry.session_of(s.idspace.resource_from_wire(id)?))
        .filter_map(|session| registry.session_key(session))
        .collect();
    sessions.sort_unstable();
    sessions.dedup();
    sessions
}

/// The tracing target every authorization decision logs under.
pub(crate) const POLICY_TARGET: &str = "phux_server::policy";

/// At most one uncorrelated `PERMISSION_DENIED` per connection per interval
///; denied frames are still dropped.
pub(crate) const DENIAL_ERROR_INTERVAL: Duration = Duration::from_secs(1);

/// Why a live connection's authority was withdrawn (`docs/remote.md#managing-credentials`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revocation {
    /// The credential was removed or revoked, its store stopped loading, or
    /// the ceiling no longer contains the minted grant.
    Revoked,
    /// The credential reached its expiry.
    Expired,
}

impl Revocation {
    /// The `DETACHED` reason that ends the connection.
    #[must_use]
    pub(crate) const fn detach_reason(self) -> DetachReason {
        match self {
            Self::Revoked => DetachReason::AuthorizationRevoked,
            Self::Expired => DetachReason::AuthorizationExpired,
        }
    }

    /// The diagnostic text on the goodbye frames. Names no credential and
    /// no rule.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Revoked => "authorization revoked",
            Self::Expired => "authorization expired",
        }
    }
}

/// What a connection's writer owes the peer once its authority is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Goodbye {
    /// `ERROR { PERMISSION_DENIED }`, then `DETACHED` with the revocation's
    /// reason, then close.
    Announce(Revocation),
    /// Close with no frame: the connection never completed HELLO, so there
    /// is no attach for a `DETACHED` to end (`docs/remote.md#managing-credentials`).
    Silent,
}

/// The registry state a live scoped grant was last confirmed against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegistryStamp {
    /// The registry file instance.
    pub instance: Option<String>,
    /// The registry generation.
    pub generation: u64,
    /// The credential's expiry in that state.
    pub expires_at: Option<Timestamp>,
}

/// One live connection as the revocation watcher sees it.
#[derive(Debug, Clone)]
pub(crate) struct WatchedConnection {
    /// The connection.
    pub(crate) client: crate::state::ClientId,
    /// Its grant, as it stood when the watcher looked.
    pub(crate) grant: ConnectionGrant,
    /// The pairing-store admission, if a bearer token admitted it.
    pub(crate) bearer: Option<crate::auth::BearerAdmission>,
}

/// An embedder engine (ADR-0072) for this crate's transport tests: every
/// connection holds the owner's grant, which no `phux server` mode gives a
/// remote peer (ADR-0179). Tests of authorization use [`ScopedPolicy`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct OwnerForAll;

#[cfg(test)]
impl PolicyEngine for OwnerForAll {
    fn authorize_hello<'a>(
        &'a self,
        _peer_identity: &'a PeerIdentity,
        _credential: Option<&'a AuthenticatedCredential>,
    ) -> GrantFuture<'a> {
        Box::pin(async { Ok(ConnectionGrant::owner()) })
    }
}
