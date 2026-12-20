//! The chrome's layout table: component widths and heights the token
//! schema has no role for (`layout` names only the phone column and
//! the reader measure). One table, owned here, so a size is decided once.

use phux_design::tokens::{LAYOUT, SPACE};

/// The sidebar's width when it follows the window: this share of it,
/// never narrower or wider than the two bounds.
const SIDEBAR_SHARE: f32 = 0.24;
const SIDEBAR_FOLLOWS: (f32, f32) = (208.0, 264.0);
/// The widths `[rune] sidebar-width` and the dragged edge are held to.
pub(crate) const SIDEBAR_SET: (f32, f32) = (160.0, 480.0);
/// The sidebar edge's grip: how wide a strip, centred on the edge, takes
/// the pointer. Half over the rail, half over the stage, so the rail's
/// own scroller keeps its strip.
pub(crate) const SIDEBAR_EDGE: f32 = 6.0;

/// Right margin needed for the sizing note and lock button, stacked or inline.
pub(crate) const SIZING_NOTE_STACKED: f32 = 128.0;
pub(crate) const SIZING_NOTE_INLINE: f32 = 256.0;

/// The sidebar's width: `set` (`[rune] sidebar-width`) when there is one.
/// Otherwise keep the rail compact in a narrow window and give readable
/// names more room in a wide one, rounded to the four-point grid of its
/// insets.
pub(crate) fn sidebar_width(window: f32, set: Option<f32>) -> f32 {
    if let Some(width) = set {
        return width.clamp(SIDEBAR_SET.0, SIDEBAR_SET.1);
    }
    if window <= 0.0 {
        return SPACE.sidebar_w;
    }
    let grid = SPACE.s1;
    let width = (window * SIDEBAR_SHARE / grid).round() * grid;
    width.clamp(SIDEBAR_FOLLOWS.0, SIDEBAR_FOLLOWS.1)
}

/// How large the overlays are.
pub(crate) struct Overlay {
    /// The command palette; the phone column's measure.
    pub(crate) palette_w: f32,
    /// The most of the palette's width a row's trailing words may take, so
    /// a long host or cwd detail never squeezes its title to nothing.
    pub(crate) palette_detail_share: f32,
    /// Where the palette sits under the window's top: clear of the title
    /// bar, or in a short window this share of its height, never closer
    /// than the least.
    pub(crate) palette_top: f32,
    pub(crate) palette_top_share: f32,
    pub(crate) palette_top_min: f32,
    /// The palette's field row: room for the query, a chip and a count.
    pub(crate) palette_header_h: f32,
    /// The path picker, narrower, at the cursor.
    pub(crate) paths_w: f32,
    pub(crate) paths_h: f32,
    /// How tall the palette's rows may grow before they scroll: the list's
    /// insets and eleven and a half 32 pt rows. The palette moves it up to
    /// the middle of the row it ends in, past whatever headings took, so
    /// half a row says more lies below.
    pub(crate) palette_rows_h: f32,
    pub(crate) paths_rows_h: f32,
    /// The inbox drawer.
    pub(crate) drawer_w: f32,
    /// A centred message's widest line, as an empty state says it.
    pub(crate) words_w: f32,
    pub(crate) find_w: f32,
    pub(crate) find_min_w: f32,
    /// Below this width the query gets a line of its own.
    pub(crate) find_inline_w: f32,
    /// Every member of the notification stack: a toast, a question, an
    /// update.
    pub(crate) toast_w: f32,
    /// The share of the window the popup takes, each way.
    pub(crate) popup_share: f32,
    /// The chief's composer field: room for a dictated paragraph.
    pub(crate) chief_field_h: f32,
    /// The most of the window a held link takes before it scrolls.
    pub(crate) link_h: f32,
    /// What a kit menu row adds around its label and chord: the list's
    /// inset on both sides and the row's leading and trailing padding.
    /// Mirrors `rune_kit::overlays::menu` (`.padding(2)` on a context list, `.pl(12)
    /// .pr(6)` on a row); a kit change moves it.
    pub(crate) menu_row_chrome: f32,
}

pub(crate) const OVERLAY: Overlay = Overlay {
    palette_w: LAYOUT.content_max.phone_column,
    palette_detail_share: 0.48,
    palette_top: 96.0,
    palette_top_share: 0.18,
    palette_top_min: SPACE.s6,
    palette_header_h: SPACE.s12 + SPACE.s1,
    paths_w: 460.0,
    paths_h: 340.0,
    palette_rows_h: 2.0 * SPACE.s2 + 11.5 * SPACE.s8,
    paths_rows_h: 240.0,
    drawer_w: 400.0,
    words_w: 340.0,
    find_w: 340.0,
    find_min_w: 160.0,
    find_inline_w: 240.0,
    toast_w: 420.0,
    popup_share: 0.8,
    chief_field_h: 96.0,
    link_h: 160.0,
    menu_row_chrome: 2.0 * SPACE.s0_5 + SPACE.s3 + 6.0,
};

/// How wide a modal sheet is: one scale, so two sheets of the same kind
/// never differ by a few points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SheetWidth {
    /// A list or a short form: Machines, What's new, permissions.
    Compact,
    /// The phone column's measure: the chief's composer.
    Column,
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
            Self::Column => LAYOUT.content_max.phone_column,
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

