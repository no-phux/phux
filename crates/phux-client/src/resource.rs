//! Resource kinds as a client sees them in a `GET_STATE` snapshot (ADR-0102).
//!
//! The one place the client decides which entries are panes (Terminal-kind)
//! and which are `AgentSession` children bound to one.

use phux_protocol::ids::ResourceKind;
use phux_protocol::wire::info::ResourceInfo;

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
