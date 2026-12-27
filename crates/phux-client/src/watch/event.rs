//! A streamed event and its stable JSON representation.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, EventStamp};

/// One streamed agent event plus the Terminal it concerns (`None` for a
/// server-scoped event).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchEvent {
    /// The Terminal the event concerns, or `None` if server-scoped.
    pub terminal: Option<ResourceId>,
    /// The event payload.
    pub event: AgentEvent,
    /// The journal stamp (ADR-0123); `None` from an unstamping peer and on a
    /// `journal_gap` notice.
    pub stamp: Option<EventStamp>,
}

impl WatchEvent {
    /// Unwrap one `EVENT` frame's fields.
    pub(super) fn from_frame(
        terminal: Option<ResourceId>,
        event: AgentEvent,
        stamp: Option<Box<EventStamp>>,
    ) -> Self {
        Self {
            terminal,
            event,
            stamp: stamp.map(|stamp| *stamp),
        }
    }
}
