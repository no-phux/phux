//! `phux run`: run a command in a pane and capture its exit code, output,
//! and duration (ADR-0022 §3).
//!
//! libghostty does not retain the `OSC 133;D` exit status, so the command is
//! bracketed with two printed sentinels and `$?` is parsed off the screen:
//!
//! ```text
//! printf '<BEGIN>\n'; <cmd>; printf '\n<RC>=%d=END\n' $?
//! ```
//!
//! Each sentinel prints on its own row; the typed echo carries a literal
//! `%d`, so only the printed marker parses. A per-run nonce plus last-match
//! scanning keeps stale markers out. The line is POSIX except in fish, which
//! rejects `$?` at parse time and gets `$status` instead.
//!
//! Markers are matched on [`ScreenState::unwrapped_rows`], never raw `lines`:
//! a sentinel longer than a narrow pane is soft-wrapped across rows and would
//! otherwise never match (ADR-0077 §2).
//!
//! Because this is a typed command line, `run` first checks that a shell is
//! in the foreground and refuses otherwise; `force` opts out.

use std::time::Duration;

use phux_core::screen::{ROW_WINDOW_ALL, ScreenState};
use schemars::JsonSchema;
use serde::Serialize;

use crate::agent_meta::ShellAvailability;
use crate::deadline::Deadline;
use crate::wait::{DEFAULT_POLL_INTERVAL, Screens};

/// A completed command's result — the agent-facing contract for `run`
/// (ADR-0022 §3). `exit_code == n` for a child that did `_exit(n)`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RunResult {
    /// The command line as submitted (without the sentinels).
    pub command: String,
    /// The child's exit code, parsed from the sentinel.
    pub exit_code: i32,
    /// Captured stdout/stderr as it appeared on screen, between the
    /// `BEGIN` and `RC` markers. See `truncated`.
    pub output: String,
    /// Milliseconds from the start of the time budget to sentinel-seen: an
    /// upper bound on the child's runtime.
    pub duration_ms: u64,
    /// `true` when the `BEGIN` marker was not in the captured span (even
    /// with retained scrollback), or the command ended its shell, so `output`
    /// is what was last seen of it.
    pub truncated: bool,
}

/// The `run --json` document and `phux_run`'s output: the result, then its
/// `schema_version`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunDocument<'a> {
    /// The completed command's result.
    #[serde(flatten)]
    pub result: &'a RunResult,
    /// Document version; additive fields do not bump it.
    pub schema_version: crate::agent::document::V1,
}

/// What came of one run.
#[derive(Debug, Clone)]
pub enum RunOutcome {
    /// The sentinel was seen; the command finished.
    Completed(RunResult),
    /// The available-shell precondition failed, so nothing was typed.
    Refused {
        /// The command line that was not submitted.
        command: String,
        /// What the precondition established. Never
        /// [`ShellAvailability::Available`].
        availability: ShellAvailability,
    },
    /// The timeout elapsed before the sentinel appeared. Carries the last
    /// screen so the caller can show what the command was doing.
    TimedOut {
        /// The command line as submitted.
        command: String,
        /// Wall-clock from the start of the budget to giving up, in
        /// milliseconds.
        duration_ms: u64,
        /// How much of the command line reached the pane.
        submission: Submission,
        /// The last completed screen read, or an empty default screen.
        screen: Box<ScreenState>,
    },
}

/// How much of a run's command line reached the pane before it gave up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submission {
    /// Nothing was sent: the budget ran out while connecting, resolving, or
    /// before the first input event.
    NotSent,
    /// Sending began but did not finish, even with [`SUBMIT_GRACE`]: the pane
    /// may hold part of the command line, unsubmitted.
    Partial,
    /// The whole command line and its Enter were acknowledged.
    Complete,
}

/// Extra time a submission that has already started gets past the deadline.
///
/// Input is never started after the deadline, but once started the line and
/// its Enter get this long, so a typed-but-unsubmitted line is avoided.
pub const SUBMIT_GRACE: Duration = Duration::from_secs(2);

/// The history window of the one read after the `RC` sentinel (every
/// retained row); the poll itself stays the cheap viewport read.
const CAPTURE_HISTORY: Option<u32> = Some(ROW_WINDOW_ALL);

