use super::{Client, Desk, ResourceId, WANTED_GRACE, sessions};

impl Desk {
    pub(super) fn default_session_pane(
        &self,
        topology: &phux_client_runtime::control::Topology,
        session_id: u32,
    ) -> Option<ResourceId> {
        sessions::default_pane(topology, session_id, |id| {
            self.recently_closed(id) || self.current_view_refused(id)
        })
        .or_else(|| sessions::default_pane(topology, session_id, |id| self.recently_closed(id)))
    }

    pub(super) fn wanted_target(&mut self) -> Option<ResourceId> {
        if let Some((terminal, since)) = &self.connection.wanted {
            let listed = self.lists_resource(terminal);
            if listed || since.elapsed() < WANTED_GRACE {
                return Some(terminal.clone());
            }
            // Gone (a restarted server, a closed pane): fall back below.
            self.connection.wanted = None;
        }
        None
    }

    pub(super) fn new_session_target(&mut self, client: &Client) -> Option<ResourceId> {
        // The receipt, rather than the old socket's selection fence, decides
        // whether a journaled create can still supply a session key.
        if self.link.creating.is_some() {
            return None;
        }
        if !self
            .connection
            .pending_session_origin
            .as_ref()
            .is_some_and(|origin| origin.is_current(&self.connection))
        {
            self.connection.pending_session = None;
            self.connection.pending_session_origin = None;
            self.link.created = None;
            self.link.created_target = None;
            return None;
        }
        let topology = self.connection.topology.as_ref()?;
        let name = self.connection.pending_session.as_ref()?;
        let session = self.link.created.map_or_else(
            || {
                topology
                    .sessions
                    .iter()
                    .find(|session| &session.name == name)
            },
            |key| {
                topology
                    .sessions
                    .iter()
                    .find(|session| session.key == Some(key))
            },
        )?;
        if client.selected_session() != Some(session.id) {
            return None;
        }
        let target = self
            .default_session_pane(topology, session.id)
            .or_else(|| self.default_document(session.id));
        self.connection.pending_session = None;
        self.connection.pending_session_origin = None;
        self.link.created = None;
        self.link.created_target = None;
        if target.is_none() {
            // An existing persistent session can be empty. Completing its
            // attach must stop showing the previous session's terminal.
            self.drop_shown(client);
        }
        target
    }
}
