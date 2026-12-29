//! The right-click menus over a pane, a tab and a sidebar session: what
//! each offers, in order, and what a pick does. `ui/palette/menu.rs` draws
//! them with the kit's `context_menu`.

use phux_protocol::ids::{ResourceId, SessionKey};
use rune::Tx;

use crate::desk::Desk;
use crate::keys::{self, Shortcut};

/// What right-clicking a pane offers, in order.
pub(crate) const CONTEXT_MENU: [Shortcut; 12] = [
    Shortcut::Copy,
    Shortcut::Paste,
    Shortcut::Screenshot,
    Shortcut::SelectAll,
    Shortcut::Find,
    Shortcut::SplitRight,
    Shortcut::SplitDown,
    Shortcut::SplitOnHost,
    Shortcut::ZoomPane,
    Shortcut::BreakPaneToTab,
    Shortcut::CloseOtherPanes,
    Shortcut::CloseTerminal,
];

/// Whose menu is open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MenuFor {
    /// The focused pane's.
    #[default]
    Pane,
    /// A tab's, by its group id; it acts there without selecting it.
    Tab([u8; 16]),
    /// A sidebar session's, by its key.
    Session(SessionKey),
    /// A sidebar row's that is no tab of the strip on screen, with its
    /// session's key.
    Row(RowTarget, SessionKey),
}

/// What a sidebar row outside the strip on screen stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowTarget {
    /// A tab of another session, by its group id.
    Tab([u8; 16]),
    /// A pane no tab holds, by its local id.
    Pane(u32),
}

/// What a tab menu row does to its tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabPick {
    Rename,
    Lock,
    CloseOthers,
    CloseRight,
    Close,
}

/// What a session menu row does to its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPick {
    NewTab,
    Pin(phux_protocol::ids::AuthorityId, bool),
    Rename,
    MoveUp,
    MoveDown,
    Close,
}

/// What a menu row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// A command, as its chord would run it.
    Command(Shortcut),
    Tab(TabPick, [u8; 16]),
    /// Move the tab to another session.
    MoveTab([u8; 16], SessionKey),
    Session(SessionPick, SessionKey),
    /// Close what a sidebar row stands for, and nothing beside it.
    CloseRow(RowTarget, SessionKey),
}

/// One row of a menu.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuRow {
    pub(crate) title: String,
    /// The chord that does the same, or nothing.
    pub(crate) hint: String,
    pub(crate) danger: bool,
    pub(crate) disabled: bool,
    pub(crate) pick: Pick,
}

/// A menu's entries: rows, the rules between their groups, and submenus.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MenuEntry {
    Row(MenuRow),
    Separator,
    Submenu(String, Vec<MenuRow>),
}

impl MenuRow {
    fn new(title: impl Into<String>, pick: Pick) -> Self {
        Self {
            title: title.into(),
            hint: String::new(),
            danger: false,
            disabled: false,
            pick,
        }
    }

    fn hint(mut self, hint: String) -> Self {
        self.hint = hint;
        self
    }

    const fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Which pane commands belong together: a rule falls between groups.
const fn group(action: Shortcut) -> u8 {
    match action {
        // A screenshot goes in as Paste does, so it sits with the edits
        // rather than splitting them with rules of its own.
        Shortcut::Copy | Shortcut::Paste | Shortcut::Screenshot | Shortcut::SelectAll => 0,
        Shortcut::Find => 1,
        Shortcut::SplitRight
        | Shortcut::SplitDown
        | Shortcut::SplitOnHost
        | Shortcut::ZoomPane
        | Shortcut::BreakPaneToTab => 2,
        _ => 3,
    }
}

/// The command table's title for `action`.
fn title(action: Shortcut) -> &'static str {
    keys::command(action).map_or("", |command| command.title)
}

impl Desk {
    pub const fn close_menu(&mut self) {
        self.pointer.menu = None;
        self.pointer.menu_for = MenuFor::Pane;
        self.pointer.submenu = false;
        self.pointer.selection = false;
    }

