//! Keyboard picks: a pane by its number (`display-panes`), the sidebar's
//! rows (`focus-sidebar`), typing into every terminal of the tab
//! (`sync-panes`), and back to the last pane or tab (`last-pane`,
//! `last-tab`, a click on the tab already shown).

use phux_client_core::layout::leaves;
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::layout::neighbour;
use super::{Desk, NoticeKind};

/// How many left panes a window remembers.
const RECENT: usize = 32;

impl Desk {
    /// Number the tab's panes, the first nine, until the next key.
    pub(crate) fn display_panes(&mut self) {
        let mut panes = self.navigation_tree().map_or_default(leaves);
        panes.truncate(9);
        self.pane_numbers = panes;
    }

    /// A key while the numbers show: a digit focuses its pane, and any key
    /// puts the numbers away. True when the numbers took it.
    pub(super) fn pane_number_key(&mut self, event: &rune::KeyEvent) -> bool {
        if self.pane_numbers.is_empty() {
            return false;
        }
        let panes = std::mem::take(&mut self.pane_numbers);
        let digit = match &event.key {
            rune::Key::Text(text) if !event.mods.cmd && !event.mods.ctrl => {
                text.parse::<usize>().ok()
            }
            _ => None,
        };
        if let Some(pane) = digit.and_then(|n| panes.get(n.checked_sub(1)?)) {
            self.focus_pane(&pane.clone());
        }
        true
    }

    /// Hand the keyboard to the row containing the shown resource, revealing
    /// the sidebar first when it is folded. A row a fold or the view's filter
    /// hides hands it to its session's header instead, when that is drawn.
    pub(super) fn focus_sidebar(&mut self, tx: &mut Tx) {
        if !self.sidebar_shown() {
            self.toggle_sidebar();
        }
        let Some(shown) = self.shown_resource() else {
            return;
        };
        let Some((row, _)) = crate::ui::sidebar_focus_target(self, shown) else {
            return;
        };
        let drawn = crate::ui::sidebar_drawn(self);
        if drawn.rows.contains(&row) {
            self.focus_chrome(crate::ui::element_keys::sidebar_row(&row), tx);
            return;
        }
        let session = (self.connection.topology.as_ref())
            .and_then(|t| t.pane(&row).map(|p| p.session_id))
            .filter(|id| drawn.session(*id));
        if let Some(session) = session {
            self.focus_chrome(crate::ui::element_keys::select_session(session), tx);
        }
    }

    /// Remember what the keyboard leaves for `new`: the terminal, and its
    /// tab when `new` is in another (or a tab not listed yet).
    pub(super) fn leaving(&mut self, old: &ResourceId, new: &ResourceId) {
        if old == new {
            return;
        }
        self.cancel_waiting_on(old);
        self.expire_paste_on(old);
        if self
            .connection
            .find
            .as_ref()
            .is_some_and(|find| &find.terminal == old)
        {
            self.close_find();
        }
        let tabs = &mut self.connection.tabs;
        let tab_of = |id: &ResourceId| {
            let tab = tabs.list.iter().find(|tab| tab.resources.contains(id));
            tab.map(|tab| tab.id)
        };
        let (from, to) = (tab_of(old), tab_of(new));
        if from.is_some() && from != to {
            tabs.left_tab = from;
        }
        tabs.recent.retain(|id| id != old && id != new);
        tabs.recent.push(old.clone());
        if tabs.recent.len() > RECENT {
            tabs.recent.remove(0);
        }
    }

    /// Where the keyboard goes when the shown `closed` does: the pane used
    /// before it on screen, else the one beside it, else the newest the
    /// session still has. A phone walks its own group.
    pub(super) fn after_closing(&self, closed: &[ResourceId]) -> Option<ResourceId> {
        if self.phone.is_some() {
            return None;
        }
        let tree = self.connection.layout.as_ref();
        let on_screen = tree.map_or_default(leaves);
        let tabs = &self.connection.tabs;
        let newest = |held: &dyn Fn(&ResourceId) -> bool| {
            (tabs.recent.iter().rev())
                .find(|id| !closed.contains(id) && self.lists_resource(id) && held(id))
                .cloned()
        };
        newest(&|id| on_screen.contains(id))
            .or_else(|| {
                let beside = tree.and_then(|tree| neighbour(tree, closed));
                beside.filter(|id| self.lists_resource(id))
            })
            .or_else(|| newest(&|id| tabs.list.iter().any(|tab| tab.resources.contains(id))))
    }

