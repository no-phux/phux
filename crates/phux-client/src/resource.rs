//! Resource kinds as a client sees them in a `GET_STATE` snapshot (ADR-0102).
//!
//! The one place the client decides which entries are panes (Terminal-kind)
//! and which are `AgentSession` children bound to one, and the one join from
//! a resource to the session it belongs to ([`session_of`]).

use phux_protocol::ids::{ResourceId, ResourceKind, SessionId};
use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

// The `phux resource` verbs: resumable exit wait, inspection, methods.
pub mod document;
pub mod methods;
pub mod show;
pub mod wait;

/// A document's producer as the `--json` documents spell it: `connected`
/// or `gone`; `None` for another kind or an older server.
#[must_use]
pub(crate) fn producer_name(info: &ResourceInfo) -> Option<&'static str> {
    info.producer_connected
        .map(|up| if up { "connected" } else { "gone" })
}

/// The `snake_case` name of the Terminal kind, as `phux ls --json` spells it.
pub const TERMINAL: &str = "terminal";
/// The `snake_case` name of the `AgentSession` kind.
pub const AGENT_SESSION: &str = "agent_session";

/// The `snake_case` name of `kind`.
#[must_use]
pub(crate) const fn kind_name(kind: ResourceKind) -> &'static str {
    kind.as_str()
}

/// The resource `id` names, of any kind.
#[must_use]
pub(crate) fn find<'a>(snapshot: &'a SessionSnapshot, id: &ResourceId) -> Option<&'a ResourceInfo> {
    snapshot.resources.iter().find(|info| info.id == *id)
}

/// The session `id` belongs to.
///
/// The snapshot's `session` facet, or, from a server that predates it, the
/// session of the legacy window the resource sits in. `None` for a resource
/// the snapshot does not list, or one whose session it cannot name (a
/// satellite resource behind a hub).
#[must_use]
pub(crate) fn session_of(snapshot: &SessionSnapshot, id: &ResourceId) -> Option<SessionId> {
    session_of_info(snapshot, find(snapshot, id)?)
}

/// [`session_of`] for a resource already in hand. A satellite resource's
/// `session` facet names a session on the satellite, never one of these.
pub(crate) fn session_of_info(
    snapshot: &SessionSnapshot,
    info: &ResourceInfo,
) -> Option<SessionId> {
    if !info.id.is_local() {
        return None;
    }
    info.session.or_else(|| {
        snapshot
            .windows
            .iter()
            .find(|window| window.id == info.window_id)
            .map(|window| window.session_id)
    })
}
