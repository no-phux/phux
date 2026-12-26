//! Poll-floor wait primitive (ADR-0022 §4).
//!
//! Polls the side-effect-free [`get_screen`] read until a condition holds:
//! no shell integration or new wire frames, safe on a pane another client
//! uses. Conditions run client-side: new ones are code, not a wire enum.
//!
//! Every condition matches [`match_lines`] (rows as *written*, soft wraps
//! joined), never `ScreenState::lines`: a needle straddling a wrap is absent
//! from painted rows, and matching those would hang to the timeout.
//!
//! [`get_screen`]: crate::snapshot::get_screen

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use phux_core::screen::{ROW_WINDOW_ALL, ScreenState, SemanticContent, row_window};
use phux_protocol::ids::ResourceId;
use regex::Regex;
use tokio::time::Instant;

use crate::attach::AttachError;
use crate::deadline::Deadline;
use crate::snapshot::ScreenPollConnection;

#[cfg(test)]
mod deadline_tests;
mod document;
mod screens;
mod wake;

pub use document::WaitDocument;
use screens::Polled;
pub use screens::Screens;

/// Default gap between polls; a text wait also wakes on pane output.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(150);

/// Floor on the adaptive [`Condition::Idle`] poll interval.
const MIN_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Default dwell for [`Condition::Idle`].
pub const DEFAULT_IDLE_DWELL: Duration = Duration::from_millis(500);

/// A `--regex` pattern, compiled at argument-parse time so a bad pattern is
/// a usage error before the command runs, not a wait that never matches.
#[derive(Debug, Clone)]
pub struct MatchRegex(Regex);

impl MatchRegex {
    /// The pattern as the caller wrote it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Whether one logical `line` matches (`^`/`$` anchor to the line).
    #[must_use]
    pub fn is_match(&self, line: &str) -> bool {
        self.0.is_match(line)
    }
}

impl FromStr for MatchRegex {
    /// The compile diagnostic, rendered by clap as the usage error's cause.
    type Err = String;

    fn from_str(pattern: &str) -> Result<Self, Self::Err> {
        Regex::new(pattern).map(Self).map_err(|err| err.to_string())
    }
}

/// How much of the pane a condition is matched against. The default is the
/// viewport only, every row.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchScope {
    /// `None` reads the viewport only. `Some(n)` also requests the last `n`
    /// history rows and narrows the search to the last `n` logical lines
    /// with content ([`ROW_WINDOW_ALL`] = all retained history). Unlike
    /// `snapshot --tail`, the viewport is not a floor: this scopes a search.
    pub tail: Option<u32>,
    /// Skip logical lines carrying an OSC-133 `Input` mark (the shell's echo
    /// of the typed command). Needs per-cell marks; without any, nothing is
    /// skipped (see [`has_semantic_marks`]).
    pub output_only: bool,
}

impl MatchScope {
    /// The `request_scrollback` argument the read needs to cover this scope.
    #[must_use]
    pub const fn history_request(&self) -> Option<u32> {
        self.tail
    }

    /// Whether the read must ask for per-cell semantic marks.
    #[must_use]
    pub const fn wants_cells(&self) -> bool {
        self.output_only
    }
}

/// What a poll loop waits for, evaluated against each fresh screen.
#[derive(Debug, Clone)]
pub enum Condition {
    /// Met once any logical line contains this substring.
    Contains(String),
    /// Met once any logical line matches this pattern (one line at a time).
    Matches(MatchRegex),
    /// Met once the matched lines hold still this long. The poll gap shrinks
    /// toward `dwell / 4` so a small dwell is honored. A pane that changes on
    /// every poll (a spinner, a clock) never settles; wait on text instead.
    Idle(Duration),
}

/// The poll gap for `condition` under the caller's `requested` ceiling:
/// `requested` for text conditions, `dwell / 4` clamped to
/// `[MIN_POLL_INTERVAL, requested]` for [`Condition::Idle`].
fn effective_interval(condition: &Condition, requested: Duration) -> Duration {
    match condition {
        Condition::Contains(_) | Condition::Matches(_) => requested,
        // Not `clamp`: that panics when `requested` is below the floor.
        Condition::Idle(dwell) => (*dwell / 4).max(MIN_POLL_INTERVAL).min(requested),
    }
}

