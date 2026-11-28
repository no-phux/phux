//! Back-to-front surface order, shared by composition and input ownership.
//!
//! Settings and the theme palette may deliberately nest. Playground scenes,
//! in contrast, share one active slot rather than competing open flags.

use super::Desk;
use super::input::Modal;
use super::scene_host::FleetScene;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playground {
    Galaxy,
    Reef,
    Pitch,
    Kitchen,
    PitLane,
    Hive,
}

/// A playground view's row: what has the keyboard while it is open, and
/// the Desk's ways in, out and through it.
#[derive(Clone, Copy)]
pub struct Scene {
    pub playground: Playground,
    pub modal: Modal,
    pub toggle: fn(&mut Desk),
    pub close: fn(&mut Desk),
    /// Escape: lets go of a pick first, then closes.
    pub escape: fn(&mut Desk),
    /// Return: opens the pick.
    pub enter: fn(&mut Desk),
    tick: fn(&mut Desk, &mut rune::Tx) -> bool,
}

impl Scene {
    const fn fleet<S: FleetScene>(modal: Modal) -> Self {
        Self {
            playground: S::PLAYGROUND,
            modal,
            toggle: Desk::toggle_scene::<S>,
            close: Desk::close_scene::<S>,
            escape: Desk::scene_escape::<S>,
            enter: Desk::open_scene_pick::<S>,
            tick: Desk::tick_scene::<S>,
        }
    }
}

impl Playground {
    /// Every playground view, in the enum's order. A new view is one more row.
    pub const ALL: [Scene; 6] = [
        Scene {
            playground: Self::Galaxy,
            modal: Modal::Galaxy,
            toggle: Desk::toggle_galaxy,
            close: Desk::close_galaxy,
            escape: Desk::close_galaxy,
            enter: Desk::open_picked,
            tick: Desk::tick_galaxy,
        },
        Scene::fleet::<crate::reef::Reef>(Modal::Reef),
        Scene::fleet::<crate::pitch::Pitch>(Modal::Pitch),
        Scene::fleet::<crate::kitchen::Kitchen>(Modal::Kitchen),
        Scene::fleet::<crate::pitlane::PitLane>(Modal::PitLane),
        Scene::fleet::<crate::hive::Hive>(Modal::Hive),
    ];

    /// This view's row.
    pub fn scene(self) -> Scene {
        Self::ALL[self as usize]
    }
}

/// Only floating surfaces belong here. In-pane find, confirmation and the
/// onboarding stage keep their own layout and are considered below these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    PhoneNavigation,
    /// The Sessions drawer a finger is pulling in from the left edge:
    /// painted where the open drawer is, never the keyboard's owner.
    PhonePull,
    Inbox,
    Playground(Playground),
    Settings,
    Machines,
    News,
    Changes,
    Popup,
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
    pub(super) fn modal(self) -> Option<Modal> {
        Some(match self {
            Self::PhoneNavigation => Modal::PhoneNavigation,
            Self::Inbox => Modal::Inbox,
            Self::Playground(scene) => scene.scene().modal,
            Self::Settings => Modal::Settings,
            Self::Machines => Modal::Machines,
            Self::News => Modal::News,
            Self::Changes => Modal::Changes,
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
    pub(super) fn tick_playground(&mut self, tx: &mut rune::Tx) -> bool {
        self.playground
            .is_some_and(|scene| (scene.scene().tick)(self, tx))
    }

    /// Active surfaces in their paint order. The last one owns input; phone
    /// Settings is a page in the stage, below its floating navigation.
    pub fn surfaces(&self) -> impl DoubleEndedIterator<Item = Surface> {
        [
            (self.phone.is_some() && self.settings_open).then_some(Surface::Settings),
            self.phone_page()
                .map(|_| Surface::PhoneNavigation)
                .or_else(|| self.phone_pulling().then_some(Surface::PhonePull)),
            self.inbox.open.then_some(Surface::Inbox),
            self.playground
                .filter(|_| self.phone.is_none() || !self.settings_open)
                .map(Surface::Playground),
            (self.phone.is_none() && self.settings_open).then_some(Surface::Settings),
            self.machines.open.then_some(Surface::Machines),
            self.news.open.then_some(Surface::News),
            self.connection.changes.open.then_some(Surface::Changes),
            self.connection.popup.command().map(|_| Surface::Popup),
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

    pub(super) fn close_playground(&mut self, scene: Playground) {
        if self.playground == Some(scene) {
            self.playground = None;
        }
    }
}

#[cfg(test)]
mod tests;
