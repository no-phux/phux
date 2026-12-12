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
        }
        self.connection.tabs.zoom_server = Some(live.to_vec());
    }

    /// Zoom is a tab's. A zoom whose pane left the screen with its tab waits
    /// for that tab; the tab shown again at its zoomed pane is zoomed again,
    /// and shown at another of its panes is not. A closed pane's zoom goes
    /// with it.
    pub(in crate::desk) fn carry_zoom(
        &mut self,
        on_screen: &[ResourceId],
        shown: &ResourceId,
        listed: &[ResourceId],
    ) {
        let wanted = self.connection.wanted.as_ref().map(|(id, _)| id.clone());
        let mut kept = std::mem::take(&mut self.connection.tabs.zoom_kept);
        let zoomed = self.connection.zoomed.take();
        let closed = &self.connection.tabs.closed;
        let is_closed = |id: &ResourceId| closed.iter().any(|c| c.holds(id));
        let live_away = |id: &ResourceId| {
            (listed.contains(id) || wanted.as_ref() == Some(id)) && !is_closed(id)
        };
        kept.retain(&live_away);
        let mut next_zoomed = None;
        if let Some(zoomed) = zoomed {
            if on_screen.contains(&zoomed) {
                if zoomed == *shown && !is_closed(&zoomed) {
                    next_zoomed = Some(zoomed);
                }
            } else if live_away(&zoomed) && !kept.contains(&zoomed) {
                kept.push(zoomed);
            }
        }
        let restore =
            next_zoomed.is_none() && kept.iter().any(|id| id == shown) && !is_closed(shown);
        kept.retain(|id| !on_screen.contains(id));
        if restore {
            next_zoomed = Some(shown.clone());
        }
        self.connection.zoomed = next_zoomed;
        self.connection.tabs.zoom_kept = kept;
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

    /// Remember that `id` wants to show zoomed without overwriting the zoom of
    /// a tab still on screen.
    #[cfg(any(target_os = "linux", target_os = "macos", test))]
    pub(in crate::desk) fn request_zoom(&mut self, id: ResourceId) {
        self.reconcile_zoom_server();
        if self.shown_resource() == Some(&id)
            && self.connection.zoomed.as_ref().is_none_or(|z| z == &id)
        {
            self.connection.zoomed = Some(id);
        } else if !self.connection.tabs.zoom_kept.contains(&id) {
            self.connection.tabs.zoom_kept.push(id);
        }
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
