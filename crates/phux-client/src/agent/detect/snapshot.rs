//! A whole `GET_STATE` snapshot projected pane by pane.

use super::AgentStateReport;
use crate::agent::document::{AgentsDocument, V1};

/// The `agent list --json` / `agent show --json` document. Its shape is
/// documented in docs/building.md and checked against it by a test.
#[must_use]
pub const fn agents_document(states: &[AgentStateReport]) -> AgentsDocument<'_> {
    AgentsDocument {
        schema_version: V1,
        agents: states,
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{ResourceId, SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};


    fn snapshot(pane: &ResourceInfo) -> SessionSnapshot {
        SessionSnapshot::new(SessionId::new(1), pane.window_id, pane.id.clone())
            .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")])
            .with_resources(vec![pane.clone()])
    }

}
