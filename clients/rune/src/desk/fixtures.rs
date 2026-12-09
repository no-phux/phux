//! Test fixtures for a desk's server state.

use phux_protocol::ids::ResourceId;

/// A topology of just `sessions` and `panes`.
pub(crate) fn topology(
    sessions: Vec<phux_client_runtime::control::SessionDescriptor>,
    panes: Vec<phux_client_runtime::control::PaneDescriptor>,
) -> phux_client_runtime::control::Topology {
    phux_client_runtime::control::Topology {
        sessions,
        resources: Vec::new(),
        panes,
        agent_sessions: Vec::new(),
        documents: Vec::new(),
        satellite_sessions: Vec::new(),
        reachable_satellites: Vec::new(),
        unreachable_satellites: Vec::new(),
        focused_session: 0,
        focused_pane: ResourceId::local(0),
        authority: None,
        inbox: None,
        handles: phux_client_core::layout::wire::HandleMap::new(),
    }
}
