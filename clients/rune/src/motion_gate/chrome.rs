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
    vec![
        AllowRow::new(
            "ink-overlap",
            "",
            "palette/open-close",
            "the palette fades in and out over the terminal, whose text shows \
             through its panel for the tenth of a second it is under 85% opaque",
        )
        .max(8),
        AllowRow::new(
            "ink-overlap",
            "stage/terminal",
            "settings/open-close",
            "Settings fades in and out over the terminal, whose text shows \
             through its sheet for the tenth of a second it is under 85% opaque",
        )
        .max(2),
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
