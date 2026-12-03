//! Shared input ownership policy, including phone-only surfaces. Rune's
//! pointer modal and the app's keyboard/IME/paste gate must agree.

use crate::desk::Desk;
use crate::keys::Shortcut;

/// What has the keyboard instead of the terminal, in the order they claim it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    ContextMenu,
    Inbox,
    /// The open galaxy view.
    Galaxy,
    Machines,
    News,
    Changes,
    Settings,
    Rename,
    Palette,
    /// The chief of staff's composer: its field owns typing and paste.
    Chief,
    Onboarding,
    FindField,
    Confirm,
    /// Full exact-recipe review: owns pointer, typing and paste.
    RawRelaunch,
    /// A popup's command: typing is its own, and few commands reach past it.
    Popup,
    PhonePicker,
    PhoneNavigation,
}

impl Modal {
    /// Whether a command, by chord or menu pick, may run while this has the
    /// keyboard. The find field leaves the shown terminal in view; a sheet
    /// hides what a command would touch.
    pub(in crate::desk) const fn allows(self, action: Shortcut) -> bool {
        match self {
            // Rune owns editing the field. Extended clipboard chords now
            // reach the app too; they must never address the terminal behind it.
            Self::FindField => !matches!(
                action,
                Shortcut::Copy | Shortcut::Paste | Shortcut::SelectAll | Shortcut::Screenshot
            ),
            Self::Palette => matches!(action, Shortcut::Palette),
            Self::Popup => matches!(
                action,
                Shortcut::Copy | Shortcut::Paste | Shortcut::Screenshot | Shortcut::CloseTerminal
            ),
            Self::Onboarding => matches!(action, Shortcut::Palette) || action.works_over_sheets(),
            Self::Settings => matches!(action, Shortcut::Find) || action.works_over_sheets(),
            Self::Inbox | Self::Galaxy => action.works_over_sheets(),
            Self::ContextMenu
            | Self::Machines
            | Self::News
            | Self::Changes
            | Self::Rename
            | Self::Chief
            | Self::Confirm
            | Self::RawRelaunch
            | Self::PhoneNavigation
            | Self::PhonePicker => false,
        }
    }

    /// Whether this covers the panes as a Rune modal, which drops any held
    /// press without its release. Find and confirmation live inside a pane,
    /// and a popup is one.
    pub(in crate::desk) const fn takes_pointer(self) -> bool {
        !matches!(self, Self::FindField | Self::Confirm | Self::Popup)
    }
}

impl Desk {
    /// Escape and Enter over the galaxy.
    pub(in crate::desk) fn navigation_sheet_key(
        &mut self,
        modal: Modal,
        event: &rune::KeyEvent,
    ) -> bool {
        if modal != Modal::Galaxy {
            return false;
        }
        match event.key {
            rune::Key::Escape => self.close_galaxy(),
            rune::Key::Enter => self.open_picked(),
            _ => return false,
        }
        true
    }
}
