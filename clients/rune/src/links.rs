//! Links in terminal output: OSC 8 hyperlinks a program attached to cells,
//! and URLs written as plain text, including ones soft-wrapped across rows.
//!
//! The schemes are a fixed list, so a program can't turn a ⌘-click into launching
//! an arbitrary handler; `file://` links face `open`'s further checks.

use phux_client_core::grid::CELL_HYPERLINK;
use phux_client_runtime::publication::GridFrame;

pub(crate) mod open;

/// libghostty's `CellWide::SpacerTail`: the right half of a wide glyph.
const WIDE_SPACER_TAIL: u8 = 2;
/// Rows a wrapped URL may span on either side of the pointer.
const WRAP_ROWS: u16 = 8;
/// Words on either side of the pointer's that a file name with spaces may
/// join (`My Notes.txt`).
const PATH_WORDS: usize = 4;
/// Characters of `https://`, the longest of `SCHEMES`.
const LONGEST_SCHEME: usize = 8;
/// What a ⌘-click may open.
const SCHEMES: [&str; 6] = [
    "https://", "http://", "file://", "mailto:", "ssh://", "ftp://",
];

/// A link under the pointer: its target and the cells it covers, as
/// `(row, first column, end column)` per row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub spans: Vec<(u16, u16, u16)>,
}

/// Whether `url` names a scheme this client will hand to the system.
pub(crate) fn openable(url: &str) -> bool {
    SCHEMES.iter().any(|scheme| {
        url.len() > scheme.len()
            && url
                .get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    })
}

/// The link at a cell of the frame, if any.
pub(crate) fn at(frame: &GridFrame, col: u16, row: u16) -> Option<Link> {
    hyperlink(frame, col, row).or_else(|| written(frame, col, row))
}

fn hyperlink_uri(frame: &GridFrame, row: u16, col: u16) -> Option<&[u8]> {
    let cell = frame.cell(row, col)?;
    if cell.flags & CELL_HYPERLINK == 0 {
        return None;
    }
    let start = cell.hyperlink_offset as usize;
    frame
        .buffer
        .utf8
        .get(start..start + cell.hyperlink_len as usize)
}

/// An OSC 8 link: the run of cells in this row carrying the same URI.
fn hyperlink(frame: &GridFrame, col: u16, row: u16) -> Option<Link> {
    let uri = hyperlink_uri(frame, row, col)?;
    let url = std::str::from_utf8(uri).ok().filter(|u| openable(u))?;
    let same = |c: u16| hyperlink_uri(frame, row, c) == Some(uri);
    let first = (0..col)
        .rev()
        .take_while(|c| same(*c))
        .last()
        .unwrap_or(col);
    let end = (col..frame.cols)
        .take_while(|c| same(*c))
        .last()
        .unwrap_or(col)
        + 1;
    Some(Link {
        url: url.to_owned(),
        spans: vec![(row, first, end)],
    })
}

/// Whether `row`'s line soft-wraps into the next. Only the terminal knows:
/// a hard line that happens to fill the row ends there.
fn runs_on(frame: &GridFrame, row: u16) -> bool {
    frame
        .buffer
        .row_wrapped
        .get(usize::from(row))
        .copied()
        .unwrap_or(false)
}

/// A URL typed into the output, found in the logical line around the cell.
fn written(frame: &GridFrame, col: u16, row: u16) -> Option<Link> {
    find(&logical_line(frame, row), row, col)
}

/// The word under the cell, across soft wraps, without the quotes, brackets
/// and sentence punctuation around it: a candidate file path, as the `url`.
pub(crate) fn word_at(frame: &GridFrame, col: u16, row: u16) -> Option<Link> {
    let cells = logical_line(frame, row);
    let at = cells
        .iter()
        .position(|c| c.1 == row && c.2 == col && !c.0.is_whitespace())?;
    let start = at
        - cells[..at]
            .iter()
            .rev()
            .take_while(|c| !c.0.is_whitespace())
            .count();
    let end = at
        + cells[at..]
            .iter()
            .take_while(|c| !c.0.is_whitespace())
            .count();
    let wrap = |c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>');
    let word = &cells[start..end];
    let first = word.iter().position(|c| !wrap(c.0))?;
    let last = word
        .iter()
        .rposition(|c| !wrap(c.0) && !matches!(c.0, '.' | ',' | ';' | ':'))?;
    let word = &word[first..=last];
    word.iter().any(|c| c.1 == row && c.2 == col).then(|| Link {
        url: word.iter().map(|c| c.0).collect(),
        spans: spans(word),
    })
}

