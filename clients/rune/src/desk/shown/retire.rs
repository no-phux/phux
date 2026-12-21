//! Feature-pane retirement and server-identity accessors used when a
//! viewless feature pane stops being drawn or its backing server changes.

use phux_client_core::layout::{LayoutNode, kill_pane};
use phux_protocol::ids::ResourceId;

use super::super::Desk;

fn prune_tree(slot: &mut Option<LayoutNode>, id: &ResourceId) -> bool {
    let Some(tree) = slot.as_ref() else {
        return false;
    };
    let Ok(next) = kill_pane(tree, id) else {
        return false;
    };
    *slot = next;
    true
}

impl Desk {
    /// The server incarnation id that qualifies the window's cached topology.
    pub(crate) fn qualified_server_identity(&self) -> Option<&[u8]> {
        self.connection.view_server.as_deref()
    }

    /// Whether the window's connection or runtime client has reached a
    /// terminal state (`Failed` or `Closed`).
    pub(crate) fn connection_terminal(&self) -> bool {
        self.connection.status.is_terminal()
            || self
                .connection
                .client
                .as_ref()
                .is_some_and(|client| client.status().is_terminal())
    }

    /// Whether the window holds a live (non-terminal) client whose `HELLO`
    /// server incarnation matches the qualified `view_server` behind its
    /// cached topology.
    pub(crate) fn opencode_source_qualified(&self) -> bool {
        let Some(client) = self.connection.client.as_ref() else {
            return false;
        };
        // Status lags the incarnation the way a reconnect does: a
        // same-incarnation reconnect stays writable, but a terminal
        // observation or a terminal runtime client stops at once. The
        // identity match below is what fences a new incarnation.
        if self.connection.status.is_terminal() || client.status().is_terminal() {
            return false;
        }
        let qualified = self.connection.view_server.as_deref();
        client.with_control(|control| {
            match (control.server().map(|info| info.id.as_slice()), qualified) {
                (Some(live), Some(qualified)) => live == qualified,
                (None, None) => true,
                _ => false,
            }
        })
    }

    /// Monotonic counter incremented whenever this window leaves one machine
    /// for another (`Desk::left_server`).
    pub(crate) const fn machine_generation(&self) -> u64 {
        self.link.server
    }

    /// Retire a viewless feature pane that is no longer drawn (for example,
    /// after its lab turned off or server incarnation changed), returning to
    /// `fallback` when that terminal is still live and no unrelated selection
    /// is already in flight.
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
                self.connection.fitted.remove(id);
                self.connection.painted.replace(None);
                if let Some(phone) = self.phone.as_mut() {
                    phone.reset_navigation();
                }
            }
            // Never overwrite an unrelated in-flight selection with a fallback.
            if self.connection.wanted.is_none()
                && let Some(parent) = fallback.filter(|p| self.lists(p))
            {
                self.want_automatic(parent);
            }
            if let Some(client) = client.as_ref() {
                self.open_wanted(client);
            }
        }
        let pruned_layout = prune_tree(&mut self.connection.layout, id);
        let pruned_phone = self
            .phone
            .as_mut()
            .is_some_and(|phone| prune_tree(&mut phone.tree, id));
        let changed = dropped_other || dropped_wanted || was_shown || pruned_layout || pruned_phone;
        if changed && let Some(client) = self.connection.client.clone() {
            self.refresh_layout(&client);
        }
        changed
    }
}
