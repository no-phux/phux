//! The two shapes human (non-`--json`) output takes: a [`Table`] with a
//! header row and aligned columns, and [`key_values`], one labelled field
//! per line. Every listing verb renders through these so `ls`, `status`,
//! `doctor`, `perf` and the rest line up the same way.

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
        let count = self
            .rows
            .iter()
            .filter_map(|row| match row {
                Row::Cells(cells) => Some(cells.len()),
                Row::Line(_) => None,
            })
            .chain(std::iter::once(self.headers.len()))
            .max()
            .unwrap_or(0);
        let shown: Vec<bool> = (0..count).map(|col| self.column_has_content(col)).collect();
        let widths: Vec<usize> = (0..count).map(|col| self.width(col)).collect();
        let mut out = Vec::with_capacity(self.rows.len() + 1);
        if !self.headers.is_empty() && shown.contains(&true) {
            out.push(self.render_cells(&self.headers, &widths, &shown));
        }
        for row in &self.rows {
            out.push(match row {
                Row::Cells(cells) => self.render_cells(cells, &widths, &shown),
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

    fn column_has_content(&self, col: usize) -> bool {
        self.rows.iter().any(|row| match row {
            Row::Cells(cells) => cells.get(col).is_some_and(|cell| !cell.is_empty()),
            Row::Line(_) => false,
        })
    }

    fn width(&self, col: usize) -> usize {
        let header = self.headers.get(col).map_or(0, |h| width(h));
        self.rows
            .iter()
            .filter_map(|row| match row {
                Row::Cells(cells) => cells.get(col).map(|cell| width(cell)),
                Row::Line(_) => None,
            })
            .fold(header, usize::max)
    }

    fn render_cells(&self, cells: &[String], widths: &[usize], shown: &[bool]) -> String {
        let mut line = String::new();
        let mut first = true;
        for (col, cell) in cells.iter().enumerate() {
            if !shown.get(col).copied().unwrap_or(false) {
                continue;
            }
            if !first {
                line.push_str(GUTTER);
            }
            first = false;
            let pad = widths[col].saturating_sub(width(cell));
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
        line.trim_end().to_owned()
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

/// A name as a table cell: as is when it reads as one word, single-quoted
/// when it is empty or holds whitespace or a quote, so `my work` cannot
/// read as two columns. Control and bidi characters are dropped first.
pub(crate) fn name_cell(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|ch| !ch.is_control() && !phux_tui::render::is_bidi_control(*ch))
        .collect();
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
    let mut visible = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            // CSI: ESC [ parameters final-byte.
            if chars.next() == Some('[') {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        visible.push(ch);
    }
    phux_tui::render::chrome::status_bar::widgets::display_width(&visible)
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
