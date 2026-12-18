//! What a person opens over the panes every day, by its chord or from the
//! palette: the find bar stepping through matches, the popup's prompt,
//! copy mode, renaming a tab, the machines sheet and the keyboard
//! shortcuts.

use std::fmt::Write as _;

use rune::Key;
use rune::motion_gate::{AllowRow, Job, Recording};

use super::panes::{history, side_by_side};
use super::{Stage, cell};
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::Mode;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("find/open-step-close", find),
        cell("popup/open-close", popup),
        cell("copy-mode/enter-exit", copy_mode),
        cell("rename/open-cancel", rename),
        cell("machines/open-close", machines),
        cell("help/shortcuts", shortcuts),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    let mut rows = palette_rows();
    rows.extend(find_rows());
    rows.push(
        AllowRow::new(
            "",
            "grid-@1/r",
            "copy-mode/",
            "copy mode's cursor and selection are drawn into the terminal's \
             rows, which a key repaints at once as any terminal does; the \
             cursor moving up a line repaints the two rows it leaves and \
             enters",
        )
        .max(24),
    );
    rows
}

/// What opening a sheet from the palette costs: its height easing as a
/// command's name is typed, and the sheet's own fade.
fn palette_rows() -> Vec<AllowRow> {
    vec![
        AllowRow::new(
            "ink-overlap",
            "grid-@",
            "rename/|machines/",
            "the sheet a command opens is solid two frames into its fade in \
             and out (`motion::solid_soon`); the terminal's lines under it \
             read through for those two",
        )
        .max(18),
        AllowRow::new(
            "jerk",
            "palette-scrim/#1/palette",
            "palette/query|popup/|rename/|help/|machines/",
            "the palette's height eases to the rows each key leaves; a \
             command's name typed whole narrows them to one in a few keys, \
             and the next key retargets the ease while it is still closing \
             (settings rows, found by the start of a word, change the count)",
        )
        .max(7),
        AllowRow::new(
            "excursion",
            "palette-scrim/#1/palette",
            "palette/query",
            "the same retargeted ease: the palette is centred, so a height \
             that turns back mid-close carries its centre a few points out \
             and back with it",
        )
        .max(1),
    ]
}

/// A query typed into the find bar moves the terminal to its first match at
/// once, as every terminal's find does: the rows are another stretch of
/// history, and what says where history stands comes with them.
fn find_rows() -> Vec<AllowRow> {
    const JUMP: &str = "a query or Enter takes the terminal to the match at \
                        once, as typing lands (`ui::motion::typed`): the rows \
                        on screen are swapped for those around the match, not \
                        scrolled through hundreds of lines";
    vec![
        AllowRow::new("pop-in", "grid-@1/r", "find/", JUMP).max(107),
        AllowRow::new("pop-out", "grid-@1/r", "find/", JUMP).max(107),
        AllowRow::new("jump", "grid-@1/r", "find/", JUMP).max(19),
        AllowRow::new(
            "",
            "rail-@1",
            "find/",
            "the history rail marks where the rows on screen stand, so it \
             lands with them at the match",
        )
        .max(4),
        AllowRow::new(
            "pop-in",
            "rail-hit-@1",
            "find/",
            "the rail's track arrives with the jump into history it marks, \
             as the pill back to the live tail does",
        )
        .max(1),
        AllowRow::new(
            "",
            "live-@1",
            "find/",
            "the pill back to the live tail arrives with the jump into \
             history that it answers",
        )
        .max(1),
        AllowRow::new(
            "",
            "/caret",
            "find/",
            "the cursor is the live screen's: history has none, so it goes \
             with the jump to the match",
        )
        .max(1),
    ]
}

impl Stage {
    /// The cell's surface is up: a cell that opened nothing would pass
    /// with nothing to read.
    fn shows(&mut self, what: &str, up: impl Fn(&Desk) -> bool) -> &mut Self {
        assert!(up(&self.run.rt.state), "{what} did not open");
        self
    }

    /// A person runs `action` from the palette, as one does a command with
    /// no chord of its own: the palette, its name typed, Enter; then `secs`
    /// play.
    fn pick(&mut self, action: Shortcut, secs: f64) -> &mut Self {
        let command = crate::keys::command(action).expect("a listed command");
        let label = command.label();
        self.press(Shortcut::Palette, 0.4)
            .type_words(label.trim_end_matches('…'), 0.08, 0.3)
            .tap_key(Key::Enter, secs)
    }
}

/// History with `needle` on three of its lines, far apart.
fn needles() -> String {
    let mut out = history();
    for n in [1, 2, 3] {
        let _ = write!(out, "the needle, number {n}\r\n");
        out += &history();
    }
    out
}

/// The find bar opens over the pane, a query finds three lines, Enter
/// steps to the next match twice, Escape closes the bar.
fn find() -> Recording {
    let mut s = Stage::printed(false, &needles(), |_| {});
    s.press(Shortcut::Find, 0.6)
        .type_words("needle", 0.08, 0.6)
        .shows("find", |d| d.connection.find.is_some())
        .tap_key(Key::Enter, 0.6)
        .tap_key(Key::Enter, 0.6)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// The popup's prompt asks for a command, a few letters are typed, and
/// Escape takes it away without running anything.
fn popup() -> Recording {
    let mut s = Stage::new(false);
    s.pick(Shortcut::Popup, 0.6)
        .shows("the popup's prompt", |d| d.palette_mode == Mode::Popup)
        .type_words("top", 0.08, 0.5)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// Copy mode lays its cursor over the pane, five lines up through the
/// history, and Escape leaves it.
fn copy_mode() -> Recording {
    let mut s = Stage::printed(false, &history(), |_| {});
    s.press(Shortcut::CopyMode, 0.6)
        .shows("copy mode", |d| d.connection.copy_mode.is_some());
    for _ in 0..5 {
        s.tap_key(Key::Up, 0.15);
    }
    s.run.play(0.5);
    s.tap_key(Key::Escape, 1.0);
    s.done()
}

/// The active tab's name opens for editing, a letter is typed, and Escape
/// keeps the old name.
fn rename() -> Recording {
    let mut s = side_by_side();
    s.pick(Shortcut::RenameTab, 0.6)
        .shows("renaming", |d| d.connection.tabs.renaming.is_some())
        .type_words("x", 0.08, 0.5)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// The machines sheet comes up from the palette and Escape takes it away.
fn machines() -> Recording {
    let mut s = Stage::new(false);
    s.pick(Shortcut::Machines, 1.0)
        .shows("machines", |d| d.machines.open)
        .tap_key(Key::Escape, 1.0);
    s.done()
}

/// The keyboard shortcuts list opens, the selection steps down twice and
/// Escape closes it.
fn shortcuts() -> Recording {
    let mut s = Stage::new(false);
    s.pick(Shortcut::KeyboardShortcuts, 0.6)
        .shows("the shortcuts", |d| d.palette_mode == Mode::Shortcuts)
        .tap_key(Key::Down, 0.3)
        .tap_key(Key::Down, 0.5)
        .tap_key(Key::Escape, 1.0);
    s.done()
}