    /// The right-click menu over the shown pane. Whether there is a
    /// selection for its Copy is read once, here: the menu draws every
    /// frame it is open, and the read copies the whole selection out.
    pub fn open_pane_menu(&mut self, at: rune::PointerPress) {
        use crate::desk::input::selection::Selected;
        self.pointer.selection = !matches!(self.selected(), Selected::Nothing);
        self.pointer.menu_for = MenuFor::Pane;
        self.pointer.submenu = false;
        self.pointer.menu = Some(at);
    }

    /// The right-click menu of the tab at `index`. It acts on that tab
    /// where it stands: a right-click never switches tabs, as Safari's and
    /// Finder's don't.
    pub fn open_tab_menu(&mut self, index: usize, at: rune::PointerPress) {
        let Some(tab) = self.connection.tabs.list.get(index) else {
            return;
        };
        self.pointer.menu_for = MenuFor::Tab(tab.id);
        self.pointer.submenu = false;
        self.pointer.menu = Some(at);
    }

    /// A sidebar row's right-click menu, without selecting it: its tab's
    /// where the tab is the shown session's, else the row's own. Its close
    /// ends that row alone; closing the session is its heading's to offer.
    pub fn open_row_menu(&mut self, row: RowTarget, key: SessionKey, at: rune::PointerPress) {
        if let RowTarget::Tab(id) = row
            && let Some(index) = self.tab_index(id)
        {
            return self.open_tab_menu(index, at);
        }
        self.pointer.menu_for = MenuFor::Row(row, key);
        self.pointer.submenu = false;
        self.pointer.menu = Some(at);
    }

    /// The right-click menu of a sidebar session, without selecting it.
    pub const fn open_session_menu(&mut self, key: SessionKey, at: rune::PointerPress) {
        self.pointer.menu_for = MenuFor::Session(key);
        self.pointer.submenu = false;
        self.pointer.menu = Some(at);
    }

    /// The open menu's entries, in order.
    pub(crate) fn context_entries(&self) -> Vec<MenuEntry> {
        match self.pointer.menu_for {
            MenuFor::Pane => self.pane_entries(),
            MenuFor::Tab(id) => self.tab_entries(id),
            MenuFor::Session(key) => self.session_entries(key),
            MenuFor::Row(row, key) => self.row_entries(row, key),
        }
    }

    fn row_entries(&self, row: RowTarget, key: SessionKey) -> Vec<MenuEntry> {
        let (action, locked) = match row {
            RowTarget::Tab(id) => match self.session_tab(key, id) {
                Some(tab) => (Shortcut::CloseTab, tab.locked),
                None => return Vec::new(),
            },
            RowTarget::Pane(_) => (Shortcut::CloseTerminal, false),
        };
        let session = |words: &str, pick| MenuRow::new(words, Pick::Session(pick, key));
        let close = MenuRow::new(title(action), Pick::CloseRow(row, key));
        vec![
            MenuEntry::Row(session("New Tab in Session", SessionPick::NewTab)),
            MenuEntry::Row(session("Rename Session…", SessionPick::Rename)),
            MenuEntry::Separator,
            // A locked tab refuses to close: say so before the press.
            MenuEntry::Row(close.danger().disabled(locked)),
        ]
    }

