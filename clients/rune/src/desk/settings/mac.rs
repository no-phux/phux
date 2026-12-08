//! The Mac's own choices: the quick terminal kept out of captures and the
//! menu bar icon. Saved like any other setting; `[rune]` wins.

use phux_config_core::RuneCfg;
use rune::prefs::Prefs;

use super::super::Desk;

const PRIVATE: &str = "quick_terminal_private";
const MENU_BAR_ICON: &str = "menu_bar_icon";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacSettings {
    /// The quick terminal is kept out of screen sharing and screenshots.
    pub quick_terminal_private: bool,
    /// An icon in the menu bar counts what waits on you.
    pub menu_bar_icon: bool,
}

impl MacSettings {
    pub(super) fn load(prefs: &Prefs) -> Self {
        Self {
            quick_terminal_private: prefs.get(PRIVATE).unwrap_or(true),
            menu_bar_icon: prefs.get(MENU_BAR_ICON).unwrap_or(false),
        }
    }

    pub(super) fn over(self, file: &RuneCfg) -> Self {
        Self {
            quick_terminal_private: file
                .quick_terminal_private
                .unwrap_or(self.quick_terminal_private),
            menu_bar_icon: file.menu_bar_icon.unwrap_or(self.menu_bar_icon),
        }
    }

    /// These choices in a `[rune]` table, each only when it isn't its
    /// default, so the table still loads in a phux that predates them.
    pub(super) fn table(self, table: &mut RuneCfg) {
        table.quick_terminal_private = (!self.quick_terminal_private).then_some(false);
        table.menu_bar_icon = self.menu_bar_icon.then_some(true);
    }
}

impl Desk {
    pub fn toggle_quick_terminal_private(&mut self) {
        if self.file_managed(self.file.quick_terminal_private.is_some()) {
            return;
        }
        let private = !self.settings.mac.quick_terminal_private;
        self.settings.mac.quick_terminal_private = private;
        let _ = self.prefs.set(PRIVATE, &private);
        self.keep_quick_private();
    }

    pub fn toggle_menu_bar_icon(&mut self) {
        if self.file_managed(self.file.menu_bar_icon.is_some()) {
            return;
        }
        let on = !self.settings.mac.menu_bar_icon;
        self.settings.mac.menu_bar_icon = on;
        let _ = self.prefs.set(MENU_BAR_ICON, &on);
    }
}