/// The file the text around the cell names, as `accept` judges a candidate:
/// the longest run of words joined by single spaces that it accepts (a name
/// with spaces in it, as `ls` prints one), else the word under the cell.
/// The link's `url` is the run's text, without the quotes and brackets
/// around it.
pub(crate) fn path_at<T>(
    frame: &GridFrame,
    col: u16,
    row: u16,
    accept: impl Fn(&str) -> Option<T>,
) -> Option<(Link, T)> {
    path_in(&logical_line(frame, row), row, col, accept)
}

fn path_in<T>(
    cells: &[(char, u16, u16)],
    row: u16,
    col: u16,
    accept: impl Fn(&str) -> Option<T>,
) -> Option<(Link, T)> {
    let words = words(cells);
    let under = words
        .iter()
        .position(|&(start, end)| cells[start..end].iter().any(|c| c.1 == row && c.2 == col))?;
    // One space joins two words; a run of them is a column gap.
    let joined = |i: usize| words[i + 1].0 == words[i].1 + 1;
    let first = under
        - (0..under)
            .rev()
            .take_while(|&i| joined(i))
            .take(PATH_WORDS)
            .count();
    let last = under
        + (under..words.len() - 1)
            .take_while(|&i| joined(i))
            .take(PATH_WORDS)
            .count();
    // The most words first: `a b.txt` beats a file called `b.txt`.
    for extra in (0..=last - first).rev() {
        let starts = first.max(under.saturating_sub(extra))..=under.min(last - extra);
        for start in starts {
            let run = &cells[words[start].0..words[start + extra].1];
            let text: String = run.iter().map(|c| c.0).collect();
            if let Some(found) = accept(&text) {
                let link = Link {
                    url: text.trim_matches(wrapping).to_owned(),
                    spans: spans(trim_wrapping(run)),
                };
                return Some((link, found));
            }
        }
    }
    None
}

/// The runs of non-blank cells, as `(start, end)` indices into `cells`.
fn words(cells: &[(char, u16, u16)]) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, cell) in cells.iter().enumerate() {
        match (cell.0.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                words.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push((s, cells.len()));
    }
    words
}

/// The quotes and brackets output puts around a path.
const fn wrapping(c: char) -> bool {
    matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '<' | '>')
}

fn trim_wrapping(run: &[(char, u16, u16)]) -> &[(char, u16, u16)] {
    let first = run.iter().position(|c| !wrapping(c.0)).unwrap_or(run.len());
    let end = run
        .iter()
        .rposition(|c| !wrapping(c.0))
        .map_or(first, |last| last + 1);
    &run[first..end.max(first)]
}

/// The characters of the line `row` belongs to, as (character, row, column),
/// following soft wraps up to [`WRAP_ROWS`] either side.
fn logical_line(frame: &GridFrame, row: u16) -> Vec<(char, u16, u16)> {
    let mut top = row;
    while top > 0 && row - top < WRAP_ROWS && runs_on(frame, top - 1) {
        top -= 1;
    }
    let mut bottom = row;
    while bottom + 1 < frame.rows && bottom - row < WRAP_ROWS && runs_on(frame, bottom) {
        bottom += 1;
    }
    let mut cells = Vec::new();
    for r in top..=bottom {
        for c in 0..frame.cols {
            let text = frame.cell_text(r, c);
            if text.is_empty() {
                let spacer = frame
                    .cell(r, c)
                    .is_some_and(|cell| cell.wide == WIDE_SPACER_TAIL);
                if !spacer {
                    cells.push((' ', r, c));
                }
                continue;
            }
            for ch in String::from_utf8_lossy(text).chars() {
                cells.push((ch, r, c));
            }
        }
    }
    cells
}

