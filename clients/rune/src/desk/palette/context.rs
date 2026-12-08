//! The right-click menus over a tab and a pane.

use rune::Tx;

use crate::desk::Desk;
use crate::keys::Shortcut;

/// What right-clicking a tab offers, in order.
pub(crate) const TAB_MENU: [Shortcut; 3] =
    [Shortcut::LockTab, Shortcut::RenameTab, Shortcut::CloseTab];

/// What right-clicking a pane offers, in order.
pub(crate) const CONTEXT_MENU: [Shortcut; 9] = [
    Shortcut::Copy,
    Shortcut::Paste,
    Shortcut::Screenshot,
    Shortcut::SelectAll,
    Shortcut::Find,
    Shortcut::SplitRight,
    Shortcut::SplitDown,
    Shortcut::SplitOnHost,
    Shortcut::CloseTerminal,
];

impl Desk {
    pub const fn close_menu(&mut self) {
        self.pointer.menu = None;
        self.pointer.tab_menu = false;
    }

    /// The right-click menu of the tab at `index`, which it selects first so
    /// the rows act on the active tab.
    pub fn open_tab_menu(&mut self, index: usize, at: rune::PointerPress) {
        self.select_tab(index);
        self.pointer.menu = Some(at);
        self.pointer.tab_menu = true;
    }

    /// A row of the context menu.
    pub fn context_pick(&mut self, action: Shortcut, tx: &mut Tx) {
        self.close_menu();
        // Over a popup, only what its keys may do.
        match self.modal() {
            Some(modal @ crate::desk::input::Modal::Popup) => self.modal_command(modal, action, tx),
            _ => self.shortcut(action, tx),
        }
    }

    /// A menu pick: the same rule as the chord.
    pub(crate) fn menu_command(&mut self, action: Shortcut, tx: &mut Tx) {
        match self.modal() {
            Some(modal) => self.modal_command(modal, action, tx),
            None => self.shortcut(action, tx),
        }
    }
}
