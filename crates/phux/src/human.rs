//! The two shapes human (non-`--json`) output takes: a [`Table`] with a
//! header row and aligned columns, and [`key_values`], one labelled field
//! per line. Every listing verb renders through these so `ls`, `status`,
//! `doctor`, `perf` and the rest line up the same way.

use phux_protocol::text::is_bidi_control;
use unicode_width::UnicodeWidthChar as _;

/// Two spaces between columns, and between a label and its value.
const GUTTER: &str = "  ";

/// How a column's cells sit in its width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Row {
    /// Cells, one per column.
    Cells(Vec<String>),
    /// A line printed as is, outside the columns: a group heading, a
    /// separator, a footnote. It never widens a column.
    Line(String),
}

impl Row {
    /// A row of cells.
    pub(crate) fn cells<S: Into<String>>(cells: impl IntoIterator<Item = S>) -> Self {
        Self::Cells(cells.into_iter().map(Into::into).collect())
    }

    /// A free line.
    pub(crate) fn line(text: impl Into<String>) -> Self {
        Self::Line(text.into())
    }

    /// The row nested `by` levels (two spaces each) under the row above:
    /// the first cell of a cell row, or the whole free line.
    #[must_use]
    pub(crate) fn indented(self, by: usize) -> Self {
        let pad = GUTTER.repeat(by);
        match self {
            Self::Cells(mut cells) => {
                if let Some(first) = cells.first_mut() {
                    first.insert_str(0, &pad);
                }
                Self::Cells(cells)
            }
            Self::Line(text) => Self::Line(format!("{pad}{text}")),
        }
    }
}

/// A table: an optional header row, then rows, columns two spaces apart.
/// A column empty in every row is left out, header and all, so an optional
/// field nobody has costs no width.
#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    headers: Vec<String>,
    align: Vec<Align>,
    rows: Vec<Row>,
}

impl Table {
    /// A table under `headers`.
    pub(crate) fn new(headers: &[&str]) -> Self {
        Self {
            headers: headers.iter().map(|&h| h.to_owned()).collect(),
            ..Self::default()
        }
    }

    /// A table with no header row.
    pub(crate) fn headless() -> Self {
        Self::default()
    }

    /// Right-align column `col` (numbers).
    #[must_use]
    pub(crate) fn right(mut self, col: usize) -> Self {
        if self.align.len() <= col {
            self.align.resize(col + 1, Align::Left);
        }
        self.align[col] = Align::Right;
        self
    }

    /// Append one row of cells.
    pub(crate) fn row<S: Into<String>>(&mut self, cells: impl IntoIterator<Item = S>) {
        self.rows.push(Row::cells(cells));
    }

    /// Append rows built elsewhere.
    pub(crate) fn extend(&mut self, rows: impl IntoIterator<Item = Row>) {
        self.rows.extend(rows);
    }

    /// Append a free line.
    pub(crate) fn line(&mut self, text: impl Into<String>) {
        self.rows.push(Row::line(text));
    }

    /// Whether the table has no rows.
    pub(crate) const fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The rendered lines, trailing blanks trimmed. The header row is
    /// printed only over at least one cell, so a table with no rows renders
    /// nothing and one of free lines alone renders just those lines.
    pub(crate) fn lines(&self) -> Vec<String> {
        let widths = self.column_widths();
        let mut out = Vec::with_capacity(self.rows.len() + 1);
        if !self.headers.is_empty() && widths.iter().any(Option::is_some) {
            out.push(self.render_cells(&self.headers, &widths));
        }
        for row in &self.rows {
            out.push(match row {
                Row::Cells(cells) => self.render_cells(cells, &widths),
                Row::Line(text) => text.trim_end().to_owned(),
            });
        }
        out
    }

    /// Print every line on stdout.
    pub(crate) fn print(&self) {
        for line in self.lines() {
            outln!("{line}");
        }
    }

    /// Only a nonempty data cell makes a column visible. Its display
    /// width may still be zero (for example, an SGR sequence alone).
    fn column_widths(&self) -> Vec<Option<usize>> {
        let mut widths = vec![None; self.headers.len()];
        for row in &self.rows {
            let Row::Cells(cells) = row else { continue };
            if cells.len() > widths.len() {
                widths.resize(cells.len(), None);
            }
            for (col, cell) in cells.iter().enumerate() {
                if !cell.is_empty() {
                    let widest = widths[col]
                        .get_or_insert_with(|| self.headers.get(col).map_or(0, |h| width(h)));
                    *widest = (*widest).max(width(cell));
                }
            }
        }
        widths
    }

    fn render_cells(&self, cells: &[String], widths: &[Option<usize>]) -> String {
        let mut line = String::new();
        let mut first = true;
        for (col, cell) in cells.iter().enumerate() {
            let Some(columns) = widths[col] else { continue };
            if !first {
                line.push_str(GUTTER);
            }
            first = false;
            let pad = columns.saturating_sub(width(cell));
            match self.align.get(col).copied().unwrap_or(Align::Left) {
                Align::Left => {
                    line.push_str(cell);
                    line.extend(std::iter::repeat_n(' ', pad));
                }
                Align::Right => {
                    line.extend(std::iter::repeat_n(' ', pad));
                    line.push_str(cell);
                }
            }
        }
        line.truncate(line.trim_end().len());
        line
    }
}