/// The printed `BEGIN` marker for `nonce` (own logical row; it soft-wraps in a
/// pane narrower than the marker, so match it on unwrapped rows).
fn begin_marker(nonce: &str) -> String {
    format!("PHUXrun{nonce}BEGIN")
}

/// The stable prefix of the printed `RC` marker. Output form:
/// `<prefix><code>=END`.
fn rc_prefix(nonce: &str) -> String {
    format!("PHUXrun{nonce}RC=")
}

/// The exit-status expression for the pane shell named `foreground`: fish
/// refuses to parse `$?`, so a line using it would run nothing.
fn status_var(foreground: Option<&str>) -> &'static str {
    if foreground == Some("fish") {
        "$status"
    } else {
        "$?"
    }
}

/// Build the shell line to submit: a `BEGIN` sentinel, the user command,
/// then an `RC` sentinel carrying the exit code, as the `shell` in the
/// foreground writes it — each `printf` on its own fresh row.
#[must_use]
pub fn command_line(cmd: &str, nonce: &str, shell: Option<&str>) -> String {
    let status = status_var(shell);
    format!(
        "printf '{}\\n'; {cmd}; printf '\\n{}%d=END\\n' {status}",
        begin_marker(nonce),
        rc_prefix(nonce),
    )
}

/// Scan `lines` for the *last* `RC` sentinel and parse its exit code,
/// returning `(row_index, code)`; the echo row's literal `%d` never parses.
fn parse_rc(lines: &[String], nonce: &str) -> Option<(usize, i32)> {
    let prefix = rc_prefix(nonce);
    for (i, line) in lines.iter().enumerate().rev() {
        let Some(after) = line.split(prefix.as_str()).nth(1) else {
            continue;
        };
        if let Some(code_str) = after.split("=END").next()
            && let Ok(code) = code_str.parse::<i32>()
        {
            return Some((i, code));
        }
    }
    None
}

/// The rows strictly between the printed `BEGIN` marker and the `RC` row, or
/// best-effort trailing context with `truncated` when `BEGIN` is absent.
fn extract_output(lines: &[String], rc_idx: usize, nonce: &str) -> (String, bool) {
    let begin = begin_marker(nonce);
    // The printed BEGIN row is the *last* BEGIN above the RC row (the typed
    // echo of the `printf '...BEGIN\n'` sits higher and may have wrapped).
    let begin_idx = lines[..rc_idx]
        .iter()
        .rposition(|l| l.contains(begin.as_str()));
    begin_idx.map_or_else(
        || (lines[..rc_idx].join("\n").trim_end().to_owned(), true),
        |b| (lines[b + 1..rc_idx].join("\n").trim_end().to_owned(), false),
    )
}

/// Read the screen until the `RC` sentinel for `nonce` appears or the
/// absolute deadline elapses.
///
/// # Errors
///
/// Those of [`Screens::read`].
pub async fn watch_for_end<S: Screens>(
    cmd: &str,
    nonce: &str,
    deadline: Deadline,
    mut screens: S,
) -> Result<RunOutcome, S::Error> {
    let start = deadline.started_at();
    let mut screen = ScreenState::default();
    loop {
        let Some(now) = deadline.run(screens.read(None, false)).await else {
            break;
        };
        screen = now?;
        let rows = screen.unwrapped_rows();
        if let Some((idx, code)) = parse_rc(&rows, nonce) {
            // Stamped before the capture read, which is not the child's time.
            let duration_ms = phux_perf::duration_ms(start.elapsed());
            let (output, truncated) = capture_span(&mut screens, nonce, deadline)
                .await
                .unwrap_or_else(|| extract_output(&rows, idx, nonce));
            return Ok(RunOutcome::Completed(RunResult {
                command: cmd.to_owned(),
                exit_code: code,
                output,
                duration_ms,
                truncated,
            }));
        }
        if deadline
            .run(tokio::time::sleep(DEFAULT_POLL_INTERVAL))
            .await
            .is_none()
        {
            break;
        }
    }
    Ok(timed_out(cmd, deadline, Submission::Complete, screen))
}

