//! Back-to-front surface order, shared by composition and input ownership.
//!
//! Settings and the theme palette may deliberately nest.

use super::Desk;
use super::input::Modal;

/// Only floating surfaces belong here. In-pane find, confirmation and the
/// onboarding stage keep their own layout and are considered below these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    PhoneNavigation,
    /// The Sessions drawer a finger is pulling in from the left edge:
    /// painted where the open drawer is, never the keyboard's owner.
    PhonePull,
    Inbox,
    Galaxy,
    Settings,
    Machines,
    News,
    /// macOS permissions, over the panes (Manage Permissions). Onboarding
    /// draws the same sheet in its own stage.
    Grant,
    Popup,
    /// A feature's sheet (`features::sheet`), above terminal popups it may control.
    FeatureSheet,
    Rename,
    Palette,
    Chief,
    /// A terminal's or a tab's context menu at the pointer.
    ContextMenu,
    /// The toast region: painted, but never the keyboard's owner.
    Toasts,
    /// Exact local-owner archived recipe review, above other input surfaces.
    RawRelaunch,
}

impl Surface {
    /// The input owner this surface is, if any: toasts never take the
    /// keyboard from the terminal.
    pub(super) const fn modal(self) -> Option<Modal> {
        Some(match self {
            Self::PhoneNavigation => Modal::PhoneNavigation,
            Self::Inbox => Modal::Inbox,
            Self::Galaxy => Modal::Galaxy,
            Self::Settings => Modal::Settings,
            Self::Machines => Modal::Machines,
            Self::News => Modal::News,
            Self::Grant => Modal::Grant,
            Self::FeatureSheet => Modal::FeatureSheet,
            Self::Popup => Modal::Popup,
            Self::Rename => Modal::Rename,
            Self::Palette => Modal::Palette,
            Self::Chief => Modal::Chief,
            Self::ContextMenu => Modal::ContextMenu,
            Self::RawRelaunch => Modal::RawRelaunch,
            Self::Toasts | Self::PhonePull => return None,
        })
    }
}

impl Desk {
    /// Active surfaces in their paint order. The last one owns input; phone
    /// Settings is a page in the stage, below its floating navigation.
    pub fn surfaces(&self) -> impl DoubleEndedIterator<Item = Surface> {
        [
            (self.phone.is_some() && self.settings_open).then_some(Surface::Settings),
            self.phone_page()
                .map(|_| Surface::PhoneNavigation)
                .or_else(|| self.phone_pulling().then_some(Surface::PhonePull)),
            self.inbox.open.then_some(Surface::Inbox),
            (self.galaxy.open && (self.phone.is_none() || !self.settings_open))
                .then_some(Surface::Galaxy),
            (self.phone.is_none() && self.settings_open).then_some(Surface::Settings),
            self.machines.open.then_some(Surface::Machines),
            self.news.open.then_some(Surface::News),
            (self.onboarding.grant_sheet && !self.onboarding.open).then_some(Surface::Grant),
            self.connection.popup.command().map(|_| Surface::Popup),
            crate::features::sheet_open(self).then_some(Surface::FeatureSheet),
            self.connection
                .tabs
                .renaming
                .as_ref()
                .map(|_| Surface::Rename),
            self.palette_open.then_some(Surface::Palette),
            self.chief.open.then_some(Surface::Chief),
            self.toasts_surface(),
            self.pointer.menu.map(|_| Surface::ContextMenu),
            self.raw_relaunch.open().then_some(Surface::RawRelaunch),
        ]
        .into_iter()
        .flatten()
    }

    /// The toast region's surface while any toast shows: painted above the
    /// panes and under a context menu, never the keyboard's owner. The
    /// inbox's footer says the front one instead while the drawer is open.
    pub fn toasts_surface(&self) -> Option<Surface> {
        (!self.toasts().is_empty() && !self.inbox.open).then_some(Surface::Toasts)
    }

    pub(super) fn foreground(&self) -> Option<Modal> {
        let surface = self.surfaces().rev().find(|s| s.modal().is_some())?;
        // A popup asks inside its own box, above its terminal, not behind it.
        if surface == Surface::Popup && self.pending.is_some() {
            return Some(Modal::Confirm);
        }
        surface.modal()
    }
}

#[cfg(test)]
mod tests;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
pub(crate) use tests::feature_over_popup;
