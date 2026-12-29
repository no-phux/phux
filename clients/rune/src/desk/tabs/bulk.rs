//! What the tab and pane menus do beyond one tab or pane: close the other
//! tabs or those to the right, lock a tab by its id, move a pane out of its
//! split into a tab of its own, and close the other panes of a tab.

use phux_client_core::layout::{kill_pane, leaves};
use phux_protocol::ids::{ResourceId, SessionKey};

use super::{LOCKED, Tab};
use crate::desk::{Desk, NoticeKind, Pending};

impl Desk {
    /// The index of the tab with `id` in the selected session's list.
    pub(crate) fn tab_index(&self, id: [u8; 16]) -> Option<usize> {
        self.connection
            .tabs
            .list
            .iter()
            .position(|tab| tab.id == id)
    }

    /// The tab `id` names, or the active one.
    fn tab_or_active(&self, id: Option<[u8; 16]>) -> Option<usize> {
        let active = || self.connection.tabs.list.iter().position(|tab| tab.active);
        id.map_or_else(active, |id| self.tab_index(id))
    }

    /// Every tab but `id` (the active one without it): Close Other Tabs.
    pub fn close_other_tabs(&mut self, id: Option<[u8; 16]>) {
        if let Some(keep) = self.tab_or_active(id) {
            self.close_tabs_where(|at, _| at != keep);
        }
    }

    /// The tabs after `id` (the active one without it).
    pub fn close_tabs_to_right(&mut self, id: Option<[u8; 16]>) {
        if let Some(from) = self.tab_or_active(id) {
            self.close_tabs_where(|at, _| at > from);
        }
    }

    /// Close the tabs `chosen` picks, leaving locked ones (a lock refuses
    /// a close) and the tab on screen where it is. One question asks for
    /// all of them when any is busy; each closed tab keeps its reopen grace.
    fn close_tabs_where(&mut self, chosen: impl Fn(usize, &Tab) -> bool) {
        let picked: Vec<_> = (self.connection.tabs.list.iter().enumerate())
            .filter(|(at, tab)| chosen(*at, tab))
            .collect();
        let locked = picked.iter().filter(|(_, tab)| tab.locked).count();
        let tabs: Vec<Vec<ResourceId>> = (picked.into_iter())
            .filter(|(_, tab)| !tab.locked)
            .map(|(_, tab)| tab.members().cloned().collect())
            .collect();
        if locked > 0 {
            self.say(NoticeKind::Info, "Locked tabs stay open.");
        }
        let (documents, tabs) = self.split_documents(tabs);
        if !documents.is_empty() {
            self.hide_documents(&documents);
        }
        if tabs.is_empty() {
            return;
        }
        let asks = tabs.iter().flatten().any(|id| self.asks_to_close(id));
        match (asks, tabs.len()) {
            (false, _) => self.retire_tabs(tabs),
            (true, 1) => self.pending = tabs.into_iter().next().map(Pending::CloseTab),
            (true, _) => self.pending = Some(Pending::CloseTabs(tabs)),
        }
    }

    /// The documents among `tabs`, and each tab's terminals without them;
    /// a tab of documents only is left out.
    fn split_documents(
        &self,
        tabs: Vec<Vec<ResourceId>>,
    ) -> (Vec<ResourceId>, Vec<Vec<ResourceId>>) {
        let mut documents = Vec::new();
        let mut terminals = Vec::new();
        for tab in tabs {
            let (docs, rest): (Vec<_>, Vec<_>) =
                tab.into_iter().partition(|id| self.is_document(id));
            documents.extend(docs);
            if !rest.is_empty() {
                terminals.push(rest);
            }
        }
        (documents, terminals)
    }

    /// Lock the tab `id`, or unlock it if it is locked, without showing it.
    pub fn toggle_lock_of(&mut self, id: [u8; 16]) {
        let Some(tab) = self.connection.tabs.list.iter().find(|t| t.id == id) else {
            return;
        };
        let locked = !tab.locked;
        let session = self.selected_key();
        let (Some(client), Some(session)) = (&self.connection.client, session) else {
            return;
        };
        if let Err(error) = client.with_control(|c| c.lock_group(session, id, locked)) {
            self.say(NoticeKind::Error, format!("Tab unchanged: {error}"));
        }
    }

