//! Find text across every pane the caller may read (`phux search`).
//!
//! Composes reads the server already answers: `GET_STATE` lists the panes,
//! then one `GET_SCREEN` per pane returns its recent history and screen. Each
//! read passes the server's own policy check, so a pane the caller may not
//! observe is refused and contributes nothing. The reads run one at a time on
//! one connection, so at most one pane is busy answering at any moment.

use serde::Serialize;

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
