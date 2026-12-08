//! New output in the focused terminal, as a screen reader hears it.
//!
//! Each frame of the terminal that moved is compared with the last one seen:
//! the rows between where the cursor was and where it is now are lines the
//! program finished. The line the cursor sat on with text already in it is
//! the prompt and what was typed there, never read back; nor is anything
//! typed on the cursor's line, which hasn't finished. Lines gather for
//! [`COALESCE`] so a burst is one announcement, at most [`MAX_CHARS`] of it.

use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;

/// How long lines gather before they are said, in seconds.
pub(super) const COALESCE: f64 = 0.3;
/// The most of a burst said; the rest is counted.
pub(super) const MAX_CHARS: usize = 500;

/// What the tracker last saw of one terminal.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    terminal: ResourceId,
    seq: u64,
    rows: Vec<String>,
    cursor: usize,
}

/// The focused terminal's output not yet said.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Output {
    seen: Option<Seen>,
    pending: Vec<String>,
    /// When the first pending line arrived, on the app clock.
    since: Option<f64>,
}

/// What to do now.
#[derive(Debug, PartialEq)]
pub(super) enum Due {
    Say(String),
    /// Look again in this many seconds.
    Wait(f64),
    Nothing,
}

impl Output {
    /// Fold `frame` in at `now`. A frame of another terminal starts over
    /// without saying anything.
    pub(super) fn look(&mut self, frame: &GridFrame, now: f64) {
        let same = self.seen.as_ref().map(|s| &s.terminal) == Some(&frame.terminal_id);
        if same && self.seen.as_ref().is_some_and(|s| s.seq == frame.last_seq) {
            return;
        }
        let rows: Vec<String> = (0..frame.rows).map(|row| frame.row_text(row)).collect();
        let cursor = usize::from(frame.cursor.row);
        if same && let Some(seen) = &self.seen {
            let lines = finished(&seen.rows, seen.cursor, &rows, cursor);
            self.add(lines, now);
        } else {
            self.pending.clear();
            self.since = None;
        }
        self.seen = Some(Seen {
            terminal: frame.terminal_id.clone(),
            seq: frame.last_seq,
            rows,
            cursor,
        });
    }

    fn add(&mut self, lines: Vec<String>, now: f64) {
        if lines.is_empty() {
            return;
        }
        self.since.get_or_insert(now);
        self.pending.extend(lines);
    }

    /// The pending lines once they have gathered long enough.
    pub(super) fn due(&mut self, now: f64) -> Due {
        let Some(since) = self.since else {
            return Due::Nothing;
        };
        let waited = now - since;
        if waited < COALESCE {
            return Due::Wait(COALESCE - waited);
        }
        self.since = None;
        Due::Say(utterance(&std::mem::take(&mut self.pending)))
    }
}

/// The lines finished between two looks: rows the screen scrolled by are
/// found by matching what was above the old cursor, and the rows from the
/// old cursor's line to the new cursor's are new. The old cursor's line is
/// left out when it held text then: a prompt, and what was typed after it.
fn finished(before: &[String], was: usize, now: &[String], cursor: usize) -> Vec<String> {
    let Some(shift) = scrolled(before, was, now) else {
        return Vec::new();
    };
    let start = was - shift;
    let prompt = before.get(was).is_some_and(|line| !line.trim().is_empty());
    let first = start + usize::from(prompt);
    now.get(first..cursor.min(now.len()))
        .unwrap_or_default()
        .iter()
        .map(|line| line.trim_end().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// How many rows the screen scrolled since `before`: the fewest whose
/// removal lines the rows above the old cursor `was` up with `now`. `None`
/// when the old cursor's row isn't on the screen at all.
fn scrolled(before: &[String], was: usize, now: &[String]) -> Option<usize> {
    let above = before.get(..was)?;
    (0..=was).find(|shift| {
        let kept = &above[*shift..];
        now.get(..kept.len()).is_some_and(|rows| rows == kept)
    })
}

/// `lines` as one announcement: up to [`MAX_CHARS`], then how many lines
/// were left unsaid.
pub(super) fn utterance(lines: &[String]) -> String {
    let mut said = String::new();
    let mut count = 0;
    for line in lines {
        let room = MAX_CHARS.saturating_sub(said.chars().count());
        if line.chars().count() + usize::from(count > 0) > room {
            if count == 0 {
                said = line.chars().take(MAX_CHARS).collect();
                said.push('…');
                count = 1;
            }
            break;
        }
        if count > 0 {
            said.push('\n');
        }
        said.push_str(line);
        count += 1;
    }
    let left = lines.len() - count;
    match left {
        0 => said,
        1 => format!("{said}\n…and 1 more line"),
        _ => format!("{said}\n…and {left} more lines"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn lines_a_command_prints_are_finished_and_its_prompt_is_not() {
        let before = rows(&["$ ls", "", ""]);
        let now = rows(&["$ ls", "a.txt", "b.txt", "$"]);
        assert_eq!(finished(&before, 0, &now, 3), ["a.txt", "b.txt"]);
    }

    #[test]
    fn typing_on_the_prompt_line_is_never_said() {
        let before = rows(&["$ l", ""]);
        let now = rows(&["$ ls", ""]);
        assert!(finished(&before, 0, &now, 0).is_empty());
    }

    #[test]
    fn output_that_scrolls_the_screen_is_found_past_the_scroll() {
        let before = rows(&["one", "two", "three", ""]);
        let now = rows(&["three", "four", "five", ""]);
        assert_eq!(finished(&before, 3, &now, 3), ["four", "five"]);
    }

    #[test]
    fn a_line_started_on_an_empty_cursor_line_is_said() {
        let before = rows(&["$ make", ""]);
        let now = rows(&["$ make", "done", ""]);
        assert_eq!(finished(&before, 1, &now, 2), ["done"]);
    }

    #[test]
    fn lines_inside_the_window_are_one_announcement() {
        let mut output = Output::default();
        output.add(vec!["a".to_owned()], 1.0);
        output.add(vec!["b".to_owned()], 1.1);
        output.add(vec!["c".to_owned()], 1.2);
        assert!(matches!(output.due(1.2), Due::Wait(_)));
        assert_eq!(output.due(1.31), Due::Say("a\nb\nc".to_owned()));
        assert_eq!(output.due(2.0), Due::Nothing, "said once");
    }

    #[test]
    fn a_long_burst_is_cut_and_counted() {
        let lines: Vec<String> = (0..40)
            .map(|n| format!("line {n:02} {}", "x".repeat(20)))
            .collect();
        let said = utterance(&lines);
        assert!(said.chars().count() <= MAX_CHARS + 30, "{said}");
        assert!(said.starts_with("line 00"));
        assert!(said.ends_with("more lines"), "{said}");
        let one = utterance(&["y".repeat(900)]);
        assert_eq!(one.chars().count(), MAX_CHARS + 1);
        assert!(one.ends_with('…'));
    }
}
