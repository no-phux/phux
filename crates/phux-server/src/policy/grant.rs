//! A connection's grant: its [`Authority`] and the session points a scope
//! selector names.

use std::time::Instant;

use jiff::Timestamp;
use phux_core::PrincipalId;
use phux_core::actor::PrincipalKind;
use phux_protocol::scope::{EffectiveScopeSet, ScopeError, TerminalScopeSet};

use super::{RegistryStamp, Revocation};

/// What a connection may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Authority {
    /// All six verbs at Global, with the handlers' own domain checks as the
    /// only limit: the pre-enforcement behaviour, byte for byte.
    Owner,
    /// A workload's grant, enforced at dispatch.
    Scoped {
        /// The grants the connection holds, as `phux.whoami/v1` reports them.
        /// HELLO carries no scope request, so this is the registry ceiling.
        granted: TerminalScopeSet,
        /// `granted` intersected with the ceiling, as conjunctive clauses.
        effective: EffectiveScopeSet,
    },
}

/// The authority minted for one connection at HELLO: its credential,
/// registry state, and expiry.
#[derive(Debug, Clone)]
pub struct ConnectionGrant {
    /// What the connection may do.
    pub authority: Authority,
    /// The workload credential id, for a scoped grant.
    pub credential_id: Option<String>,
    /// The registry file instance that minted a scoped grant.
    pub registry_instance: Option<String>,
    /// The registry generation that minted a scoped grant.
    pub registry_generation: u64,
    /// When a scoped grant's credential expires, if it does.
    pub expires_at: Option<Timestamp>,
    /// When this connection was last sent an uncorrelated denial.
    last_denial_error: Option<Instant>,
    /// Set once the connection's authority was withdrawn while it was live;
    /// every guard then denies everything (`docs/remote.md#managing-credentials`).
    revoked: Option<Revocation>,
    /// The authenticated principal every action on this connection is
    /// attributed to (ADR-0163).
    principal: PrincipalId,
    /// The human whose grant a delegated principal exercises.
    on_behalf_of: Option<PrincipalId>,
    /// Whether the principal is a person, an agent, or an automation: what
    /// input-lease precedence turns on (ADR-0163 §6).
    kind: PrincipalKind,
    /// A share link's grant: it attaches with `OBSERVE` alone, always as a
    /// `VIEWER` that sizes nothing (`docs/remote.md#sharing-a-session-read-only`).
    view_only: bool,
}

impl ConnectionGrant {
    /// The owner's grant.
    #[must_use]
    pub const fn owner() -> Self {
        Self {
            authority: Authority::Owner,
            credential_id: None,
            registry_instance: None,
            registry_generation: 0,
            expires_at: None,
            last_denial_error: None,
            revoked: None,
            principal: PrincipalId::Owner,
            on_behalf_of: None,
            kind: PrincipalKind::Human,
            view_only: false,
        }
    }

    /// A scoped grant of `granted` with no requested attenuation: one
    /// clause per grant (`docs/remote.md#who-can-do-what`), bound to `credential_id`.
    /// Its principal is that credential (`WORKLOAD_PRINCIPAL` when none is
    /// named), an automation until [`Self::with_kind`] says otherwise.
    ///
    /// # Errors
    ///
    /// [`ScopeError::TooLarge`] when the effective set would encode larger
    /// than the canonical bound allows.
    pub fn scoped(
        granted: TerminalScopeSet,
        credential_id: Option<String>,
    ) -> Result<Self, ScopeError> {
        let effective = EffectiveScopeSet::unattenuated(&granted)?;
        let principal = PrincipalId::Credential(
            credential_id
                .clone()
                .unwrap_or_else(|| WORKLOAD_PRINCIPAL.to_owned()),
        );
        Ok(Self {
            authority: Authority::Scoped { granted, effective },
            credential_id,
            registry_instance: None,
            registry_generation: 0,
            expires_at: None,
            last_denial_error: None,
            revoked: None,
            principal,
            on_behalf_of: None,
            kind: PrincipalKind::Automation,
            view_only: false,
        })
    }

    /// This grant, view-only: a share link's.
    #[must_use]
    pub(crate) const fn view_only(mut self) -> Self {
        self.view_only = true;
        self
    }

    /// This grant, attributed to `principal`: a tailnet owner device's
    /// `tailnet:` credential, which names no registry record.
    #[must_use]
    pub(crate) fn with_principal(mut self, principal: PrincipalId) -> Self {
        self.principal = principal;
        self
    }

    /// This grant, acting as a principal of `kind`: how a paired device's
    /// credential becomes a human principal.
    #[must_use]
    pub const fn with_kind(mut self, kind: PrincipalKind) -> Self {
        self.kind = kind;
        self
    }

    /// What kind of party the principal is.
    #[must_use]
    pub const fn kind(&self) -> PrincipalKind {
        self.kind
    }

    /// The authenticated principal this connection acts as.
    #[must_use]
    pub const fn principal(&self) -> &PrincipalId {
        &self.principal
    }

    /// The human a delegated principal acts for.
    #[must_use]
    pub const fn on_behalf_of(&self) -> Option<&PrincipalId> {
        self.on_behalf_of.as_ref()
    }

    /// Whether this is the owner's grant.
    #[must_use]
    pub(crate) const fn is_owner(&self) -> bool {
        matches!(self.authority, Authority::Owner)
    }

    /// Whether the credential behind this grant has expired at `now`.
    #[must_use]
    pub(crate) fn is_expired_at(&self, now: Timestamp) -> bool {
        self.expires_at.is_some_and(|expiry| expiry <= now)
    }

    /// Why the connection's authority was withdrawn, once it was.
    #[must_use]
    pub const fn revocation(&self) -> Option<Revocation> {
        self.revoked
    }

    /// Adopt a newer registry state that keeps every minted clause (stamp and
    /// expiry follow the registry).
    pub(crate) fn refresh(&mut self, stamp: RegistryStamp) {
        self.registry_instance = stamp.instance;
        self.registry_generation = stamp.generation;
        self.expires_at = stamp.expires_at;
    }
}

/// The principal name of a scoped grant minted with no credential id.
pub(crate) const WORKLOAD_PRINCIPAL: &str = "workload";

/// `principal` as records and logs spell it: `owner`, `system`, or the
/// credential id (`sha256:...`, `delegated:...`).
#[must_use]
pub(crate) fn principal_name(principal: &PrincipalId) -> &str {
    match principal {
        PrincipalId::Owner => "owner",
        PrincipalId::System => "system",
        PrincipalId::Credential(id) => id,
    }
}