    /// `last-pane`: back to the terminal the keyboard left last, in
    /// whichever tab holds it.
    pub(super) fn last_pane(&mut self) {
        let Some(topology) = &self.connection.topology else {
            return;
        };
        let mut recent = self.connection.tabs.recent.iter().rev();
        let Some(pane) = recent.find_map(|id| topology.pane(id)) else {
            return;
        };
        let (pane, session) = (pane.terminal_id.clone(), pane.session_name.clone());
        self.show(&pane, &session);
    }

    /// `last-tab`: back to the tab the keyboard left last, at its pane.
    pub(super) fn last_tab(&mut self) {
        let left = self.connection.tabs.left_tab;
        let list = &self.connection.tabs.list;
        if let Some(index) = list
            .iter()
            .position(|tab| Some(tab.id) == left && !tab.active)
        {
            self.select_tab(index);
        }
    }

    /// Only an explicit pointer click on the active tab toggles history.
    /// Roving keyboard focus selects the tab it names.
    pub fn click_tab(&mut self, index: usize, pointer: bool) {
        match self.connection.tabs.list.get(index) {
            Some(tab) if !tab.active => self.select_tab(index),
            Some(_) if pointer => self.last_tab(),
            _ => {}
        }
    }

    /// The active tab: its id and terminals.
    fn active_tab_of(&self) -> Option<&super::tabs::Tab> {
        self.connection.tabs.list.iter().find(|tab| tab.active)
    }

    /// Turn typing into every terminal of the tab on, or off.
    pub(super) fn toggle_sync(&mut self) {
        let tab = self.active_tab_of().map(|tab| tab.id);
        self.sync_tab = if self.sync_tab == tab { None } else { tab };
        let said = if self.sync_tab.is_some() {
            "Typing goes to every pane in this tab."
        } else {
            "Typing goes to the focused pane only."
        };
        self.say(NoticeKind::Info, said);
    }

    /// Whether `terminal` shares what is typed: its tab is the active one
    /// and has sync on.
    pub fn synced(&self, terminal: &ResourceId) -> bool {
        self.active_tab_of()
            .is_some_and(|tab| Some(tab.id) == self.sync_tab && tab.resources.contains(terminal))
    }

    /// The other terminals that get what `focused` gets.
    pub(super) fn sync_others(&self, focused: &ResourceId) -> Vec<ResourceId> {
        if !self.synced(focused) {
            return Vec::new();
        }
        let tab = self
            .active_tab_of()
            .map_or(&[][..], |tab| &tab.resources[..]);
        tab.iter()
            .filter(|id| {
                *id != focused
                    && !self.is_document(id)
                    && !self.connection.tabs.presentations.contains_key(*id)
            })
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use phux_client_core::layout::{LayoutNode, SplitDir};
    use phux_protocol::ids::ResourceId;

    fn key(key: rune::Key) -> rune::KeyEvent {
        rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        }
    }