    /// Close the tab `id`, as its close button does.
    pub fn close_tab_id(&mut self, id: [u8; 16]) {
        if let Some(index) = self.tab_index(id) {
            self.close_tab(index);
        }
    }

    /// The tab `id` of the session `key`, whichever session is on screen.
    pub(in crate::desk) fn session_tab(&self, key: SessionKey, id: [u8; 16]) -> Option<&Tab> {
        let session = self.connection.topology.as_ref()?.session_keyed(&key)?.id;
        let tabs = self.connection.tabs.by_session.get(&session)?;
        tabs.iter().find(|tab| tab.id == id)
    }

    /// Close the tab `id` of the session `key` where it stands: asking about
    /// one in another session leaves the session on screen.
    pub(in crate::desk) fn close_session_tab(&mut self, key: SessionKey, id: [u8; 16]) {
        if let Some(index) = self.tab_index(id) {
            return self.close_tab(index);
        }
        if let Some(tab) = self.session_tab(key, id).cloned()
            && let Some(asked) = self.close_tab_unless_busy(&tab)
        {
            self.pending = Some(Pending::CloseTab(asked));
        }
    }

    /// Rename the tab `id`, without showing it.
    pub fn rename_tab_id(&mut self, id: [u8; 16]) {
        if let Some(index) = self.tab_index(id) {
            self.rename_tab(index);
        }
    }

    /// Every other pane of the focused pane's tab, documents hidden, after
    /// asking when any is busy. A locked tab keeps its panes.
    pub fn close_other_panes(&mut self) {
        let Some(shown) = self.shown_layout_owner().cloned() else {
            return;
        };
        let tab = (self.connection.tabs.list.iter()).find(|tab| tab.holds(&shown));
        let Some(tab) = tab else {
            return;
        };
        if tab.locked {
            return self.say(NoticeKind::Info, LOCKED);
        }
        // What is stacked with the focused pane stays with it.
        let slots = &self.connection.slots;
        let slot = slots.iter().find(|slot| slot.strip.contains(&shown));
        let kept = |id: &ResourceId| *id == shown || slot.is_some_and(|s| s.strip.contains(id));
        let others = tab.members().filter(|id| !kept(id)).cloned();
        let (documents, others): (Vec<_>, Vec<_>) = others.partition(|id| self.is_document(id));
        if !documents.is_empty() {
            self.hide_documents(&documents);
        }
        if others.is_empty() {
            return;
        }
        if others.iter().any(|id| self.asks_to_close(id)) {
            self.pending = Some(Pending::ClosePanes(others));
        } else {
            self.retire_terminals(others);
        }
    }

    /// Move the focused pane out of its split into a new tab just after
    /// its own, and show it there. A pane alone in its tab, or one with
    /// tabs stacked in its slot, stays.
    pub fn break_pane_to_tab(&mut self) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(shown) = self.shown_layout_owner().cloned() else {
            return;
        };
        let Some((base, mut doc)) = self.arrangement(&client) else {
            return;
        };
        let holds = |tree: &phux_client_core::layout::LayoutNode| leaves(tree).contains(&shown);
        let Some(from) = (doc.groups.iter()).position(|g| g.state.tree.as_ref().is_some_and(holds))
        else {
            return;
        };
        let stacked = doc.slots.iter().any(|slot| slot.strip.contains(&shown));
        let tree = doc.groups[from].state.tree.clone();
        let alone = tree.as_ref().is_none_or(|tree| leaves(tree).len() < 2);
        if alone || stacked {
            let why = if stacked {
                "That pane has tabs stacked in it; move them first."
            } else {
                "That pane already has its tab to itself."
            };
            return self.say(NoticeKind::Info, why);
        }
        let Some(rest) = tree.and_then(|tree| kill_pane(&tree, &shown).ok().flatten()) else {
            return;
        };
        doc.groups[from].state.tree = Some(rest);
        doc.add_unnamed_group(shown);
        // Beside the tab it left, not at the end.
        let Some(group) = doc.groups.pop() else {
            return;
        };
        doc.groups.insert(from + 1, group);
        doc.active = from + 1;
        self.connection.zoomed = None;
        self.write_arrangement(&client, base, &doc, "Pane not moved");
        self.refresh_layout(&client);
    }
}