/// One `Label:  value` line per field, the values in one column. A value
/// that spans lines continues under its first line.
pub(crate) fn key_values<L: AsRef<str>, V: AsRef<str>>(fields: &[(L, V)]) -> Vec<String> {
    let label_width = fields
        .iter()
        .map(|(label, _)| width(label.as_ref()) + 1)
        .max()
        .unwrap_or(0);
    let mut out = Vec::new();
    for (label, value) in fields {
        let mut lines = value.as_ref().lines();
        let first = lines.next().unwrap_or("");
        let label = format!("{}:", label.as_ref());
        let pad = label_width - width(&label);
        out.push(
            format!("{label}{}{GUTTER}{first}", " ".repeat(pad))
                .trim_end()
                .to_owned(),
        );
        for more in lines {
            out.push(format!("{}{GUTTER}{more}", " ".repeat(label_width)));
        }
    }
    out
}

/// Print [`key_values`] on stdout.
pub(crate) fn print_key_values<L: AsRef<str>, V: AsRef<str>>(fields: &[(L, V)]) {
    for line in key_values(fields) {
        outln!("{line}");
    }
}

/// Program-set text without control or bidi characters, so it cannot
/// rewrite the listing around it.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() && !is_bidi_control(*ch))
        .collect()
}

/// A name as a table cell: as is when it reads as one word, single-quoted
/// when it is empty or holds whitespace or a quote, so `my work` cannot
/// read as two columns. Control and bidi characters are dropped first.
pub(crate) fn name_cell(name: &str) -> String {
    let name = printable(name);
    let plain = !name.is_empty()
        && !name
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '\'' | '"' | '\\'));
    if plain {
        return name;
    }
    format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// The cells `text` advances a terminal, ignoring SGR escape sequences
/// (a coloured status mark) and anything unprintable.
fn width(text: &str) -> usize {
    let cell = |ch: char| match ch.width() {
        Some(cells) if !is_bidi_control(ch) => cells,
        _ => 0,
    };
    let mut columns = 0;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            columns += cell(ch);
        } else if chars.next() == Some('[') {
            // CSI: ESC [ parameters final-byte.
            let _ = chars.by_ref().find(|c| ('\x40'..='\x7e').contains(c));
        }
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::{Row, Table, key_values, name_cell};

    #[test]
    fn a_table_aligns_columns_under_their_headers() {
        let mut table = Table::new(&["SESSION", "PANES", "KEY"]).right(1);
        table.row(["work", "12", "^ab"]);
        table.row(["a", "3", ""]);
        assert_eq!(
            table.lines(),
            [
                "SESSION  PANES  KEY",
                "work        12  ^ab",
                "a            3",
            ]
        );
    }

    #[test]
    fn a_column_empty_in_every_row_is_left_out_and_free_lines_do_not_widen() {
        let mut table = Table::new(&["NAME", "KEY", "STATE"]);
        table.line("a heading wider than any column");
        table.row(["x", "", "running"]);
        table.extend([Row::cells(["y", "", "done"]).indented(1)]);
        assert_eq!(
            table.lines(),
            [
                "NAME  STATE",
                "a heading wider than any column",
                "x     running",
                "  y   done",
            ]
        );
    }

    /// An empty `tag ls` prints nothing, and `ls --all` with every host
    /// unreachable prints only those hosts' lines: no blank header row.
    #[test]
    fn a_header_with_no_cells_under_it_is_not_printed() {
        assert!(Table::new(&["PANE", "TAGS"]).lines().is_empty());
        let mut table = Table::new(&["SESSION", "STATUS"]);
        table.line("mini  unreachable: timed out");
        assert_eq!(table.lines(), ["mini  unreachable: timed out"]);
    }

    #[test]
    fn colour_does_not_count_toward_width() {
        let mut table = Table::headless();
        table.row(["\x1b[32m✓\x1b[0m", "config", "fine"]);
        table.row(["!", "workload", "missing"]);
        assert_eq!(
            table.lines(),
            ["\x1b[32m✓\x1b[0m  config    fine", "!  workload  missing"]
        );
    }

    #[test]
    fn a_zero_width_cell_keeps_its_header_even_with_ragged_rows() {
        let mut table = Table::new(&["TAG"]);
        table.row(["\x1b[m", "value"]);
        table.row([""]);
        assert_eq!(table.lines(), ["TAG", "\x1b[m     value", ""]);
    }

    #[test]
    fn key_values_align_values_and_continue_multiline_ones() {
        assert_eq!(
            key_values(&[("Host", "mini"), ("Server version", "1.0\nsecond")]),
            [
                "Host:            mini",
                "Server version:  1.0",
                "                 second",
            ]
        );
    }

    #[test]
    fn a_name_with_spaces_or_quotes_is_quoted() {
        assert_eq!(name_cell("work"), "work");
        assert_eq!(name_cell("my work"), "'my work'");
        assert_eq!(name_cell("it's"), "'it\\'s'");
        assert_eq!(name_cell(""), "''");
        assert_eq!(name_cell("a\u{202e}b"), "ab");
    }
}