    fn pane_entries(&self) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        let mut last = None;
        for action in CONTEXT_MENU {
            if last.is_some_and(|g| g != group(action)) {
                entries.push(MenuEntry::Separator);
            }
            last = Some(group(action));
            let mut row = MenuRow::new(title(action), Pick::Command(action))
                .hint(self.features.keys.hint(action))
                .disabled(!self.pane_offers(action));
            row.danger = action.destructive();
            entries.push(MenuEntry::Row(row));
        }
        entries
    }

    /// Whether the pane menu's `action` has anything to act on, so a row
    /// that would do nothing reads as such before the press: Copy with
    /// nothing selected, a pane's arrangement with one pane in its tab, a
    /// split elsewhere with nowhere else to split to.
    fn pane_offers(&self, action: Shortcut) -> bool {
        let Some(shown) = self.shown_resource() else {
            // As the menu bar has it: nothing on screen, no pane commands.
            return matches!(action, Shortcut::Paste);
        };
        match action {
            Shortcut::Copy => self.copies(shown),
            Shortcut::CloseOtherPanes | Shortcut::ZoomPane | Shortcut::BreakPaneToTab => {
                // Zoomed, the way back is always there.
                self.connection.zoomed.is_some() || self.shares_its_tab(shown)
            }
            Shortcut::SplitOnHost => self.another_host_reachable(shown),
            _ => true,
        }
    }

    /// Whether Copy takes something: a document or host surface copies
    /// itself; a terminal copies its selection, as the menu found it.
    fn copies(&self, shown: &ResourceId) -> bool {
        self.document_text_key().is_some()
            || self.document_input_frame(shown).is_some()
            || self.pointer.selection
    }

    /// Whether `pane`'s tab holds another pane beside it.
    fn shares_its_tab(&self, pane: &ResourceId) -> bool {
        (self.connection.tabs.list.iter())
            .find(|tab| tab.resources.contains(pane))
            .is_some_and(|tab| tab.resources.len() > 1)
    }

    /// Whether a machine other than `pane`'s own is linked, as the split
    /// picker lists them (`split_host_items`).
    fn another_host_reachable(&self, pane: &ResourceId) -> bool {
        let Some(topology) = self.connection.topology.as_ref() else {
            return false;
        };
        let here = pane.host();
        here.is_some()
            || topology
                .reachable_satellites
                .iter()
                .any(|h| Some(h) != here)
    }

    /// The menu bar's menu that files `action` (`"Window"`): the family a
    /// group of its commands goes by.
    pub(crate) fn command_family(&self, action: Shortcut) -> Option<&'static str> {
        use super::menus::{Entry, MenuState, spec};
        let holds = |entry: &Entry| match entry {
            Entry::Item { action: a, .. } => *a == action,
            Entry::Submenu { items, .. } => items
                .iter()
                .any(|i| matches!(i, Entry::Item { action: a, .. } if *a == action)),
            Entry::Line => false,
        };
        spec(&self.features.keys, MenuState::default())
            .into_iter()
            .find(|(_, entry)| holds(entry))
            .and_then(|(place, _)| place.menu)
    }

    fn tab_entries(&self, id: [u8; 16]) -> Vec<MenuEntry> {
        let tabs = &self.connection.tabs.list;
        let Some(at) = tabs.iter().position(|tab| tab.id == id) else {
            return Vec::new();
        };
        let tab = &tabs[at];
        // A chord acts on the active tab, so only its rows show one.
        let hint = |action| {
            if tab.active {
                self.features.keys.hint(action)
            } else {
                String::new()
            }
        };
        let row =
            |words: &str, pick, action| MenuRow::new(words, Pick::Tab(pick, id)).hint(hint(action));
        let lock = if tab.locked { "Unlock Tab" } else { "Lock Tab" };
        let mut entries = vec![
            MenuEntry::Row(row("Rename Tab…", TabPick::Rename, Shortcut::RenameTab)),
            MenuEntry::Row(row(lock, TabPick::Lock, Shortcut::LockTab)),
        ];
        let sessions = self.move_targets(id);
        if !sessions.is_empty() {
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Submenu("Move to Session".to_owned(), sessions));
        }
        let others = tabs.len() < 2;
        let right = at + 1 >= tabs.len();
        let close = |words, pick, action| MenuEntry::Row(row(words, pick, action).danger());
        entries.extend([
            MenuEntry::Separator,
            close(
                title(Shortcut::CloseOtherTabs),
                TabPick::CloseOthers,
                Shortcut::CloseOtherTabs,
            )
            .disabled_if(others),
            close(
                title(Shortcut::CloseTabsToRight),
                TabPick::CloseRight,
                Shortcut::CloseTabsToRight,
            )
            .disabled_if(right),
            // A locked tab refuses to close: say so before the press.
            close(
                title(Shortcut::CloseTab),
                TabPick::Close,
                Shortcut::CloseTab,
            )
            .disabled_if(tab.locked),
        ]);
        entries
    }

    /// The other local sessions a tab can move to, in the sidebar's order.
    fn move_targets(&self, id: [u8; 16]) -> Vec<MenuRow> {
        let here = self.selected_key();
        (self.ordered_sessions().into_iter())
            .filter_map(|session| Some((session.key?, session.name.clone())))
            .filter(|(key, _)| Some(*key) != here)
            .map(|(key, name)| MenuRow::new(name, Pick::MoveTab(id, key)))
            .collect()
    }

    fn session_entries(&self, key: SessionKey) -> Vec<MenuEntry> {
        let keys: Vec<_> = (self.ordered_sessions().iter())
            .filter_map(|session| session.key)
            .collect();
        let Some(at) = keys.iter().position(|k| *k == key) else {
            return Vec::new();
        };
        let row = |words: &str, pick| MenuRow::new(words, Pick::Session(pick, key));
        let new_tab = row("New Tab in Session", SessionPick::NewTab);
        let rename = row("Rename Session…", SessionPick::Rename);
        let up = row("Move Up", SessionPick::MoveUp).disabled(at == 0);
        let down = row("Move Down", SessionPick::MoveDown).disabled(at + 1 >= keys.len());
        let close = row(title(Shortcut::CloseSession), SessionPick::Close).danger();
        let mut entries = vec![
            MenuEntry::Row(new_tab),
            MenuEntry::Row(rename),
            MenuEntry::Separator,
        ];
        if let Some(owner) = self.pin_authority() {
            let pinned = self.session_pinned(owner, key);
            let label = if pinned {
                "Unpin Session"
            } else {
                "Pin Session"
            };
            entries.push(MenuEntry::Row(row(label, SessionPick::Pin(owner, !pinned))));
        }
        entries.extend([
            MenuEntry::Row(up),
            MenuEntry::Row(down),
            MenuEntry::Separator,
            MenuEntry::Row(close),
        ]);
        entries
    }

    /// A row of the open menu.
    pub fn context_pick(&mut self, pick: Pick, tx: &mut Tx) {
        self.close_menu();
        match pick {
            Pick::Command(action) => self.context_command(action, tx),
            Pick::Tab(pick, id) => self.tab_pick(pick, id),
            Pick::MoveTab(id, to) => self.move_sidebar_tab(id, to),
            Pick::Session(pick, key) => self.session_pick(pick, key),
            Pick::CloseRow(RowTarget::Tab(id), key) => self.close_session_tab(key, id),
            Pick::CloseRow(RowTarget::Pane(id), _) => self.close_resource(ResourceId::local(id)),
        }
    }

    fn context_command(&mut self, action: Shortcut, tx: &mut Tx) {
        // Over a popup, only what its keys may do.
        match self.modal() {
            Some(modal @ crate::desk::input::Modal::Popup) => self.modal_command(modal, action, tx),
            _ => self.shortcut(action, tx),
        }
    }

    fn tab_pick(&mut self, pick: TabPick, id: [u8; 16]) {
        match pick {
            TabPick::Rename => self.rename_tab_id(id),
            TabPick::Lock => self.toggle_lock_of(id),
            TabPick::CloseOthers => self.close_other_tabs(Some(id)),
            TabPick::CloseRight => self.close_tabs_to_right(Some(id)),
            TabPick::Close => self.close_tab_id(id),
        }
    }

    /// Rename the session `key`, by the name it has now.
    fn rename_session_key(&mut self, key: SessionKey) {
        let topology = self.connection.topology.as_ref();
        let name = topology
            .and_then(|t| t.session_keyed(&key))
            .map(|s| s.name.clone());
        if let Some(name) = name {
            self.rename_session(key, &name);
        }
    }

    fn session_pick(&mut self, pick: SessionPick, key: SessionKey) {
        match pick {
            SessionPick::NewTab => self.new_terminal_in_session(key),
            SessionPick::Pin(owner, pinned) => self.set_session_pin(owner, key, pinned),
            SessionPick::Rename => self.rename_session_key(key),
            SessionPick::MoveUp => self.step_session_order(key, -1),
            SessionPick::MoveDown => self.step_session_order(key, 1),
            SessionPick::Close => self.close_session_key(key),
        }
    }
}

impl MenuEntry {
    /// A row disabled when `off`; other entries as they are.
    fn disabled_if(self, off: bool) -> Self {
        match self {
            Self::Row(row) => Self::Row(row.disabled(off)),
            other => other,
        }
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
