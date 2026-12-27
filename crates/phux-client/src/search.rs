//! Find text across every pane the caller may read (`phux search`).
//!
//! Composes reads the server already answers: `GET_STATE` lists the panes,
//! then one `GET_SCREEN` per pane returns its recent history and screen. Each
//! read passes the server's own policy check, so a pane the caller may not
//! observe is refused and contributes nothing. The reads run one at a time on
//! one connection, so at most one pane is busy answering at any moment.

use phux_protocol::ids::{ResourceId, ResourceKind};
use phux_protocol::wire::frame::Command;
use serde::Serialize;

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::snapshot::ROW_WINDOW_MAX;

/// History rows read from each pane, the most recent ones: the same cap
/// every windowed read has.
pub(crate) const HISTORY_ROWS: u32 = ROW_WINDOW_MAX;

/// Hits kept from any one pane, so one noisy pane cannot fill the list.
pub(crate) const HITS_PER_PANE: usize = 20;

/// Characters of the matched line kept on each side of the match.
const CONTEXT_CHARS: usize = 60;

/// One line that contains the pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    /// The pane, as a selector (`@7`).
    pub pane: String,
    /// The session the pane belongs to, when it has one.
    pub session: Option<String>,
    /// How far up the line is: `0` is the pane's last line with text.
    pub lines_up: u32,
    /// Which match this is in the pane, counting from the newest (`0`).
    /// Copy-mode search counts the same way, so a client lands on it.
    pub nth: u32,
    /// The line, clipped around the first match.
    pub text: String,
}

/// Every pane's hits for `pattern`, newest first (fewest lines up), at most
/// `limit` of them. A pane the server refuses to read (policy, gone, not a
/// terminal) is skipped.
///
/// # Errors
///
/// A transport failure, or the server refusing `GET_STATE` itself.
pub async fn search(
    conn: &mut Connection,
    pattern: &str,
    limit: usize,
) -> Result<Vec<Hit>, AttachError> {
    if pattern.is_empty() {
        return Ok(Vec::new());
    }
    // A degraded view only hides panes; each read below is checked anyway.
    let snapshot = crate::state::get_state_on(conn)
        .await?
        .into_snapshot_ignoring_degradation();
    let mut hits = Vec::new();
    let panes = snapshot
        .resources
        .iter()
        .filter(|info| info.kind == ResourceKind::Terminal);
    for (request_id, info) in (1..).zip(panes) {
        let Some(rows) = read_rows(conn, request_id, &info.id).await? else {
            continue;
        };
        let session = crate::spawn::session_name_for_terminal(&snapshot, &info.id);
        hits.extend(
            pane_hits(&rows, pattern)
                .into_iter()
                .map(|(lines_up, nth, text)| Hit {
                    pane: crate::selector::format_terminal_id(&info.id),
                    session: session.clone(),
                    lines_up,
                    nth,
                    text,
                }),
        );
    }
    // Stable: equal distances keep the listing's pane order.
    hits.sort_by_key(|hit| hit.lines_up);
    hits.truncate(limit);
    Ok(hits)
}

/// The pane's lines as written (soft wraps joined), oldest first; `None`
/// when the server refuses the read.
async fn read_rows(
    conn: &mut Connection,
    request_id: u32,
    terminal_id: &ResourceId,
) -> Result<Option<Vec<String>>, AttachError> {
    let command = Command::GetScreen {
        terminal_id: terminal_id.clone(),
        request_scrollback: Some(HISTORY_ROWS),
        cells: false,
        format: crate::snapshot::SCREEN_FORMAT_NONE,
    };
    let reply = conn.request(request_id, command).await?;
    match crate::snapshot::decode_screen_reply(reply.into_result_ignoring_interleaved()) {
        Ok(screen) => Ok(Some(screen.unwrapped_rows())),
        Err(AttachError::Refused(_) | AttachError::WrongResourceKind(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `(lines_up, nth, text)` for each matching line of `rows`, newest first,
/// at most [`HITS_PER_PANE`].
fn pane_hits(rows: &[String], pattern: &str) -> Vec<(u32, u32, String)> {
    // Blank rows under the prompt are not lines anyone counts up from.
    let end = rows
        .iter()
        .rposition(|row| !row.is_empty())
        .map_or(0, |i| i + 1);
    let mut nth = 0_u32;
    let mut hits = Vec::new();
    for (lines_up, row) in (0_u32..).zip(rows[..end].iter().rev()) {
        let Some(first) = row.find(pattern) else {
            continue;
        };
        hits.push((lines_up, nth, clip(row, first, pattern.len())));
        nth = nth.saturating_add(u32::try_from(row.matches(pattern).count()).unwrap_or(u32::MAX));
        if hits.len() == HITS_PER_PANE {
            break;
        }
    }
    hits
}

/// `row` trimmed, keeping [`CONTEXT_CHARS`] on each side of the match at
/// byte `at`, with `…` where it was cut.
pub(crate) fn clip(row: &str, at: usize, len: usize) -> String {
    let before: Vec<char> = row[..at].chars().collect();
    let after: Vec<char> = row[at + len..].chars().collect();
    let head = before.len().saturating_sub(CONTEXT_CHARS);
    let tail = after.len().min(CONTEXT_CHARS);
    let mut out = String::new();
    if head > 0 {
        out.push('…');
    }
    out.extend(&before[head..]);
    out.push_str(&row[at..at + len]);
    out.extend(&after[..tail]);
    if tail < after.len() {
        out.push('…');
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_owned()).collect()
    }

    /// Newest first, counted up from the last line with text, and `nth`
    /// counts every match on the lines below, as copy-mode search does.
    #[test]
    fn hits_count_up_from_the_last_line_with_text() {
        let hits = pane_hits(&rows(&["err one", "ok", "err err", "$", "", ""]), "err");
        assert_eq!(
            hits,
            vec![(1, 0, "err err".to_owned()), (3, 2, "err one".to_owned())]
        );
    }

    #[test]
    fn one_pane_keeps_at_most_its_share() {
        let many = vec!["hit".to_owned(); HITS_PER_PANE * 2];
        assert_eq!(pane_hits(&many, "hit").len(), HITS_PER_PANE);
    }

    #[test]
    fn a_long_line_is_clipped_around_the_match() {
        let line = format!("{}needle{}", "a".repeat(100), "b".repeat(100));
        let clipped = clip(&line, 100, 6);
        assert_eq!(
            clipped,
            format!(
                "…{}needle{}…",
                "a".repeat(CONTEXT_CHARS),
                "b".repeat(CONTEXT_CHARS)
            )
        );
        assert_eq!(clip("  é needle ", 5, 6), "é needle");
    }
}
