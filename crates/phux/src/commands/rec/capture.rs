//! Live pane capture, including progress and bootstrap validation.

use std::io::{self, Write as _};
use std::time::Duration;

use phux_record::cast::{CastEvent, CastHeader};

/// How often the headless capture repaints its stderr progress line.
const PROGRESS_PERIOD: Duration = Duration::from_millis(250);

/// The live counter of a recording on stderr, rewritten in place. It is shown
/// on a terminal alone: piped into a log it is a run-on line of repeats, and
/// under `--json` stderr is for diagnostics.
pub(crate) struct Counter {
    is_shown: bool,
    last: Option<Duration>,
}

impl Counter {
    pub(crate) fn new(json: bool) -> Self {
        Self {
            is_shown: !json && io::IsTerminal::is_terminal(&io::stderr()),
            last: None,
        }
    }

    pub(crate) fn show(&mut self, elapsed: Duration, what: impl std::fmt::Display) {
        let is_soon = |last| elapsed.saturating_sub(last) < PROGRESS_PERIOD;
        if !self.is_shown || self.last.is_some_and(is_soon) {
            return;
        }
        self.last = Some(elapsed);
        // In-place recording progress is terminal control, not a diagnostic.
        eprint!("\rrecording... {}s ({what})", elapsed.as_secs());
        let _ = io::stderr().flush();
    }

    /// Close its line, so that what is said next does not land on it.
    pub(crate) fn done(&self) {
        if self.is_shown {
            eprintln!();
        }
    }
}

/// Project a capture onto a cast header and timeline. Zero dimensions mean
/// the priming snapshot never landed, so they are refused rather than written as
/// an unplayable 0x0 cast.
pub(crate) fn into_timeline(
    recording: phux_client::record::HeadlessRecording,
    idle_limit: Option<f64>,
) -> Result<(CastHeader, Vec<CastEvent>), String> {
    if recording.cols == 0 || recording.rows == 0 {
        return Err(format!(
            "the pane's opening snapshot never arrived (server reported a \
             {}x{} grid), so there is nothing playable to write",
            recording.cols, recording.rows
        ));
    }
    Ok((
        CastHeader {
            cols: recording.cols,
            rows: recording.rows,
            timestamp: Some(recording.started_unix),
            idle_time_limit: idle_limit,
            command: None,
            title: None,
            // The recorder is an observer on another process's terminal; its
            // own environment says nothing true about the pane, so claiming a
            // TERM here would be a lie.
            env: std::collections::BTreeMap::new(),
            theme: None,
        },
        recording.events,
    ))
}
