use phux_core::ids::ResourceId;

use super::{ClientId, ServerState};

impl ServerState {
    /// Subscribed panes of the client's attached session. Foreign resource
    /// subscriptions, including geometry-preserving views, do not become
    /// viewport targets. Authorization uses this same target set.
    #[must_use]
    pub(crate) fn viewport_terminals(&self, client: ClientId) -> Vec<ResourceId> {
        let Some(attached) = self.clients.attached.get(&client) else {
            return Vec::new();
        };
        self.sessions()
            .terminal_members(attached.session)
            .into_iter()
            .filter(|terminal| {
                self.resources()
                    .subscribers_for(*terminal)
                    .contains(&client)
            })
            .collect()
    }
}
