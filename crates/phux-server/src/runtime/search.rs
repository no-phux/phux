//! Looking for text in what resources hold (`docs/protocol.md#searching-what-panes-hold`).
//!
//! Terminals share one thread with their keys and output, so rows are read a
//! block at a time, one block at a time for all searches on this server, and
//! an answer comes after [`PAGE`] with what there is.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use phux_protocol::search::{
    MAX_SEARCH_HITS, MAX_SEARCH_LINE, SearchAt, SearchHit, SearchPage, SearchQuery, SearchSkip,
    SearchSkipReason,
};
use phux_terminal_api::actor::{TerminalHandle, TextBlock, TextRequest};
use tokio::sync::{Semaphore, oneshot};
use tokio::time::{Instant, timeout};

/// How long one answer looks.
const PAGE: Duration = Duration::from_millis(100);

/// How long the first answer looks once it has something: a person waits for it.
const FIRST: Duration = Duration::from_millis(20);

/// How long a Terminal has to give a block. One that is busy with a new client
/// may not answer for much longer, and holds up every search meanwhile.
const ANSWER: Duration = Duration::from_millis(50);

/// Held to read a block, so at most for [`ANSWER`]. Fair, so searches take turns.
static TURN: Semaphore = Semaphore::const_new(1);

/// One answer to `query`. `resource` finds what is at a place in
/// [`SearchQuery::panes`]: what to read, why there is nothing to read, or `None`
/// for one not to speak of.
pub(crate) async fn page<P, R: Reads>(
    query: &SearchQuery<P>,
    resource: impl Fn(usize) -> Option<Result<R, SearchSkipReason>>,
) -> SearchPage {
    let began = Instant::now();
    let needle = fold(&query.text, query.exact);
    let limit = usize::from(query.limit.clamp(1, MAX_SEARCH_HITS));
    let mut page = SearchPage::default();
    let mut at = query.after.unwrap_or_default();
    while usize::from(at.pane) < query.panes.len() {
        let is_first = query.after.is_none() && !page.hits.is_empty();
        let long = if is_first { FIRST } else { PAGE };
        if page.hits.len() >= limit || began.elapsed() >= long {
            page.next = Some(at);
            break;
        }
        let left = query.each.max(1).saturating_sub(at.hits);
        let found = match resource(usize::from(at.pane)).filter(|_| left > 0) {
            Some(Ok(resource)) => read(&resource, at).await,
            Some(Err(why)) => Err(why),
            None => Ok(None),
        };
        if let Err(why) = found {
            page.skipped.push(SearchSkip { pane: at.pane, why });
        }
        let block = found.ok().flatten();
        let Some(block) = block.filter(|block| !block.starts.is_empty()) else {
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
            rows: block.last,
            hits: at.hits.saturating_add(found),
        };
    }
    page
}

/// The block at `at`; `None` when the resource is gone or cannot be read, and
/// an error when it does not answer. The wait for a turn has no end of its own,
/// so that each answer to a search gets on by a block.
async fn read(resource: &impl Reads, at: SearchAt) -> Result<Option<TextBlock>, SearchSkipReason> {
    let _turn = TURN.acquire().await;
    timeout(ANSWER, resource.text(at.up, at.rows))
        .await
        .unwrap_or(Err(SearchSkipReason::Silent))
}

/// What text can be read of.
pub(crate) trait Reads {
    /// The lines that end `up` rows from the newest, as it was numbered `then`
    /// (0: now). `None` when it is gone or cannot be read.
    async fn text(&self, up: u32, then: u32) -> Result<Option<TextBlock>, SearchSkipReason>;
}

impl Reads for TerminalHandle {
    async fn text(&self, up: u32, then: u32) -> Result<Option<TextBlock>, SearchSkipReason> {
        let (reply, block) = oneshot::channel();
        let request = TextRequest { up, then, reply };
        let sent = self.text.send(request).await.is_ok();
        Ok(if sent {
            block.await.ok().flatten()
        } else {
            None
        })
    }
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
