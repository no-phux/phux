//! The pages a swipe can take away, and which way each goes.

use super::super::super::Desk;
use super::super::navigation::Page;

/// Which way a page leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Leftward, back to the edge a drawer came from.
    Left,
    /// Downward, as a sheet lowers.
    Down,
    /// Rightward from the left edge, a level back out.
    Back,
}

impl Way {
    /// Travel toward leaving, from the finger's travel.
    pub(super) fn along(self, [dx, dy]: [f32; 2]) -> f32 {
        match self {
            Self::Left => -dx,
            Self::Down => dy,
            Self::Back => dx,
        }
    }

    /// Travel on the other axis.
    pub(super) const fn across(self, [dx, dy]: [f32; 2]) -> f32 {
        match self {
            Self::Left | Self::Back => dy,
            Self::Down => dx,
        }
    }

    /// The page's shift for `travel` toward leaving.
    pub(super) fn shift(self, travel: f32) -> [f32; 2] {
        match self {
            Self::Left => [-travel, 0.0],
            Self::Down => [0.0, travel],
            Self::Back => [travel, 0.0],
        }
    }
}

/// A sheet resting on the bottom edge above the key bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bottom {
    /// The desktop-hosted phone's Machines.
    Machines,
    /// What's new.
    News,
    /// Renaming a tab or session.
    Rename,
}

impl Bottom {
    /// The sheet's key.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Machines => "machines",
            Self::News => "news",
            Self::Rename => "rename",
        }
    }

    /// Its scrolling body's key.
    pub const fn body(self) -> &'static str {
        match self {
            Self::Machines => "machines-body",
            Self::News => "news-body",
            Self::Rename => "rename-body",
        }
    }

    const fn field(self) -> &'static [&'static str] {
        match self {
            Self::Machines => &["machine-field"],
            Self::News => &[],
            Self::Rename => &["rename-field"],
        }
    }

    /// The field the keyboard types into while it does: the sheet keeps
    /// it in view as the room above the keyboard changes.
    pub fn typing(self, desk: &Desk) -> Option<&'static str> {
        let focused = match self {
            Self::Machines => desk.machines.field.focused,
            Self::News => false,
            Self::Rename => desk.connection.tabs.rename_field.focused,
        };
        self.field().first().copied().filter(|_| focused)
    }
}

/// The page on top that a swipe can take away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Away {
    /// The Sessions drawer.
    Sessions,
    /// Terminal actions or the session switcher.
    Sheet(Page),
    Inbox,
    Palette,
    Settings,
    Bottom(Bottom),
}

impl Away {
    pub const fn way(self) -> Way {
        match self {
            Self::Sessions => Way::Left,
            Self::Sheet(_) | Self::Inbox | Self::Palette | Self::Bottom(_) => Way::Down,
            Self::Settings => Way::Back,
        }
    }

    /// The page's list, whose own scrolling a swipe down it defers to
    /// unless it is at its top.
    pub(super) const fn list(self) -> Option<&'static str> {
        match self {
            Self::Sheet(Page::Actions) => Some("phone-actions-list"),
            Self::Inbox => Some("inbox-scroll"),
            Self::Palette => Some("palette-scroll"),
            Self::Bottom(sheet) => Some(sheet.body()),
            Self::Sessions | Self::Sheet(_) | Self::Settings => None,
        }
    }

    /// This page's mark on its list's report, so a report another page's
    /// list left behind never counts for this one.
    pub(super) const fn tag(self) -> f32 {
        match self {
            Self::Sessions => 1.0,
            Self::Sheet(Page::Sessions) => 2.0,
            Self::Sheet(Page::Actions) => 3.0,
            Self::Sheet(Page::Switcher) => 4.0,
            Self::Inbox => 5.0,
            Self::Palette => 6.0,
            Self::Settings => 7.0,
            Self::Bottom(Bottom::Machines) => 8.0,
            Self::Bottom(Bottom::News) => 9.0,
            Self::Bottom(Bottom::Rename) => 10.0,
        }
    }
}
