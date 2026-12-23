//! The `phux.sized-by/v1` record: whose view sized a Terminal
//! (`docs/building.md#who-sized-a-pane`).

use phux_core::ids::ResourceId;
use phux_protocol::wire::frame::{RESOURCE_SIZED_BY_KEY, Scope};

use super::{ClientId, ServerState};

impl ServerState {
    /// `client` (or no view, `None`) just set `terminal`'s size. Publishes
    /// the record only when the sizing view changed.
    pub(crate) fn note_sized_by(&mut self, terminal: ResourceId, client: Option<ClientId>) {
        if self.clients.sized_by.get(&terminal).copied() == client {
            return;
        }
        let Some(client) = client else {
            self.clients.sized_by.remove(&terminal);
            // Never intern a retired pane when clearing; only delete live metadata.
            if let Some(wire) = self.idspace.resource_wire(terminal).cloned() {
                self.metadata_delete(&Scope::Resource(wire), RESOURCE_SIZED_BY_KEY);
            }
            return;
        };
        if self.registry().terminal(terminal).is_none()
            || self.idspace.finished_wire(terminal).is_some()
        {
            return;
        }
        let scope = Scope::Resource(self.idspace.intern_resource(terminal));
        self.clients.sized_by.insert(terminal, client);
        let record = self.client_record(client).to_string().into_bytes();
        self.metadata_set(&scope, RESOURCE_SIZED_BY_KEY, record);
    }

    /// The view whose viewport the policy gave `terminal` at `dims`: one at
    /// exactly `dims`, else one matching an axis (`smallest` and `largest`
    /// take each axis on its own); the latest used wins a tie.
    #[must_use]
    pub(crate) fn viewport_sizer(
        &self,
        terminal: ResourceId,
        dims: (u16, u16),
    ) -> Option<ClientId> {
        self.terminal_viewport_clients(terminal)
            .filter_map(|c| {
                let v = c.viewport?;
                let axes = u8::from(v.cols == dims.0) + u8::from(v.rows == dims.1);
                (axes > 0).then_some(((axes, c.active_seq), c.id))
            })
            .max_by_key(|&(rank, _)| rank)
            .map(|(_, id)| id)
    }

    /// Withdraw every record naming `client`, whose connection closed.
    pub(super) fn clear_sized_by(&mut self, client: ClientId) {
        let gone: Vec<_> = self
            .clients
            .sized_by
            .iter()
            .filter(|&(_, holder)| *holder == client)
            .map(|(terminal, _)| *terminal)
            .collect();
        for terminal in gone {
            self.note_sized_by(terminal, None);
        }
    }
}