    #[test]
    fn numbers_follow_the_layout_and_any_key_puts_them_away() {
        let mut desk = crate::test_support::window();
        let split = |a: u32, b: u32| LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: Box::new(LayoutNode::Leaf(ResourceId::local(a))),
            right: Box::new(LayoutNode::Leaf(ResourceId::local(b))),
        };
        desk.connection.layout = Some(split(4, 2));
        desk.display_panes();
        assert_eq!(desk.pane_numbers, [4, 2].map(ResourceId::local));
        assert!(desk.pane_number_key(&key(rune::Key::Text("2".into()))));
        assert!(desk.pane_numbers.is_empty());
        assert!(!desk.pane_number_key(&key(rune::Key::Text("x".into()))));
        desk.display_panes();
        assert!(desk.pane_number_key(&key(rune::Key::Escape)));
        assert!(desk.pane_numbers.is_empty());
    }

    #[test]
    fn leaving_remembers_the_pane_and_the_tab_to_go_back_to() {
        let mut desk = crate::test_support::window();
        let id = ResourceId::local;
        let tab = |n: u8, ids: &[u32], active| crate::desk::Tab {
            id: [n; 16],
            name: "t".into(),
            resources: ids.iter().map(|&i| id(i)).collect(),
            active,
            stacked: Vec::new(),
            locked: false,
        };
        desk.connection.tabs.list = vec![tab(1, &[1, 2], true), tab(2, &[3], false)];
        desk.leaving(&id(1), &id(2));
        assert_eq!(desk.connection.tabs.recent, [id(1)]);
        assert_eq!(desk.connection.tabs.left_tab, None, "same tab");
        desk.leaving(&id(2), &id(3));
        assert_eq!(desk.connection.tabs.recent, [id(1), id(2)]);
        assert_eq!(desk.connection.tabs.left_tab, Some([1; 16]));
        // A new tab's terminal is in no listed tab yet.
        desk.leaving(&id(3), &id(9));
        assert_eq!(desk.connection.tabs.left_tab, Some([2; 16]));
    }

    #[test]
    fn a_closed_pane_goes_back_to_the_one_used_before_it() {
        use crate::test_support::server;
        use phux_client_core::layout::{LayoutNode, SplitDir};

        let mut desk = crate::test_support::window();
        let id = ResourceId::local;
        let leaf = |n| Box::new(LayoutNode::Leaf(id(n)));
        let session = server::session(1, "work", 1);
        let panes = (1..=4).map(|n| server::pane(n, &session, "sh", None));
        let topology = crate::desk::topology(vec![session.clone()], panes.collect());
        desk.connection.topology = Some(topology);
        let tab = |n: u8, ids: &[u32]| crate::desk::Tab {
            id: [n; 16],
            name: "t".into(),
            resources: ids.iter().map(|&i| id(i)).collect(),
            active: n == 1,
            stacked: Vec::new(),
            locked: false,
        };
        desk.connection.tabs.list = vec![tab(1, &[1, 2, 3]), tab(2, &[4])];
        // 2, then 1, then 3, which closes: 1 and not its split sibling 2.
        desk.connection.layout = Some(LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            left: leaf(1),
            right: Box::new(LayoutNode::Split {
                dir: SplitDir::Vertical,
                ratio: 0.5,
                left: leaf(2),
                right: leaf(3),
            }),
        });
        desk.leaving(&id(2), &id(1));
        desk.leaving(&id(1), &id(3));
        assert_eq!(desk.after_closing(&[id(3)]), Some(id(1)));
        // Nothing else on screen was used: the one beside it.
        desk.connection.tabs.recent = vec![id(4)];
        assert_eq!(desk.after_closing(&[id(3)]), Some(id(2)));
        // A tab's only pane: back to the tab it came from.
        desk.connection.layout = Some(LayoutNode::Leaf(id(4)));
        desk.connection.tabs.recent = vec![id(1), id(3), id(9)];
        assert_eq!(desk.after_closing(&[id(4)]), Some(id(3)), "9 is not listed");
    }

    #[test]
    fn sync_covers_the_active_tab_until_toggled_off() {
        let mut desk = crate::test_support::window();
        let ids = [1, 2, 3].map(ResourceId::local);
        desk.connection.tabs.list.push(crate::desk::Tab {
            id: [7; 16],
            name: "t".into(),
            resources: ids.to_vec(),
            active: true,
            stacked: Vec::new(),
            locked: false,
        });
        assert!(desk.sync_others(&ids[0]).is_empty());
        desk.toggle_sync();
        assert!(desk.synced(&ids[1]) && !desk.synced(&ResourceId::local(9)));
        assert_eq!(desk.sync_others(&ids[0]), ids[1..]);
        desk.toggle_sync();
        assert!(desk.sync_others(&ids[0]).is_empty());
    }
}
