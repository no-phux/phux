//! Launch to first interactive frame: four marks, each the milliseconds
//! from the process starting ([`start`], first thing in `run_desktop`) to
//! the first time the window reached it.
//!
//! - `window_shown`: the window opened (`on_ready`).
//! - `chrome_frame`: the first view built: sidebar, tabs and the stage.
//! - `first_terminal_frame`: the focused terminal's first frame built.
//! - `first_key_echo`: the focused terminal's first frame built with new
//!   output after the first key a person sent it.
//!
//! `RUNE_LAUNCH_JSON=FILE` keeps them in `FILE` as each lands, for `cargo
//! xtask launch` (`just rune-launch`), which gates them on
//! `clients/rune/launch-budget.toml`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

/// One moment a launch reaches, in the order it reaches them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    WindowShown,
    ChromeFrame,
    FirstTerminalFrame,
    FirstKeyEcho,
}

impl Mark {
    pub(crate) const ALL: [Self; 4] = [
        Self::WindowShown,
        Self::ChromeFrame,
        Self::FirstTerminalFrame,
        Self::FirstKeyEcho,
    ];

    /// Its name in the JSON and the budget file.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::WindowShown => "window_shown",
            Self::ChromeFrame => "chrome_frame",
            Self::FirstTerminalFrame => "first_terminal_frame",
            Self::FirstKeyEcho => "first_key_echo",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// A launch's marks, counted from its start.
#[derive(Debug)]
struct Launch {
    start: OnceLock<Instant>,
    marks: Mutex<[Option<f64>; 4]>,
    /// A key went to a terminal: the next new output is its echo.
    key_sent: AtomicBool,
}

impl Launch {
    const fn new() -> Self {
        Self {
            start: OnceLock::new(),
            marks: Mutex::new([None; 4]),
            key_sent: AtomicBool::new(false),
        }
    }

    /// `mark` happened now, unless it already had or nothing started:
    /// the marks as JSON when this one is new.
    fn mark(&self, mark: Mark) -> Option<String> {
        let start = self.start.get()?;
        let mut marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = &mut marks[mark.index()];
        if slot.is_some() {
            return None;
        }
        *slot = Some(start.elapsed().as_secs_f64() * 1000.0);
        let text = json(&marks);
        drop(marks);
        Some(text)
    }

    fn terminal_built(&self, new_output: bool) -> Option<String> {
        let first = self.mark(Mark::FirstTerminalFrame);
        let echo = (new_output && self.key_sent.load(Ordering::Relaxed))
            .then(|| self.mark(Mark::FirstKeyEcho))
            .flatten();
        echo.or(first)
    }

    fn marks(&self) -> Vec<(Mark, f64)> {
        let marks = self.marks.lock().unwrap_or_else(PoisonError::into_inner);
        Mark::ALL
            .iter()
            .filter_map(|&m| marks[m.index()].map(|ms| (m, ms)))
            .collect()
    }
}

/// This process's launch.
static LAUNCH: Launch = Launch::new();

/// The process started: every mark counts from here. Later calls keep the
/// first.
pub(crate) fn start() {
    LAUNCH.start.get_or_init(Instant::now);
}

/// `mark` happened now, if it hasn't already. Cheap after the first time:
/// views call it every build.
pub(crate) fn mark(mark: Mark) {
    keep(LAUNCH.mark(mark));
}

/// A key went to a terminal.
pub(crate) fn key_sent() {
    LAUNCH.key_sent.store(true, Ordering::Relaxed);
}

/// The focused terminal built a frame; `new_output` when it carries output
/// the last build didn't.
pub(crate) fn terminal_built(new_output: bool) {
    keep(LAUNCH.terminal_built(new_output));
}

/// The marks that landed, as Copy diagnostics reports them:
/// `window_shown 120 ms, chrome_frame 180 ms, ...`.
pub(crate) fn summary() -> String {
    LAUNCH
        .marks()
        .iter()
        .map(|(mark, ms)| format!("{} {ms:.0} ms", mark.name()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Write the marks to `RUNE_LAUNCH_JSON`, when one landed and it is set.
fn keep(text: Option<String>) {
    let Some(text) = text else {
        return;
    };
    if let Some(path) = std::env::var_os("RUNE_LAUNCH_JSON").filter(|p| !p.is_empty()) {
        let _ = std::fs::write(path, text);
    }
}

fn json(marks: &[Option<f64>; 4]) -> String {
    let fields: serde_json::Map<_, _> = Mark::ALL
        .iter()
        .filter_map(|&m| marks[m.index()].map(|ms| (m.name().to_owned(), ms.into())))
        .collect();
    serde_json::Value::Object(fields).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The marks a launch makes land in order, each no earlier than the
    /// one before, each once; the echo waits for a key and new output.
    #[test]
    fn the_marks_land_once_in_order() {
        let launch = Launch::new();
        assert_eq!(launch.mark(Mark::WindowShown), None, "nothing started");
        launch.start.get_or_init(Instant::now);
        assert!(launch.mark(Mark::WindowShown).is_some());
        launch.mark(Mark::ChromeFrame);
        launch.terminal_built(true);
        assert_eq!(launch.marks().len(), 3, "no key, no echo");
        let first = launch.marks();
        launch.key_sent.store(true, Ordering::Relaxed);
        launch.terminal_built(false);
        assert_eq!(launch.marks().len(), 3, "nothing new is no echo");
        let text = launch.terminal_built(true).expect("the echo is new");
        assert_eq!(launch.mark(Mark::WindowShown), None, "a mark lands once");
        let all = launch.marks();
        let order: Vec<_> = all.iter().map(|(m, _)| *m).collect();
        assert_eq!(order, Mark::ALL.to_vec());
        assert_eq!(all[..3], first[..]);
        assert!(all.windows(2).all(|w| w[0].1 <= w[1].1), "{all:?}");
        for mark in Mark::ALL {
            assert!(text.contains(&format!("\"{}\"", mark.name())), "{text}");
        }
    }
}
