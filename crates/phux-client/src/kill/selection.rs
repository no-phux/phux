use phux_protocol::ids::IdempotencyKey;

use crate::attach::AttachError;
use crate::org::OrgError;
use crate::selector::{self};

/// A successful [`selected`] kill.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Selected {
    /// Interleaved notices from the kill command(s) themselves (a hub's
    /// per-satellite unreachability on the kill round trip).
    pub interleaved: Vec<String>,
    /// How many members a `SESSION_KILL` ended, when the server said (a
    /// replayed kill does not).
    pub killed: Option<u32>,
    /// Original operation evidence when the accepted close has an identity.
    pub recovery: Option<crate::recovery::Recovery>,
}

/// The request identity actually observed, not an eagerly formatted recovery document.
/// Certainty belongs to the outcome variant; the scope and safe next action are fixed.
#[derive(Debug, Default)]
pub(crate) struct KillIdentity {
    /// Original operation bytes, absent for an unkeyed close.
    pub operation: Option<IdempotencyKey>,
    /// Actual organization authority identity, never inferred from a handle or path.
    pub authority: Option<Box<str>>,
}

impl KillIdentity {
    pub(super) const fn new(operation: Option<IdempotencyKey>) -> Self {
        Self {
            operation,
            authority: None,
        }
    }

    pub(super) fn recovery(
        &self,
        certainty: crate::recovery::EffectCertainty,
    ) -> crate::recovery::Recovery {
        use crate::recovery::{NextAction, Recovery, ScopeKind};
        Recovery::new(
            ScopeKind::OrganizationAuthority,
            self.operation.map(IdempotencyKey::to_hex),
            certainty,
            NextAction::Reconcile,
        )
        .with_scope_id(self.authority.as_deref())
    }
}

/// Why [`selected`] did not kill the target.
#[derive(Debug, thiserror::Error)]
pub(crate) enum KillError {
    /// The authority proved this close was not sent.
    #[error("kill not sent for {target}: {message}")]
    NotSent {
        /// Original selector.
        target: String,
        /// Original identity; non-application is established by this variant.
        identity: KillIdentity,
        /// Authority's reason.
        message: String,
        /// Notices from the request.
        interleaved: Vec<String>,
    },
    /// A possibly sent close whose end was not observed. Never retry with a fresh identity.
    #[error("kill outcome unknown for {target}: {message}")]
    OutcomeUnknown {
        /// Original target, not a replacement operation.
        target: String,
        /// Original identity; uncertainty is established by this variant.
        identity: KillIdentity,
        /// Transport or protocol evidence.
        message: String,
        /// Cold aggregate evidence is owned once, without copying or serializing the JSON.
        results: Option<Box<serde_json::Value>>,
        /// Notices received before the failure.
        interleaved: Vec<String>,
    },
    /// A federated close returned per-target results; some targets did not close.
    #[error("kill returned partial results for {target}: {results}")]
    Partial {
        /// Original selector.
        target: String,
        /// Cold per-host evidence is owned once, without copying or serializing the JSON.
        results: Box<serde_json::Value>,
        /// Original identity, independent of the mixed per-host outcomes.
        identity: KillIdentity,
        /// Notices from the request.
        interleaved: Vec<String>,
    },
    /// The selector matched nothing, or a named session is absent
    /// (hub-local, so a partial fleet cannot hide it).
    #[error("{}", crate::contract::target_miss(Some(target), &miss.degradation).message)]
    Miss {
        /// The selector as the caller typed it.
        target: String,
        /// What it got wrong. Against a partial fleet view this does not
        /// mean that the target is gone.
        miss: selector::Miss,
    },
    /// The server refused a whole-target kill.
    #[error("kill refused for {label}: {message}")]
    Refused {
        /// The target label used in the refusal (`session "work"`, `"@1"`).
        label: String,
        /// The server's message.
        message: String,
        /// Interleaved notices from that round trip.
        interleaved: Vec<String>,
        /// Original identity; non-application is established by this variant.
        identity: KillIdentity,
    },
    /// The server answered a whole-target kill with an unexpected shape.
    #[error("{label}: {message}")]
    Unexpected {
        /// The target label used in the sentence.
        label: String,
        /// The unexpected-reply sentence from [`crate::explain`].
        message: String,
        /// Interleaved notices from that round trip.
        interleaved: Vec<String>,
    },
    /// The session has no members and the server predates `SESSION_KILL`,
    /// which is what deletes an empty session.
    #[error(
        "session {session:?} is empty and this server predates SESSION_KILL, so it cannot \
         delete it"
    )]
    EmptySessionUnsupported {
        /// The session.
        session: String,
    },
    /// An organization request failed outright.
    #[error(transparent)]
    Org(OrgError),
    /// `%name` did not resolve to one agent (ADR-0075 point 3); nothing
    /// was killed.
    #[error(transparent)]
    Agent(#[from] crate::selector::AgentResolveError),
    /// Transport or decode failure.
    #[error(transparent)]
    Attach(#[from] AttachError),
}
