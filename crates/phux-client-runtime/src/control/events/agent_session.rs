//! The catalog facts an agent-session event carries.

use phux_protocol::ResourceId;

/// The catalog's facts about an `AgentSession` resource (ADR-0103).
///
/// The Terminal it belongs to and its provider identity, as listed when the
/// runtime subscribed it. Every field is `None` for a stream a binding
/// subscribed itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentSessionInfo {
    /// The Terminal the session runs in.
    pub parent: Option<ResourceId>,
    /// The provider, for example `claude`.
    pub provider: Option<String>,
    /// The provider's own opaque session id.
    pub native_id: Option<String>,
}
