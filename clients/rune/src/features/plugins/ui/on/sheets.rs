//! The sheets plugin UI opens besides the prompt: a plugin's log, opened
//! from the palette. The window draws its title, its close and its foot;
//! the plugin's own words show only as the lines it logged, in mono type,
//! never as controls.

use rune::{El, col, text};
use rune_psychoscript::LogLevel;

use super::Running;
use crate::desk::Desk;
use crate::ui::tokens::SheetWidth;
use crate::ui::{Paint, Sheet, Tokens};

/// The palette row that opens `name`'s log.
pub(crate) fn log_title(name: &str) -> String {
    format!("Show {name}'s Log")
}

/// The plugin whose log is open, while it runs.
fn logged(desk: &Desk) -> Option<&Running> {
    let ui = &desk.features.plugin_ui;
    let id = ui.log.as_ref()?;
    ui.running.iter().find(|r| &r.found.id == id)
}

/// Whether a log sheet is open.
pub(super) fn log_open(desk: &Desk) -> bool {
    logged(desk).is_some()
}

fn close_log(desk: &mut Desk) {
    desk.features.plugin_ui.log = None;
}

/// The words a log line reads in, and whether it is an error.
fn line_words(level: LogLevel, line: &str) -> (String, bool) {
    match level {
        LogLevel::Info => (line.to_owned(), false),
        LogLevel::Warn => (format!("warning: {line}"), false),
        LogLevel::Error => (format!("error: {line}"), true),
    }
}

/// The open log: why the plugin stopped, if it did, then the lines it
/// logged, oldest first.
pub(super) fn log(desk: &Desk, t: &Tokens) -> Option<El> {
    let running = logged(desk)?;
    let mut body = col().key("plugin-ui-log-lines").w_full().gap(t.space.s1);
    if let Some(why) = running.stopped() {
        body = body.child(
            crate::ui::error_line(format!("Stopped: {why}"), t.ty.mono_caption, t)
                .key("plugin-ui-log-stopped")
                .selectable(true),
        );
    }
    let lines = running.reg.log.borrow();
    if lines.is_empty() {
        body = body.child(
            text("Nothing logged yet.")
                .key("plugin-ui-log-empty")
                .font(t.ty.body)
                .color(t.roles.text.dim.paint()),
        );
    }
    for (at, (level, line)) in lines.iter().enumerate() {
        let (words, error) = line_words(*level, line);
        let ink = if error {
            t.roles.status.failed.paint()
        } else {
            t.roles.text.text.paint()
        };
        body = body.child(
            text(words)
                .key(format!("plugin-ui-log-line-{at}"))
                .font(t.ty.mono_caption)
                .color(ink)
                .wrap()
                .selectable(true),
        );
    }
    let title = format!("{}'s log", running.found.name);
    let sheet = Sheet::new("plugin-ui-log", title, SheetWidth::Wide, close_log)
        .hints(vec![("esc", "close")]);
    Some(sheet.build(desk, body, t))
}

/// Escape closes the log.
pub(super) fn log_key(desk: &mut Desk, event: &rune::KeyEvent) {
    if matches!(event.key, rune::Key::Escape) {
        close_log(desk);
    }
}
