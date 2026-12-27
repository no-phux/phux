use super::{ClientId, ServerState};

impl ServerState {
    /// The audit actor for `client_id`; the server itself when unknown.
    #[must_use]
    pub(crate) fn audit_actor(&self, client_id: ClientId) -> crate::audit::AuditActor {
        let mut actor = self
            .clients
            .connection_identity(client_id)
            .map_or_else(crate::audit::AuditActor::server, crate::audit::audit_actor);
        actor.on_behalf_of = self
            .connection_grant(client_id)
            .and_then(crate::policy::ConnectionGrant::on_behalf_of)
            .map(|principal| crate::policy::principal_name(principal).to_owned());
        actor
    }

    /// The grant this connection holds; `None` before HELLO, and for a
    /// connection the dispatch guard therefore refuses everything.
    #[must_use]
    pub(crate) fn connection_grant(
        &self,
        client_id: ClientId,
    ) -> Option<&crate::policy::ConnectionGrant> {
        self.clients.grants.get(&client_id)
    }
}
