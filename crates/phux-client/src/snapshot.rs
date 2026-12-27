//! Structured, side-effect-free screen capture (ADR-0022 §5).
//!
//! `GET_SCREEN` reads the server's own grid, so it never resizes or disturbs
//! the pane: safe to poll against a pane someone is using. Every match path
//! must match [`ScreenState::unwrapped_rows`], not raw `lines`, or a
//! substring straddling a soft wrap is silently missed (ADR-0077 §2).

pub use phux_core::screen::{
    CursorState, RENDERED_FORMAT_HTML, RENDERED_FORMAT_VT, RENDERED_SCHEMA_VERSION, ROW_WINDOW_ALL,
    ROW_WINDOW_DEFAULT, ROW_WINDOW_MAX, RenderedCell, RenderedFrame, RenderedScreen,
    SCHEMA_VERSION, ScreenState, SoftWrap, TRUNCATED_ROW_WINDOW, row_window,
};

/// `GET_SCREEN`'s wire byte for "no rendering requested" (D9).
pub const SCREEN_FORMAT_NONE: u8 = 0;

/// `GET_SCREEN`'s wire byte (low bits) for a libghostty-vt HTML rendering
/// (D9).
pub const SCREEN_FORMAT_HTML: u8 = 1;

/// `GET_SCREEN`'s wire byte (low bits) for a libghostty-vt VT rendering
/// (D9).
pub const SCREEN_FORMAT_VT: u8 = 2;

/// `GET_SCREEN`'s wire byte high bit: join soft-wrapped rows in the rendered
/// capture (combine with HTML/VT; ignored with NONE).
pub const SCREEN_FORMAT_UNWRAP: u8 = 0x80;

/// The history window a read asks the server for (ADR-0077): an explicit
/// `scrollback` wins; otherwise `tail N` asks for `N` rows (a superset of
/// the window) and [`project`] clamps.
#[must_use]
pub const fn history_request(scrollback: Option<u32>, tail: Option<u32>) -> Option<u32> {
    match scrollback {
        Some(rows) => Some(rows),
        None => tail,
    }
}

/// Apply the ADR-0077 read modifiers (`--unwrap`, then `--tail`) to a
/// `GET_SCREEN` reply, for both the CLI and MCP.
///
/// Unwrap first: it changes the row count the window counts.
#[must_use]
pub fn project(mut screen: ScreenState, unwrap: bool, tail: Option<u32>) -> ScreenState {
    if unwrap {
        // Most logs have no continuations. Keep their owned rows in place.
        if screen
            .soft_wrap
            .as_ref()
            .is_some_and(|wrap| !wrap.scrollback.is_empty() || !wrap.lines.is_empty())
        {
            (screen.scrollback, screen.lines) = screen.unwrapped_split();
        }
        // Present-and-empty is "reported, none"; `None` would be "unknown".
        screen.soft_wrap = Some(SoftWrap::default());
    }
    match tail {
        Some(want) => window_history(screen, want),
        None => screen,
    }
}

/// Clip `screen`'s history to a `want`-row window over history plus
/// viewport. The viewport (a grid) is never returned in part, so it is a
/// floor.
fn window_history(mut screen: ScreenState, want: u32) -> ScreenState {
    let ceiling = usize::try_from(ROW_WINDOW_MAX).unwrap_or(usize::MAX);
    let want = if want == ROW_WINDOW_ALL {
        ceiling
    } else {
        usize::try_from(want).unwrap_or(usize::MAX).min(ceiling)
    };
    let keep = want.saturating_sub(screen.lines.len());
    let dropped = screen.scrollback.len().saturating_sub(keep);
    if dropped == 0 {
        return screen;
    }
    screen.scrollback.drain(..dropped);

    // History wrap indices are relative to the returned array: shift them.
    if let Some(wrap) = screen.soft_wrap.as_mut() {
        let dropped = u32::try_from(dropped).unwrap_or(u32::MAX);
        wrap.scrollback.retain_mut(|index| {
            if *index < dropped {
                return false;
            }
            *index -= dropped;
            true
        });
    }

    screen.truncated = true;
    screen.truncated_reason = Some(TRUNCATED_ROW_WINDOW.to_owned());
    screen
}

#[cfg(test)]
mod tests {
    use super::{
        ROW_WINDOW_ALL, ScreenState, SoftWrap, TRUNCATED_ROW_WINDOW, history_request, project,
    };