/// The pairing panel.
pub(crate) struct Pair {
    /// The QR plate's side: large enough for a phone camera at arm's length.
    pub(crate) qr: f32,
    /// The narrowest the code's copy column gets before it wraps under the QR.
    pub(crate) side_min: f32,
}

pub(crate) const PAIR: Pair = Pair {
    qr: 200.0,
    side_min: 180.0,
};

/// The machines sheet.
pub(crate) struct Machines {
    /// What a row's swatches and checklist indent by: past its colour dot.
    pub(crate) nested: f32,
}

pub(crate) const MACHINES: Machines = Machines { nested: 40.0 };

/// Settings (840×600 with a rail).
pub(crate) struct Settings {
    pub(crate) sheet_h: f32,
    pub(crate) rail_w: f32,
    /// Where a phone row's title wraps above its value.
    pub(crate) phone_title_min: f32,
    pub(crate) phone_value_max: f32,
}

pub(crate) const SETTINGS: Settings = Settings {
    sheet_h: 600.0,
    rail_w: 190.0,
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

/// The shortcut recorder: room for a chord's caps.
pub(crate) struct Recorder {
    pub(crate) recorder_w: f32,
}

pub(crate) const RECORDER: Recorder = Recorder { recorder_w: 150.0 };

/// The title bar's lane.
pub(crate) struct Titlebar {
    /// How much of the lane what is on screen (the session and terminal
    /// title) takes against the hover link's one share: nearly all of it,
    /// so a link preview never cuts the session's name first.
    pub(crate) place_share: f32,
    /// The widest a plugin widget's words run before they truncate, so a
    /// chatty status line never squeezes the tabs.
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos")),
        expect(dead_code, reason = "plugin widgets draw on the desktop only")
    )]
    pub(crate) widget_max: f32,
}

/// What a sidebar row reckons with to cut its place to the room it has.
pub(crate) struct SidebarRow {
    /// A path's average advance in the window's face, as a share of its
    /// size, measured (`~/workspace/no-phux/phux`: 0.573): a little over,
    /// so a cut judged to fit does.
    pub(crate) path_advance: f32,
    /// A name's: mostly lower-case words, narrower than a path's slashes
    /// and dots (`restyle sidebar`: 0.465). A little over, so its place is
    /// judged to have no more room than it has.
    pub(crate) name_advance: f32,
    /// What a row's own chrome takes from the sidebar's width before its
    /// words: the list's inset, the row's padding, and its tile with the
    /// gap after it.
    pub(crate) chrome: f32,
}

pub(crate) const SIDEBAR_ROW: SidebarRow = SidebarRow {
    path_advance: 0.58,
    name_advance: 0.5,
    chrome: SPACE.s2 * 3.0 + SPACE.s8,
};

pub(crate) const TITLEBAR: Titlebar = Titlebar {
    place_share: 8.0,
    widget_max: 160.0,
};

/// Presentation heights: confined plugin UI uses sections and status items;
/// native dialogues and confined panels share the panel body limit.
#[cfg_attr(
    not(all(feature = "plugin-ui", any(target_os = "linux", target_os = "macos"))),
    expect(
        dead_code,
        reason = "plugin UI draws only in a desktop plugin-ui build"
    )
)]
pub(crate) struct PluginUi {
    pub(crate) section: f32,
    /// The title bar controls' height.
    pub(crate) status: f32,
    /// Inside the panel's sheet.
    pub(crate) panel: f32,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) const PLUGIN_UI: PluginUi = PluginUi {
    section: 240.0,
    status: 22.0,
    panel: 480.0,
};

/// The tab strip, in points on the 4 point grid.
pub(crate) struct Tabs {
    /// The widest a tab grows.
    pub(crate) widest: f32,
    /// Keep enough room for a name before letting tabs scroll.
    pub(crate) label_least: f32,
    /// The active tab stays readable however many crowd it.
    pub(crate) active_least: f32,
    /// Narrower than this, a resting tab is its name alone.
    pub(crate) roomy: f32,
    /// The rename dialog.
    pub(crate) rename_w: f32,
    /// A tab's hover preview card.
    pub(crate) preview_w: f32,
}

pub(crate) const TABS: Tabs = Tabs {
    widest: SPACE.s4 * 13.0,
    label_least: SPACE.s4 * 6.0,
    active_least: SPACE.s4 * 8.0,
    roomy: SPACE.s4 * 8.0 + SPACE.s2,
    rename_w: SPACE.s10 * 9.0,
    preview_w: SPACE.s16 * 4.0,
};

/// The status surfaces: placeholders, notices and banners.
pub(crate) struct Status {
    /// An indeterminate wait bar's width.
    pub(crate) progress_w: f32,
    /// A placeholder's measure: its title, words and actions.
    pub(crate) placeholder_w: f32,
    /// The reconnect banner, and the same with an update in it.
    pub(crate) banner_w: f32,
    pub(crate) update_banner_w: f32,
    /// A phone's message measure: comfortable lines on a 393-point screen,
    /// the whole width less margins on a 320-point one.
    pub(crate) phone_measure: f32,
}

pub(crate) const STATUS: Status = Status {
    progress_w: SPACE.s16 * 3.0,
    placeholder_w: SPACE.s16 * 8.0,
    banner_w: SPACE.s16 * 7.0,
    update_banner_w: SPACE.s16 * 9.0,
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
