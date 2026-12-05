//! The window's chrome as a person works it: the sidebar folding, the
//! palette, Settings and the Inbox opening and closing, tab to tab.

use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("sidebar/fold-unfold", fold),
        cell("palette/open-close", palette),
        cell("settings/open-close", settings),
        cell("inbox/open-close", inbox),
        cell("tabs/next-previous", tabs),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    // A panel's fade can't skip its middle without blinking: the frames
    // where it is between 15% and 85% opaque show the terminal's text
    // through its words. The modal entry and its scrim
    // (`motion::solid_soon`) keep that to one or two frames (8 to 17 ms at
    // 120 Hz) each way, no step over a third of its opacity a frame. Each
    // row counts the pairs of lines those frames hold, open and close, in
    // every cell that opens it: the palette's 13 a time, Settings' 3 in
    // and 6 out.
    vec![
        AllowRow::new(
            "ink-overlap",
            "grid-@",
            "palette/open-close|palette/query|palette/arrows",
            "the palette is solid a frame into its fade in and two into its \
             fade out; the terminal's lines under its rows read through then",
        )
        .max(39),
        AllowRow::new(
            "ink-overlap",
            "grid-@",
            "settings/open-close|settings/sections",
            "Settings is solid two frames into its fade in and out; the \
             terminal's lines under its sheet read through for those two",
        )
        .max(12),
    ]
}

fn twice(action: Shortcut) -> Recording {
    let mut s = Stage::new(false);
    s.press(action, 1.0).press(action, 1.0);
    s.done()
}

fn fold() -> Recording {
    twice(Shortcut::ToggleSidebar)
}

fn palette() -> Recording {
    twice(Shortcut::Palette)
}

fn settings() -> Recording {
    twice(Shortcut::Settings)
}

fn inbox() -> Recording {
    twice(Shortcut::Inbox)
}

fn tabs() -> Recording {
    let mut s = Stage::new(false);
    s.press(Shortcut::NextTab, 0.8)
        .press(Shortcut::NextTab, 0.8)
        .press(Shortcut::PreviousTab, 0.8);
    s.done()
}