    fn screen(scrollback: &[&str], lines: &[&str], wrapped_lines: &[u32]) -> ScreenState {
        ScreenState {
            pane: 1,
            cols: 10,
            rows: u16::try_from(lines.len()).unwrap_or(0),
            lines: lines.iter().map(|s| (*s).to_owned()).collect(),
            scrollback: scrollback.iter().map(|s| (*s).to_owned()).collect(),
            soft_wrap: Some(SoftWrap {
                lines: wrapped_lines.to_vec(),
                scrollback: Vec::new(),
            }),
            ..ScreenState::default()
        }
    }

    /// `tail N` asks the server for `N` history rows; an explicit
    /// `scrollback` wins over it.
    #[test]
    fn history_request_prefers_an_explicit_scrollback() {
        assert_eq!(history_request(None, None), None);
        assert_eq!(history_request(None, Some(80)), Some(80));
        assert_eq!(history_request(None, Some(0)), Some(0));
        assert_eq!(history_request(Some(5), Some(80)), Some(5));
    }

    #[test]
    fn unwrap_and_tail_reuse_unwrapped_log_storage() {
        let log = screen(&["old", "recent"], &["live"], &[]);
        let history = log.scrollback.as_ptr();
        let live = log.lines[0].as_ptr();
        let out = project(log, true, Some(2));
        assert_eq!(out.scrollback, ["recent"]);
        assert_eq!(out.scrollback.as_ptr(), history);
        assert_eq!(out.lines[0].as_ptr(), live);
    }

    /// `unwrap` joins wrapped rows and reports that nothing in the returned
    /// projection continues — `Some(empty)`, never `None`.
    #[test]
    fn unwrap_joins_rows_and_keeps_reporting_wrap_info() {
        let out = project(screen(&[], &["the quick", "brown fox"], &[0]), true, None);
        assert_eq!(out.lines, vec!["the quickbrown fox".to_owned()]);
        assert_eq!(out.soft_wrap, Some(SoftWrap::default()));
        assert!(
            out.has_soft_wrap_info(),
            "an unwrapped projection still reported wrap info",
        );
        assert!(!out.truncated);
    }

    /// The row window counts the viewport and clips only history, and it
    /// says so.
    #[test]
    fn tail_clips_history_and_reports_truncation() {
        let base = screen(&["h1", "h2", "h3"], &["v1", "v2"], &[]);

        let out = project(base.clone(), false, Some(4));
        assert_eq!(
            out.scrollback,
            vec!["h2".to_owned(), "h3".to_owned()],
            "a window of 4 is 2 viewport rows + the 2 most-recent history rows",
        );
        assert_eq!(out.lines, vec!["v1".to_owned(), "v2".to_owned()]);
        assert!(out.truncated);
        assert_eq!(out.truncated_reason.as_deref(), Some(TRUNCATED_ROW_WINDOW));

        let out = project(base.clone(), false, Some(5));
        assert_eq!(out.scrollback.len(), 3, "a window that fits clips nothing");
        assert!(!out.truncated);
        assert!(out.truncated_reason.is_none());

        let out = project(base.clone(), false, Some(ROW_WINDOW_ALL));
        assert_eq!(out.scrollback.len(), 3);
        assert!(!out.truncated);

        // A window narrower than the viewport: the grid is a floor, so the
        // viewport survives whole and only history goes.
        let out = project(base, false, Some(1));
        assert!(out.scrollback.is_empty());
        assert_eq!(out.lines.len(), 2, "the viewport is never returned in part");
        assert!(out.truncated);
    }

    /// Clipping history shifts the history wrap indices, which are relative
    /// to the returned array.
    #[test]
    fn tail_shifts_history_wrap_indices() {
        let mut base = screen(&["h1", "h2", "h3"], &["v1"], &[]);
        base.soft_wrap = Some(SoftWrap {
            lines: Vec::new(),
            scrollback: vec![0, 2],
        });
        let out = project(base, false, Some(3));
        assert_eq!(out.scrollback, vec!["h2".to_owned(), "h3".to_owned()]);
        let wrap = out.soft_wrap.expect("wrap info survives the window");
        assert_eq!(
            wrap.scrollback,
            vec![1],
            "index 2 became 1; index 0 pointed at a dropped row and went away",
        );
    }
}
