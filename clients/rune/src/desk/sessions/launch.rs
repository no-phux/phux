//! The local launch target: the session on screen and its executing-host
//! working directory, both read without guessing at a local filesystem.

use phux_protocol::ids::SessionKey;

use super::super::Desk;

impl Desk {
    /// The session on screen when it is this server's own, with its durable
    /// key and name. A satellite session has no local key here.
    #[cfg(feature = "opencode-view")]
    pub(crate) fn selected_local_session(&self) -> Option<(u32, SessionKey, String)> {
        let id = self.displayed_session()?;
        let topology = self.connection.topology.as_ref()?;
        let session = topology.session(id)?;
        let key = session.key?;
        Some((id, key, session.name.clone()))
    }

    /// The absolute directory OpenCode would run in on the executing host,
    /// for `session_id`: the shown local terminal's, else the shown agent's
    /// local parent guardian pane's, else the first local pane's in that
    /// session. Never a local filesystem or `$HOME` guess.
    #[cfg(feature = "opencode-view")]
    pub(crate) fn executing_host_cwd(&self, session_id: u32) -> Option<String> {
        let topology = self.connection.topology.as_ref()?;
        let absolute = |cwd: &Option<String>| cwd.clone().filter(|cwd| cwd.starts_with('/'));
        if let Some(shown) = self.connection.shown.as_ref().map(|shown| &shown.resource) {
            if shown.host().is_none()
                && let Some(pane) = topology
                    .pane(shown)
                    .filter(|pane| pane.session_id == session_id)
                && let Some(cwd) = absolute(&pane.cwd)
            {
                return Some(cwd);
            }
            let parent = topology
                .agent_sessions
                .iter()
                .find(|agent| &agent.id == shown)
                .and_then(|agent| agent.parent.as_ref())
                .filter(|parent| parent.host().is_none());
            if let Some(parent) = parent
                && let Some(pane) = topology
                    .pane(parent)
                    .filter(|pane| pane.session_id == session_id)
                && let Some(cwd) = absolute(&pane.cwd)
            {
                return Some(cwd);
            }
        }
        topology
            .panes
            .iter()
            .filter(|pane| pane.session_id == session_id && pane.terminal_id.host().is_none())
            .find_map(|pane| absolute(&pane.cwd))
    }
}
