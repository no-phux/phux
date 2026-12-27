//! Per-tab zoom: `connection.zoomed` holds the shown tab's zoomed pane, and
//! `tabs.zoom_kept` holds the zoomed panes of tabs not currently on screen.

use phux_protocol::ids::ResourceId;

use crate::desk::Desk;

impl Desk {
    /// Drop zoom state carried from a previous server incarnation.
    pub(in crate::desk) fn reconcile_zoom_server(&mut self) {
        let Some(live) = self.connection.view_server.as_deref() else {
            return;
        };
        if self.connection.tabs.zoom_server.as_deref() == Some(live) {
            return;
        }
        if self.connection.tabs.zoom_server.is_some() {
            self.connection.zoomed = None;
            self.connection.tabs.zoom_kept.clear();
            self.connection.tabs.presentations.clear();
        }
        self.connection.tabs.zoom_server = Some(live.to_vec());
    }

    /// Forget zoom for panes that closed, moved out, or are being reopened.
    pub(in crate::desk) fn forget_zoom(&mut self, ids: &[ResourceId]) {
        self.connection.zoomed.take_if(|id| ids.contains(id));
        self.connection
            .tabs
            .zoom_kept
            .retain(|id| !ids.contains(id));
    }

    /// End zoom for the tab holding `target`, leaving every other tab's zoom
    /// alone.
    pub(in crate::desk) fn unzoom_tab_of(&mut self, target: &ResourceId) {
        let members = self.tab_members(target);
        self.forget_zoom(&members);
    }

    /// Whether the tab holding `target` is currently zoomed.
    pub(in crate::desk) fn tab_zoomed(&self, target: &ResourceId) -> bool {
        let members = self.tab_members(target);
        self.connection
            .zoomed
            .as_ref()
            .is_some_and(|id| members.contains(id))
            || self
                .connection
                .tabs
                .zoom_kept
                .iter()
                .any(|id| members.contains(id))
    }

    fn tab_members(&self, target: &ResourceId) -> Vec<ResourceId> {
        self.connection
            .tabs
            .list
            .iter()
            .chain(self.connection.tabs.by_session.values().flatten())
            .find(|tab| tab.resources.contains(target))
            .map_or_else(|| vec![target.clone()], |tab| tab.resources.clone())
    }
}