const fn url_char(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !matches!(
            c,
            '<' | '>' | '"' | '\'' | '`' | '\\' | '^' | '{' | '}' | '|'
        )
}

/// Drop sentence punctuation and closing brackets the URL didn't open.
fn trim_end(chars: &[char]) -> usize {
    let mut end = chars.len();
    while end > 0 {
        let last = chars[end - 1];
        let open = match last {
            ')' => '(',
            ']' => '[',
            _ if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '*') => {
                end -= 1;
                continue;
            }
            _ => break,
        };
        let opened = chars[..end].iter().filter(|c| **c == open).count();
        let closed = chars[..end].iter().filter(|c| **c == last).count();
        if closed <= opened {
            break;
        }
        end -= 1;
    }
    end
}

/// The URL in `cells` (character, row, column) covering `(row, col)`.
pub(crate) fn find(cells: &[(char, u16, u16)], row: u16, col: u16) -> Option<Link> {
    let chars: Vec<char> = cells.iter().map(|c| c.0).collect();
    let mut i = 0;
    while i < chars.len() {
        // A row's first cell starts a word even when the row above ends
        // in a letter.
        let boundary = i == 0 || !chars[i - 1].is_alphanumeric() || cells[i - 1].1 != cells[i].1;
        let rest: String = chars[i..].iter().take(LONGEST_SCHEME).collect();
        let Some(scheme) = SCHEMES
            .iter()
            .find(|s| boundary && openable_prefix(&rest, s))
        else {
            i += 1;
            continue;
        };
        let run = chars[i..].iter().take_while(|c| url_char(**c)).count();
        let len = trim_end(&chars[i..i + run]);
        let span = &cells[i..i + len];
        if len > scheme.len() && span.iter().any(|c| c.1 == row && c.2 == col) {
            return Some(Link {
                url: chars[i..i + len].iter().collect(),
                spans: spans(span),
            });
        }
        i += run.max(1);
    }
    None
}

fn openable_prefix(text: &str, scheme: &str) -> bool {
    text.get(..scheme.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
}

fn spans(cells: &[(char, u16, u16)]) -> Vec<(u16, u16, u16)> {
    let mut out: Vec<(u16, u16, u16)> = Vec::new();
    for &(_, row, col) in cells {
        match out.last_mut() {
            Some(span) if span.0 == row => span.2 = span.2.max(col + 1),
            _ => out.push((row, col, col + 1)),
        }
    }
    out
}

/// Why a link can't be opened from this window, for `file://` links.
pub(crate) fn refusal(url: &str, remote: bool) -> Option<String> {
    let scheme = url.get(.."file://".len())?;
    if !scheme.eq_ignore_ascii_case("file://") {
        return None;
    }
    if remote {
        return Some("That file is on another host, so it wasn't opened here.".to_owned());
    }
    open::check_file(url)
}

/// Hand `url` to the system. Rune's `Tx::open_url` takes only web and mail
/// links, so the rest go to the platform's opener directly. `failed` hears
/// why if the opener starts but gives up.
pub(crate) fn open_other(
    url: &str,
    failed: impl FnOnce(String) + Send + 'static,
) -> std::io::Result<()> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        let reason = "a link can't hold spaces";
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            reason,
        ));
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    open_with(opener, url, failed)
}

fn open_with(
    opener: &str,
    url: &str,
    failed: impl FnOnce(String) + Send + 'static,
) -> std::io::Result<()> {
    let mut command = std::process::Command::new(opener);
    command.arg(url);
    spawn_opener(command, url, failed)
}

/// Start `command` for `url`, detached from the window: `failed` hears why
/// if it starts but gives up.
pub(crate) fn spawn_opener(
    mut command: std::process::Command,
    url: &str,
    failed: impl FnOnce(String) + Send + 'static,
) -> std::io::Result<()> {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let url = url.to_owned();
    // The wait is also what reaps it; an opener can outlive the click.
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => {}
        Ok(status) => failed(format!(
            "Couldn't open {url}: the opener ended with {status}."
        )),
        Err(error) => failed(format!("Couldn't open {url}: {error}")),
    });
    Ok(())
}

#[cfg(test)]
mod tests;
