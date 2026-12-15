//! The text views of `phux snapshot`: the boxed screen a terminal gets, the
//! plain rows a pipe gets, and the text-only `--to-cursor` and `--tail` cuts.

use std::fmt::Write as _;

use phux_client::snapshot::{RenderedFrame, ScreenState};

/// A composited [`RenderedFrame`]'s rows as text; wide-glyph tails are
/// empty, so a joined row is already `cols` wide.
fn rendered_rows(frame: &RenderedFrame) -> impl Iterator<Item = String> + '_ {
    (0..frame.rows).map(|row| {
        (0..frame.cols)
            .filter_map(|col| frame.cell(row, col))
            .map(|cell| cell.grapheme.as_str())
            .collect()
    })
}

/// The composited frame for a pipe: its rows alone, trailing blanks trimmed.
pub(super) fn print_rendered_rows(frame: &RenderedFrame) {
    for line in rendered_rows(frame) {
        outln!("{}", line.trim_end());
    }
}

/// Boxed text view of a composited [`RenderedFrame`].
pub(super) fn print_rendered_box(frame: &RenderedFrame) {
    let bar = "─".repeat(usize::from(frame.cols));
    outln!("┌{bar}┐");
    for line in rendered_rows(frame) {
        outln!("│{line}│");
    }
    outln!("└{bar}┘");
    let cursor = frame.cursor.as_ref().map_or_else(
        || "none".to_owned(),
        |c| {
            let vis = if c.visible { "visible" } else { "hidden" };
            format!("{},{} {vis}", c.x, c.y)
        },
    );
    outln!("{}x{} cursor={cursor}", frame.cols, frame.rows);
}

/// Boxed rendering of a captured screen, with any scrollback dimmed above a
/// `╌` rule.
pub(super) fn print_screen_box(screen: &ScreenState) {
    let bar = "─".repeat(usize::from(screen.cols));
    let pad_line = |line: &str| {
        let pad = usize::from(screen.cols).saturating_sub(line.chars().count());
        " ".repeat(pad)
    };
    if screen.scrollback.is_empty() {
        outln!("┌{bar}┐");
    } else {
        let rule = "╌".repeat(usize::from(screen.cols));
        outln!("┌{rule}┐");
        for line in &screen.scrollback {
            outln!("┊{line}{}┊", pad_line(line));
        }
        outln!("├{bar}┤");
    }
    for line in &screen.lines {
        outln!("│{line}{}│", pad_line(line));
    }
    outln!("└{bar}┘");
    outln!("{}", footer(screen));
}

/// Plain row-per-line rendering, for a pipe and for `--unwrap` (joined lines
/// exceed the box): history rows, then the viewport. The footer is for a
/// person; a script gets the rows alone.
pub(super) fn print_screen_rows(screen: &ScreenState, with_footer: bool) {
    // A newline flushes stdout even to a pipe. Batch long histories without
    // building a second copy of the whole capture.
    for rows in [&screen.scrollback, &screen.lines] {
        for chunk in rows.chunks(128) {
            outln!("{}", chunk.join("\n"));
        }
    }
    if with_footer {
        outln!("{}", footer(screen));
    }
}

/// `--to-cursor`: drop the blank viewport rows below the cursor. Rows that
/// remain keep their grid indices, so cells and wrap bits past the end go.
pub(super) fn trim_below_cursor(mut screen: ScreenState) -> ScreenState {
    let Some(cursor) = screen.cursor.as_ref() else {
        return screen;
    };
    let floor = usize::from(cursor.y).saturating_add(1);
    while screen.lines.len() > floor && screen.lines.last().is_some_and(|row| row.trim().is_empty())
    {
        screen.lines.pop();
    }
    let rows = screen.lines.len();
    if let Some(cells) = screen.cells.as_mut() {
        cells.retain(|cell| usize::from(cell.row) < rows);
    }
    if let Some(wrap) = screen.soft_wrap.as_mut() {
        wrap.lines
            .retain(|index| usize::try_from(*index).is_ok_and(|index| index + 1 < rows));
    }
    screen
}

/// The text views show exactly the `--tail N` rows asked for. The projection
/// keeps the whole viewport (`--json` row indices address the grid), so a
/// window narrower than the viewport also drops its top rows here.
pub(super) fn clip_viewport(mut screen: ScreenState, tail: Option<u32>) -> ScreenState {
    let Some(want) = tail.filter(|want| *want != phux_client::snapshot::ROW_WINDOW_ALL) else {
        return screen;
    };
    let drop = screen
        .lines
        .len()
        .saturating_sub(usize::try_from(want).unwrap_or(usize::MAX));
    if drop > 0 {
        screen.lines.drain(..drop);
        screen.truncated = true;
        screen.truncated_reason = Some(phux_client::snapshot::TRUNCATED_ROW_WINDOW.to_owned());
    }
    screen
}

/// The trailing status line shared by both text views.
fn footer(screen: &ScreenState) -> String {
    let cursor = screen
        .cursor
        .as_ref()
        .map_or_else(|| "none".to_owned(), |c| format!("{},{}", c.x, c.y));
    let mut out = format!(
        "pane={} {}x{} cursor={cursor}",
        screen.pane, screen.cols, screen.rows
    );
    if let Some(title) = screen.title.as_deref() {
        let _ = write!(out, " title={}", crate::output::quoted(title));
    }
    if screen.truncated {
        let reason = screen.truncated_reason.as_deref().unwrap_or("unknown");
        let _ = write!(out, " truncated={reason}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell_screen(rows: &[&str], cursor_y: u16) -> ScreenState {
        ScreenState {
            lines: rows.iter().map(|row| (*row).to_owned()).collect(),
            cursor: Some(phux_client::snapshot::CursorState {
                x: 2,
                y: cursor_y,
                visible: true,
            }),
            ..ScreenState::default()
        }
    }

    /// `--to-cursor` ends the read at the prompt: blank rows below the
    /// cursor go, a row below it with text stays, and so does the cursor's
    /// own row.
    #[test]
    fn to_cursor_drops_only_the_blank_rows_below_the_cursor() {
        let trimmed = trim_below_cursor(shell_screen(&["out", "$ ", "", ""], 1));
        assert_eq!(trimmed.lines, ["out", "$ "]);

        let status_line = trim_below_cursor(shell_screen(&["$ ", "", "status", ""], 0));
        assert_eq!(status_line.lines, ["$ ", "", "status"]);

        let blank_cursor_row = trim_below_cursor(shell_screen(&["out", "", ""], 1));
        assert_eq!(blank_cursor_row.lines, ["out", ""]);
    }

    /// `--tail 2` printed every viewport row: the text view now prints
    /// exactly the rows asked for and says it dropped some.
    #[test]
    fn tail_prints_exactly_n_rows_of_text() {
        let screen = || shell_screen(&["a", "b", "c", "d"], 3);
        let clipped = clip_viewport(screen(), Some(2));
        assert_eq!(clipped.rendered_rows(), ["c", "d"]);
        assert!(clipped.truncated);

        assert_eq!(clip_viewport(screen(), Some(0)).lines.len(), 4, "0 is all");
        assert_eq!(clip_viewport(screen(), Some(9)).lines.len(), 4);
        assert!(!clip_viewport(screen(), None).truncated);

        let to_prompt = clip_viewport(
            trim_below_cursor(shell_screen(&["a", "$ ", ""], 1)),
            Some(1),
        );
        assert_eq!(to_prompt.lines, ["$ "], "the window ends at the prompt");
    }
}
