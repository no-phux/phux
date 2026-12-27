//! The chrome's layout table: component widths and heights the token
//! schema has no role for (`layout` names only the phone column and
//! the reader measure). One table, owned here, so a size is decided once.

use phux_design::tokens::SPACE;

/// How large the overlays are.
pub(crate) struct Overlay {
    /// Where the palette sits under the window's top: clear of the title
    /// bar, or in a short window this share of its height, never closer
    /// than the least.
    pub(crate) palette_top: f32,
    /// The inbox drawer.
    pub(crate) drawer_w: f32,
    /// A centred message's widest line, as an empty state says it.
    pub(crate) words_w: f32,
    /// Every member of the notification stack: a toast, a question, an
    /// update.
    pub(crate) toast_w: f32,
    /// The most of the window a held link takes before it scrolls.
    pub(crate) link_h: f32,
    /// What a kit menu row adds around its label and chord: the list's
    /// inset on both sides and the row's leading and trailing padding.
    /// Mirrors `rune_kit::overlays::menu` (`.padding(2)` on a context list, `.pl(12)
    /// .pr(6)` on a row); a kit change moves it.
    pub(crate) menu_row_chrome: f32,
}

pub(crate) const OVERLAY: Overlay = Overlay {
    palette_top: 96.0,
    drawer_w: 400.0,
    words_w: 340.0,
    toast_w: 420.0,
    link_h: 160.0,
    menu_row_chrome: 2.0 * SPACE.s0_5 + SPACE.s3 + 6.0,
};

/// How wide a modal sheet is: one scale, so two sheets of the same kind
/// never differ by a few points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetWidth {
    /// A list or a short form: Machines, What's new, permissions.
    Compact,
    /// Long reading, or a rail beside its detail: Settings, a raw recipe.
    Wide,
    /// Two panes of reading side by side: Changes' files beside the diff.
    Split,
}

impl SheetWidth {
    /// The most the sheet takes; a narrower window gives it less.
    pub(crate) const fn max(self) -> f32 {
        match self {
            Self::Compact => 440.0,
            Self::Wide => 840.0,
            Self::Split => 940.0,
        }
    }
}

/// Where every desktop sheet sits and how tall it grows.
pub(crate) struct Sheet {
    /// The room above a sheet when the window has it: the palette's drop,
    /// so every modal starts on one line.
    pub(crate) top: f32,
    /// The tallest a sheet grows before its body scrolls.
    pub(crate) max_h: f32,
}

pub(crate) const SHEET: Sheet = Sheet {
    top: OVERLAY.palette_top,
    max_h: 620.0,
};

/// The changes sheet.
pub(crate) struct Changes {
    pub(crate) list_w: f32,
    /// The files and the diff each scroll inside this.
    pub(crate) body_h: f32,
}

pub(crate) const CHANGES: Changes = Changes {
    list_w: 290.0,
    body_h: 440.0,
};

/// The machines sheet.
pub(crate) struct Machines {
    /// What a row's swatches and checklist indent by: past its colour dot.
    pub(crate) nested: f32,
}

pub(crate) const MACHINES: Machines = Machines { nested: 40.0 };

/// Settings (840×600 with a rail).
pub(crate) struct Settings {
    /// Where a phone row's title wraps above its value.
    pub(crate) phone_title_min: f32,
    pub(crate) phone_value_max: f32,
}

pub(crate) const SETTINGS: Settings = Settings {
    phone_title_min: 100.0,
    phone_value_max: 140.0,
};

/// Widths a Settings link row's value keeps.
pub(crate) struct SettingsLink {
    pub(crate) value_max: f32,
    pub(crate) phone_value_max: f32,
}

pub(crate) const SETTINGS_LINK: SettingsLink = SettingsLink {
    value_max: 120.0,
    phone_value_max: 140.0,
};

/// The status surfaces: placeholders, notices and banners.
pub(crate) struct Status {
    /// An indeterminate wait bar's width.
    pub(crate) progress_w: f32,
    /// A placeholder's measure: its title, words and actions.
    pub(crate) placeholder_w: f32,
    /// The reconnect banner, and the same with an update in it.
    pub(crate) banner_w: f32,
    /// A phone's message measure: comfortable lines on a 393-point screen,
    /// the whole width less margins on a 320-point one.
    pub(crate) phone_measure: f32,
}

pub(crate) const STATUS: Status = Status {
    progress_w: SPACE.s16 * 3.0,
    placeholder_w: SPACE.s16 * 8.0,
    banner_w: SPACE.s16 * 7.0,
    phone_measure: SPACE.s10 * 7.5,
};

/// The phone's own components.
pub(crate) struct Phone {
    /// A terminal tab's pill: two of the grid's largest steps, so a long
    /// name truncates.
    pub(crate) tab_max_w: f32,
    /// The minimap: a phone screen's 3:2 thumbnail on the 4-point grid.
    pub(crate) minimap: (f32, f32),
    /// The text scale from which a page's title sits on its own line under
    /// Done: the iOS accessibility sizes (`AccessibilityM` and up).
    pub(crate) stacked_title_scale: f32,
    /// A long-press menu: about a system context menu's width, narrower on
    /// a small phone's column.
    pub(crate) menu_w: f32,
}

pub(crate) const PHONE: Phone = Phone {
    tab_max_w: SPACE.s16 * 2.0,
    minimap: (SPACE.s12, SPACE.s8),
    stacked_title_scale: 1.4,
    menu_w: SPACE.s16 * 4.0,
};
