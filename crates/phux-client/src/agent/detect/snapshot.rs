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

    use super::{session_of_pane, window_label};

    fn snapshot(pane: &ResourceInfo) -> SessionSnapshot {
        SessionSnapshot::new(SessionId::new(1), pane.window_id, pane.id.clone())
            .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")])
            .with_resources(vec![pane.clone()])
    }

    /// A pane joined to its session by the `session` facet alone (no
    /// legacy window) still reports its session and the documented
    /// `window-0` label.
    #[test]
    fn a_facet_pane_names_its_session_without_a_window() {
        let pane = ResourceInfo::new(ResourceId::local(3), WindowId::new(0), 80, 24)
            .with_session(Some(SessionId::new(1)));
        let snapshot = snapshot(&pane);

        let session = session_of_pane(&snapshot, &pane);

        assert_eq!(session.map(|s| s.name.as_str()), Some("work"));
        assert_eq!(
            window_label(&snapshot, &pane, session.is_some()),
            "window-0"
        );
    }

    /// A satellite pane's facet names a session on the satellite, never one
    /// of these: both fields stay `unknown`.
    #[test]
    fn a_satellite_pane_is_unknown() {
        let pane = ResourceInfo::new(ResourceId::satellite("edge", 3), WindowId::new(0), 80, 24)
            .with_session(Some(SessionId::new(1)));
        let snapshot = snapshot(&pane);

        assert!(session_of_pane(&snapshot, &pane).is_none());
        assert_eq!(window_label(&snapshot, &pane, false), "unknown");
    }

    /// A server that predates the facet: the legacy window names both.
    #[test]
    fn a_pre_facet_pane_falls_back_to_its_window() {
        let pane = ResourceInfo::new(ResourceId::local(3), WindowId::new(2), 80, 24);
        let snapshot = snapshot(&pane).with_windows(vec![
            WindowInfo::new(WindowId::new(2), SessionId::new(1), "w").with_index(1),
        ]);

        let session = session_of_pane(&snapshot, &pane);

        assert_eq!(session.map(|s| s.name.as_str()), Some("work"));
        assert_eq!(window_label(&snapshot, &pane, true), "window-1");
    }
}
