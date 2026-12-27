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
    /// The macOS permissions sheet over the panes.
    Grant,
    /// A feature's sheet over the panes (Changes): it takes its own keys.
    FeatureSheet,
    Settings,
    Rename,
    Palette,
    /// The chief of staff's composer: its field owns typing and paste.
    Chief,
    Onboarding,
    FindField,
    /// A feature's own field inside its pane (the OpenCode composer and its
    /// docks): it owns typing and paste, as the find field does.
    FeatureField,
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
            Self::FindField | Self::FeatureField => !matches!(
                action,
                Shortcut::Copy | Shortcut::Paste | Shortcut::SelectAll | Shortcut::Screenshot
            ),
            Self::Palette => matches!(action, Shortcut::Palette),
            Self::Popup => matches!(
                action,
                Shortcut::Copy | Shortcut::Paste | Shortcut::Screenshot | Shortcut::CloseTerminal
            ),
            Self::Onboarding => matches!(action, Shortcut::Palette) || action.works_over_sheets(),
            Self::Settings => {
                matches!(
                    action,
                    Shortcut::Find | Shortcut::CloseTerminal | Shortcut::CloseTab
                ) || action.works_over_sheets()
            }
            Self::Inbox | Self::Galaxy => action.works_over_sheets(),
            Self::ContextMenu
            | Self::Machines
            | Self::News
            | Self::Grant
            | Self::FeatureSheet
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
        !matches!(
            self,
            Self::FindField | Self::FeatureField | Self::Confirm | Self::Popup
        )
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

impl Desk {
    /// Whether something covers the panes. Find and a question live inside the
    /// pane: they block navigation, but the terminal shows and takes a finger.
    pub fn is_covered(&self) -> bool {
        self.modal().is_some_and(Modal::takes_pointer)
    }

    /// What has the keyboard instead of the terminal, if anything: the one
    /// rule for keys, the input method and the IME's anchor in the grid.
    pub fn modal(&self) -> Option<Modal> {
        self.foreground().or_else(|| {
            [
                // A question outranks the field: the bar says what its keys do.
                (self.pending.is_some(), Modal::Confirm),
                (
                    self.phone.as_ref().is_some_and(|phone| phone.picker),
                    Modal::PhonePicker,
                ),
                // The migration's agent pane beside it takes typing.
                (
                    self.onboarding.open && !self.onboarding.migrating(),
                    Modal::Onboarding,
                ),
                (self.connection.find_query.focused, Modal::FindField),
                (crate::features::owns_keys(self), Modal::FeatureField),
            ]
            .into_iter()
            .find_map(|(open, modal)| open.then_some(modal))
        })
    }
}
