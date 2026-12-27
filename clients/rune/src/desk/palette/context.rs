//! The right-click menus over a pane, a tab and a sidebar session: what
//! each offers, in order, and what a pick does. `ui/palette/menu.rs` draws
//! them with the kit's `context_menu`.

use phux_protocol::ids::ResourceId;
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
}

/// What a menu row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// A command, as its chord would run it.
    Command(Shortcut),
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
        self.pointer.selection = false;
    }

    /// The right-click menu over the shown pane. Whether there is a
    /// selection for its Copy is read once, here: the menu draws every
    /// frame it is open, and the read copies the whole selection out.
    pub fn open_pane_menu(&mut self, at: rune::PointerPress) {
        use crate::desk::input::selection::Selected;
        self.pointer.selection = !matches!(self.selected(), Selected::Nothing);
        self.pointer.menu_for = MenuFor::Pane;
        self.pointer.menu = Some(at);
    }

    /// The open menu's entries, in order.
    pub(crate) fn context_entries(&self) -> Vec<MenuEntry> {
        match self.pointer.menu_for {
            MenuFor::Pane => self.pane_entries(),
        }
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

    /// A row of the open menu.
    pub fn context_pick(&mut self, pick: Pick, tx: &mut Tx) {
        self.close_menu();
        match pick {
            Pick::Command(action) => self.context_command(action, tx),
        }
    }

    fn context_command(&mut self, action: Shortcut, tx: &mut Tx) {
        self.shortcut(action, tx);
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