/// Whether `screen` carries any OSC-133 semantic mark. `false` means
/// [`MatchScope::output_only`] has nothing to filter on, which callers
/// report rather than refuse.
#[must_use]
pub fn has_semantic_marks(screen: &ScreenState) -> bool {
    screen
        .cells
        .as_ref()
        .is_some_and(|cells| cells.iter().any(|cell| cell.semantic.is_some()))
}

/// Per viewport row: does the row carry an OSC-133 `Input` mark? (History
/// rows are never marked.)
fn input_marked_rows(screen: &ScreenState) -> Vec<bool> {
    let mut marked = vec![false; screen.lines.len()];
    let Some(cells) = screen.cells.as_ref() else {
        return marked;
    };
    for cell in cells {
        if matches!(cell.semantic, Some(SemanticContent::Input))
            && let Some(slot) = marked.get_mut(usize::from(cell.row))
        {
            *slot = true;
        }
    }
    marked
}

const INPUT_TAG: &str = "i";
const OUTPUT_TAG: &str = "o";

/// Per logical line of [`ScreenState::unwrapped_rows`]: did any row of its
/// run carry an `Input` mark? Computed by unwrapping a shadow stream of
/// one-character tags with the same wrap bits, so the runs line up with the
/// real unwrapper by construction.
fn input_marked_lines(screen: &ScreenState) -> Vec<bool> {
    let shadow = ScreenState {
        scrollback: vec![OUTPUT_TAG.to_owned(); screen.scrollback.len()],
        lines: input_marked_rows(screen)
            .into_iter()
            .map(|marked| if marked { INPUT_TAG } else { OUTPUT_TAG }.to_owned())
            .collect(),
        soft_wrap: screen.soft_wrap.clone(),
        ..ScreenState::default()
    };
    shadow
        .unwrapped_rows()
        .iter()
        .map(|tags| tags.contains(INPUT_TAG))
        .collect()
}

/// The lines a [`Condition`] is matched against: rows as written, narrowed
/// by `scope`.
///
/// Unwrap first (a run can straddle the history seam), then
/// window logical lines, then filter input, so `--tail N` means the pane's
/// last N lines.
#[must_use]
pub fn match_lines(screen: &ScreenState, scope: &MatchScope) -> Vec<String> {
    let mut rows = screen.unwrapped_rows();
    let trimmed = if scope.tail.is_some() {
        // Blank rows below the cursor are padding; counting them would make
        // a small window match nothing. Only windowed reads trim, so the
        // default projection stays byte-identical to the grid.
        let content = rows
            .iter()
            .rposition(|row| !row.trim().is_empty())
            .map_or(0, |last| last.saturating_add(1));
        let trimmed = rows.len().saturating_sub(content);
        rows.truncate(content);
        trimmed
    } else {
        0
    };
    let (lines, _truncated) = row_window(rows, scope.tail.unwrap_or(ROW_WINDOW_ALL));
    if !scope.output_only {
        return lines;
    }
    // The mask covers the untrimmed stream: align past the dropped front.
    let marked = input_marked_lines(screen);
    let kept = marked.len().saturating_sub(trimmed);
    let dropped = kept.saturating_sub(lines.len());
    lines
        .into_iter()
        .enumerate()
        .filter(|(i, _)| {
            !marked
                .get(i.saturating_add(dropped))
                .copied()
                .unwrap_or(false)
        })
        .map(|(_, line)| line)
        .collect()
}

/// Tracks whether the matched lines have held still for a dwell.
#[derive(Debug)]
struct IdleTracker {
    last: Option<Vec<String>>,
    stable_since: Instant,
}

impl IdleTracker {
    const fn new(now: Instant) -> Self {
        Self {
            last: None,
            stable_since: now,
        }
    }

    /// Record `lines` at `now`; `true` once unchanged for `dwell`. A first or
    /// changed observation resets the clock.
    fn observe(&mut self, lines: &[String], now: Instant, dwell: Duration) -> bool {
        if self.last.as_deref() == Some(lines) {
            now.duration_since(self.stable_since) >= dwell
        } else {
            self.stable_since = now;
            self.last = Some(lines.to_vec());
            false
        }
    }
}

