//! The window's chrome as a person works it: the palette, Settings and
//! the Inbox opening and closing, tab to tab.

use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::keys::Shortcut;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("palette/open-close", palette),
        cell("settings/open-close", settings),
        cell("inbox/open-close", inbox),
        cell("tabs/next-previous", tabs),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    // A panel's fade can't skip its middle without blinking: the frames
    // where it is between 15% and 85% opaque show the terminal's text
    // through its words. Settings' entry and its scrim
    // (`motion::solid_soon`) keep that to two frames (17 ms at 120 Hz)
    // each way: its 3 pairs of lines in and 6 out. The palette has no fade
    // to read through (`motion::family::menu`).
    const AT_ONCE: &str = "the palette shows whole in the frame its key lands and \
                           goes whole in the frame it is sent away (`motion::family::menu`), \
                           as a menu does: a palette and the sheets it opens are used \
                           at a key's pace, not watched";
    const PALETTE: &str = "palette/|popup/|rename/|machines/|help/";
    vec![
        AllowRow::new("pop-in", "/palette-scrim", PALETTE, AT_ONCE).max(7),
        AllowRow::new("pop-out", "/palette-scrim", PALETTE, AT_ONCE).max(7),
        AllowRow::new(
            "ink-overlap",
            "grid-@",
            "settings/open-close|settings/sections",
            "Settings is solid two frames into its fade in and out; the \
             terminal's lines under its sheet read through for those two",
        )
        .max(18),
    ]
}

fn twice(action: Shortcut) -> Recording {
    let mut s = Stage::new(false);
    s.press(action, 1.0).press(action, 1.0);
    s.done()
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

/// The palette shows whole in the frame its key lands and is gone in the
/// frame Escape lands: nothing in it fades or grows in or out.
#[test]
fn the_palette_opens_and_closes_in_one_frame() {
    let mut s = Stage::new(false);
    s.press(Shortcut::Palette, 0.0);
    let rt = &s.run.rt;
    assert!(
        rt.presented("palette")
            .is_some_and(|(_, o)| (o - 1.0).abs() < 1e-3)
    );
    let moving: Vec<_> = (rt.elements().into_iter())
        .filter(|e| e.path.contains("palette-scrim"))
        .filter(|e| (e.scale - 1.0).abs() > 1e-3 || e.exiting || e.flying)
        .map(|e| e.path)
        .collect();
    assert!(moving.is_empty(), "in flight: {moving:?}");
    let escape = rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::default(),
    };
    s.act("Escape", |rt| rt.key(escape));
    assert!(s.run.rt.presented("palette-scrim").is_none());
}
