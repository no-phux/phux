//! Looking for text in what Terminals hold (`docs/protocol.md#searching-what-panes-hold`).
//!
//! Terminals share one thread with their keys and output, so rows are read a
//! block at a time, one block at a time for all searches on this server, and
//! an answer comes after [`PAGE`] with what there is.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use phux_protocol::search::{
    MAX_SEARCH_HITS, MAX_SEARCH_LINE, SearchAt, SearchHit, SearchPage, SearchQuery,
};
use phux_terminal_api::actor::{TerminalHandle, TextBlock, TextRequest};
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, timeout_at};

/// How long one answer looks.
const PAGE: Duration = Duration::from_millis(100);

/// Held to read a block. Fair, so searches take turns.
static TURN: Semaphore = Semaphore::const_new(1);

/// One answer to `query`. `terminal` finds the Terminal at a place in
/// [`SearchQuery::panes`], or `None` for one to leave out.
pub(crate) async fn page(
    query: &SearchQuery,
    terminal: impl Fn(usize) -> Option<TerminalHandle>,
) -> SearchPage {
    let deadline = Instant::now() + PAGE;
    let needle = fold(&query.text, query.exact);
    let limit = usize::from(query.limit.clamp(1, MAX_SEARCH_HITS));
    let mut page = SearchPage::default();
    let mut at = query.after.unwrap_or_default();
    while usize::from(at.pane) < query.panes.len() {
        if page.hits.len() >= limit || Instant::now() >= deadline {
            page.next = Some(at);
            break;
        }
        let block = match terminal(usize::from(at.pane)) {
            Some(terminal) => match timeout_at(deadline, read(&terminal, at)).await {
                Ok(block) => block,
                Err(_) => continue,
            },
            None => None,
        };
        let left = query.each.max(1).saturating_sub(at.hits);
        let Some(block) = block.filter(|block| left > 0 && !block.starts.is_empty()) else {
            at = SearchAt {
                pane: at.pane + 1,
                ..SearchAt::default()
            };
            continue;
        };
        let before = page.hits.len();
        let room = usize::from(left).min(limit - before);
        let rows = look(
            &block,
            &needle,
            query.exact,
            (at.pane, room),
            &mut page.hits,
        );
        let found = u16::try_from(page.hits.len() - before).unwrap_or(u16::MAX);
        page.rows = page.rows.saturating_add(rows);
        at = SearchAt {
            pane: at.pane,
            up: block.up.saturating_add(rows),
            rows: block.rows,
            hits: at.hits.saturating_add(found),
        };
    }
    page
}

/// The block at `at`; `None` when the Terminal is gone or cannot be read.
async fn read(terminal: &TerminalHandle, at: SearchAt) -> Option<TextBlock> {
    let _turn = TURN.acquire().await.ok()?;
    let (reply, block) = oneshot::channel();
    let request = TextRequest {
        up: at.up,
        rows: at.rows,
        reply,
    };
    terminal.text.send(request).await.ok()?;
    block.await.ok()?
}

/// Adds at most `room` hits from `block`, the newest line first, and says
/// how many of its rows that took.
fn look(
    block: &TextBlock,
    needle: &str,
    exact: bool,
    (pane, room): (u16, usize),
    hits: &mut Vec<SearchHit>,
) -> u32 {
    let rows = block.starts.len();
    let row_of = |byte: usize| {
        block
            .starts
            .partition_point(|start| *start as usize <= byte)
            .saturating_sub(1)
    };
    let below = |row: usize| u32::try_from(rows - row).unwrap_or(u32::MAX);
    let hay = fold(&block.text, exact);
    let mut end = hay.len() - usize::from(hay.ends_with('\n'));
    let mut found = 0;
    for line in hay.split_terminator('\n').rev() {
        let start = end - line.len();
        end = start.saturating_sub(1);
        let mut matches = line.match_indices(needle);
        let Some((at, _)) = matches.next() else {
            continue;
        };
        let count = matches.count();
        let cut = cut(&block.text[start..start + line.len()], at, needle.len());
        hits.push(SearchHit {
            pane,
            up: block.up.saturating_add(below(row_of(start + at)) - 1),
            at: u16::try_from(at - cut.start).unwrap_or(0),
            text: block.text[start + cut.start..start + cut.end].to_owned(),
            count: u32::try_from(count).unwrap_or(u32::MAX).saturating_add(1),
        });
        found += 1;
        if found == room {
            return below(row_of(start));
        }
    }
    below(0)
}

/// The part of `line` to show, with some of what comes before the match.
fn cut(line: &str, at: usize, len: usize) -> Range<usize> {
    if line.len() <= MAX_SEARCH_LINE {
        return 0..line.len();
    }
    let before = MAX_SEARCH_LINE.saturating_sub(len) / 4;
    let last = line.len() - MAX_SEARCH_LINE;
    let start = line.ceil_char_boundary(at.saturating_sub(before).min(last));
    start..line.floor_char_boundary(start + MAX_SEARCH_LINE)
}

/// `text` in small letters unless `exact`, every byte where it was: a letter
/// whose small form has another length stays.
fn fold(text: &str, exact: bool) -> Cow<'_, str> {
    if exact {
        return Cow::Borrowed(text);
    }
    if text.is_ascii() {
        return Cow::Owned(text.to_ascii_lowercase());
    }
    Cow::Owned(text.chars().map(small).collect())
}

fn small(letter: char) -> char {
    let mut lower = letter.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) if one.len_utf8() == letter.len_utf8() => one,
        _ => letter,
    }
}

#[cfg(test)]
mod tests;