/// The predicate the poll loop runs (and the tests run).
fn condition_met(
    condition: &Condition,
    lines: &[String],
    idle: &mut IdleTracker,
    now: Instant,
) -> bool {
    match condition {
        Condition::Contains(needle) => lines.iter().any(|line| line.contains(needle.as_str())),
        Condition::Matches(pattern) => lines.iter().any(|line| pattern.is_match(line)),
        Condition::Idle(dwell) => idle.observe(lines, now, *dwell),
    }
}

/// Why [`poll_until`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    /// The [`Condition`] was satisfied.
    Met,
    /// The overall timeout elapsed before the condition held.
    TimedOut,
}

/// The result of a poll loop.
#[derive(Debug, Clone)]
pub struct WaitResult {
    /// Why polling stopped.
    pub outcome: WaitOutcome,
    /// The most recent completed screen read (default if none completed).
    pub screen: ScreenState,
    /// Number of screen reads performed.
    pub polls: u32,
}

/// Poll `terminal_id` until `condition` holds or `timeout` elapses (`None`
/// waits forever), with the default [`MatchScope`]. A timeout is
/// [`WaitOutcome::TimedOut`], not an error.
///
/// # Errors
///
/// Propagates [`AttachError`] from the screen read.
pub async fn poll_until(
    socket: &Path,
    terminal_id: ResourceId,
    condition: &Condition,
    timeout: Option<Duration>,
    interval: Duration,
) -> Result<WaitResult, AttachError> {
    poll_until_scoped_with_deadline(
        socket,
        terminal_id,
        condition,
        Deadline::new(timeout),
        interval,
        &MatchScope::default(),
    )
    .await
}

/// However short a wait's budget, its first screen read gets at least this
/// long from the budget's start, so a zero timeout means "check once, now".
pub const FIRST_READ_FLOOR: Duration = Duration::from_secs(2);

/// [`poll_until`] with an explicit scope and a budget that also bounds
/// connection setup; the first read is bounded by the budget raised to
/// [`FIRST_READ_FLOOR`]. One connection is reused across polls.
pub async fn poll_until_scoped_with_deadline(
    socket: &Path,
    terminal_id: ResourceId,
    condition: &Condition,
    deadline: Deadline,
    interval: Duration,
    scope: &MatchScope,
) -> Result<WaitResult, AttachError> {
    let screens = Polled {
        connection: ScreenPollConnection::new(socket),
        wake: matches!(condition, Condition::Contains(_) | Condition::Matches(_))
            .then(|| wake::OutputWake::spawn(socket, terminal_id.clone(), scope)),
        terminal_id,
    };
    poll(condition, deadline, interval, scope, screens).await
}

/// The loop itself.
///
/// # Errors
///
/// Those of [`Screens::read`].
pub async fn poll<S: Screens>(
    condition: &Condition,
    deadline: Deadline,
    interval: Duration,
    scope: &MatchScope,
    mut screens: S,
) -> Result<WaitResult, S::Error> {
    let start = Instant::now();
    let mut polls: u32 = 0;
    let mut idle = IdleTracker::new(start);
    let interval = effective_interval(condition, interval);
    let mut screen = ScreenState::default();
    let mut last_lines = None;

    loop {
        let read = screens.read(scope.history_request(), scope.wants_cells());
        let budget = if polls == 0 {
            deadline.floored(FIRST_READ_FLOOR)
        } else {
            deadline
        };
        let Some(read) = budget.run(read).await else {
            break;
        };
        screen = read?;
        polls = polls.saturating_add(1);
        let lines = match_lines(&screen, scope);
        if condition_met(condition, &lines, &mut idle, Instant::now()) {
            return Ok(WaitResult {
                outcome: WaitOutcome::Met,
                screen,
                polls,
            });
        }
        // A pane still changing may be mid-burst with its `dirty` missed.
        let changed = last_lines.as_ref() != Some(&lines);
        last_lines = Some(lines);
        if deadline
            .run(screens.pause(interval, changed))
            .await
            .is_none()
        {
            break;
        }
    }
    Ok(WaitResult {
        outcome: WaitOutcome::TimedOut,
        screen,
        polls,
    })
}

#[cfg(test)]
mod tests;