/// Read the screen again with its scrollback and extract the whole `BEGIN..RC`
/// span, so output longer than the viewport is not truncated.
///
/// `None` (the read failed, expired, or lacks this run's sentinel) falls back
/// to the viewport extraction, keeping the exit code.
async fn capture_span(
    screens: &mut impl Screens,
    nonce: &str,
    deadline: Deadline,
) -> Option<(String, bool)> {
    let screen = deadline
        .run(screens.read(CAPTURE_HISTORY, false))
        .await?
        .ok()?;
    let rows = screen.unwrapped_rows();
    let (rc_idx, _) = parse_rc(&rows, nonce)?;
    Some(extract_output(&rows, rc_idx, nonce))
}

/// A command that ended the shell it ran in, which so never printed its `RC`
/// sentinel. The shell's `exit_code` is the command's, and the output is what
/// the last `screen` had of it, so it always counts as truncated.
#[must_use]
pub fn ended_its_shell(
    cmd: &str,
    nonce: &str,
    deadline: Deadline,
    exit_code: i32,
    screen: &ScreenState,
) -> RunOutcome {
    let rows = screen.unwrapped_rows();
    // Without BEGIN those rows may be of what ran before.
    let (output, cut) = extract_output(&rows, rows.len(), nonce);
    RunOutcome::Completed(RunResult {
        command: cmd.to_owned(),
        exit_code,
        output: if cut { String::new() } else { output },
        duration_ms: phux_perf::duration_ms(deadline.started_at().elapsed()),
        truncated: true,
    })
}

/// Giving up, with what of the line got there.
#[must_use]
pub fn timed_out(
    cmd: &str,
    deadline: Deadline,
    submission: Submission,
    screen: ScreenState,
) -> RunOutcome {
    RunOutcome::TimedOut {
        command: cmd.to_owned(),
        duration_ms: phux_perf::duration_ms(deadline.started_at().elapsed()),
        submission,
        screen: Box::new(screen),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_brackets_with_begin_and_rc_sentinels() {
        assert_eq!(
            command_line("ls -la", "42", Some("zsh")),
            "printf 'PHUXrun42BEGIN\\n'; ls -la; printf '\\nPHUXrun42RC=%d=END\\n' $?"
        );
    }

    /// fish rejects `$?` when it parses the line, so nothing would run.
    #[test]
    fn a_fish_pane_gets_its_own_status_variable() {
        assert_eq!(
            command_line("ls", "42", Some("fish")),
            "printf 'PHUXrun42BEGIN\\n'; ls; printf '\\nPHUXrun42RC=%d=END\\n' $status"
        );
        assert_eq!(status_var(None), "$?");
    }

    /// The echo row (literal `%d`) never parses, and the last printed
    /// marker beats a stale one with the same nonce.
    #[test]
    fn parse_rc_reads_only_the_last_printed_marker() {
        let echo = "❯ printf 'PHUXrun7BEGIN\\n'; false; printf '\\nPHUXrun7RC=%d=END\\n' $?";
        let rows = |lines: &[&str]| lines.iter().map(|&l| l.to_owned()).collect::<Vec<_>>();
        for (lines, expected) in [
            (rows(&[echo]), None),
            (
                rows(&[echo, "PHUXrun7BEGIN", "PHUXrun7RC=1=END"]),
                Some((2, 1)),
            ),
            (
                rows(&[
                    "PHUXrun7RC=0=END",
                    "PHUXrun7BEGIN",
                    "new",
                    "PHUXrun7RC=3=END",
                ]),
                Some((3, 3)),
            ),
        ] {
            assert_eq!(parse_rc(&lines, "7"), expected, "{lines:?}");
        }
    }

    #[test]
    fn extract_output_takes_the_rows_between_begin_and_rc() {
        let rows = |lines: &[&str]| lines.iter().map(|&l| l.to_owned()).collect::<Vec<_>>();
        let whole = rows(&["echo row", "PHUXrun7BEGIN", "hi", "PHUXrun7RC=0=END"]);
        assert_eq!(extract_output(&whole, 3, "7"), ("hi".to_owned(), false));
        let scrolled = rows(&["scrolled", "more output", "PHUXrun7RC=0=END"]);
        assert!(
            extract_output(&scrolled, 2, "7").1,
            "BEGIN absent is truncated"
        );
    }
}
