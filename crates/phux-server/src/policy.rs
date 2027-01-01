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
//! [`ScopedPolicy`] is the engine of both modes; an embedder may inject its
//! own through `ServerConfig::policy_engine` (ADR-0072).

mod engine;
mod grant;
mod posture;

#[cfg(any(test, feature = "testing"))]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use jiff::Timestamp;
use phux_protocol::wire::frame::DetachReason;

pub(crate) use engine::{PolicyEngine, ScopedPolicy};
pub(crate) use grant::principal_name;
pub(crate) use grant::{Authority, ConnectionGrant};
pub(crate) use posture::PostureError;
pub(crate) use posture::{PolicyPosture, PostureInputs, ResumeFallback};

/// The tracing target every authorization decision logs under.
pub(crate) const POLICY_TARGET: &str = "phux_server::policy";

/// Why a live connection's authority was withdrawn (`docs/remote.md#managing-credentials`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Revocation {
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
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::Revoked => "authorization revoked",
            Self::Expired => "authorization expired",
        }
    }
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
    /// Its grant, as it stood when the watcher looked.
    pub(crate) grant: ConnectionGrant,
    /// The pairing-store admission, if a bearer token admitted it.
    pub(crate) bearer: Option<crate::auth::BearerAdmission>,
}

impl WatchedConnection {
    /// Whether it ends when the registry no longer has its credential. A
    /// guest in a browser is only in the pairing store.
    pub(crate) const fn is_on_registry(&self) -> bool {
        matches!(self.grant.authority, Authority::Scoped { .. })
            && self.grant.credential_id.is_some()
    }
}
