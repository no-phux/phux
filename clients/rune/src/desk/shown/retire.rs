//! Feature-pane retirement and server-identity accessors used when a
//! viewless feature pane stops being drawn or its backing server changes.

use phux_protocol::ids::ResourceId;

use super::super::Desk;

impl Desk {
    /// The active server incarnation id (`HELLO` identity), falling back to
    /// the last qualified `view_server`.
    pub(crate) fn server_identity(&self) -> Option<Vec<u8>> {
        self.connection
            .client
            .as_ref()
            .and_then(|client| client.server().map(|info| info.id))
            .or_else(|| self.connection.view_server.clone())
    }

    /// Monotonic counter incremented whenever this window leaves one machine
    /// for another (`Desk::left_server`).
    pub(crate) const fn machine_generation(&self) -> u64 {
        self.link.server
    }

    /// Retire a viewless feature pane that is no longer drawn (for example,
    /// after its lab turned off), returning to `fallback` when that terminal
    /// is still live or letting the window pick a live terminal fallback.
    pub(crate) fn retire_undrawn_pane(
        &mut self,
        id: &ResourceId,
        fallback: Option<ResourceId>,
    ) -> bool {
        let dropped_other = self.connection.others.remove(id).is_some_and(|view| {
            if let (Some(client), Some(view)) = (self.connection.client.as_ref(), view) {
                let _ = client.destroy_view(view);
            }
            true
        });
        let dropped_wanted = self
            .connection
            .wanted
            .take_if(|(wanted, _)| wanted == id)
            .is_some();
        let was_shown = self
            .connection
            .shown
            .as_ref()
            .is_some_and(|shown| &shown.resource == id && shown.view.is_none());
        if was_shown {
            let client = self.connection.client.clone();
            if let Some(client) = client.as_ref() {
                self.drop_shown(client);
            } else {
                self.connection.shown = None;
            }
            if let Some(parent) = fallback.filter(|p| self.lists(p)) {
                self.want_automatic(parent);
            }
            if let Some(client) = client.as_ref() {
                self.open_wanted(client);
            }
        }
        let changed = dropped_other || dropped_wanted || was_shown;
        if changed && let Some(client) = self.connection.client.clone() {
            self.refresh_layout(&client);
        }
        changed
    }
}
