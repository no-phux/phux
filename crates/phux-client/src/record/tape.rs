//! [`Tape`]: what a terminal shows, as the events of an asciicast.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phux_record::MarkInbox;
use phux_record::cast::{CastEvent, EventCode};

use super::HeadlessRecording;

/// `x` event data when the exit status is unknown: numeric, and no real
/// `_exit(n)` produces it.
const UNKNOWN_EXIT_STATUS: &str = "-1";

/// The recording so far.
#[derive(Debug)]
pub struct Tape {
    started_unix: u64,
    /// The first snapshot's dimensions: the cast header's geometry.
    opening: Option<(u16, u16)>,
    /// The last reported dimensions; distinguishes a resize from a resync.
    dims: Option<(u16, u16)>,
    events: Vec<CastEvent>,
    /// Bytes held back because they are an incomplete UTF-8 sequence.
    tail: Vec<u8>,
}

impl Tape {
    /// An empty one that starts now.
    #[must_use]
    pub fn starts_now() -> Self {
        let started_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        Self {
            started_unix,
            opening: None,
            dims: None,
            events: Vec::new(),
            tail: Vec::new(),
        }
    }

    /// How many events it has.
    #[must_use]
    pub const fn events(&self) -> usize {
        self.events.len()
    }

    /// The program ended. This stays the last event.
    pub fn exit(&mut self, status: Option<i32>, elapsed: Duration) {
        self.flush_tail(elapsed);
        let status = status.map(|status| status.to_string());
        let status = status.unwrap_or_else(|| UNKNOWN_EXIT_STATUS.to_owned());
        self.push(elapsed, EventCode::Exit, status);
    }

    /// Absorb a whole screen and its size: the first seeds the header at `t = 0`;
    /// a later one emits `r` only if the dimensions changed (else it is a
    /// lag-recovery resync).
    pub fn snapshot(&mut self, cols: u16, rows: u16, replay: &[u8], elapsed: Duration) {
        let at = match self.dims {
            None => {
                self.opening = Some((cols, rows));
                self.dims = Some((cols, rows));
                Duration::ZERO
            }
            Some(previous) => {
                if previous != (cols, rows) {
                    self.dims = Some((cols, rows));
                    // The resize precedes the bytes that assume it.
                    self.flush_tail(elapsed);
                    self.push(elapsed, EventCode::Resize, format!("{cols}x{rows}"));
                }
                elapsed
            }
        };
        self.output(replay, at);
    }

    /// Absorb terminal bytes, decoding as much valid UTF-8 as is available.
    pub fn output(&mut self, bytes: &[u8], elapsed: Duration) {
        let text = self.decode(bytes);
        if text.is_empty() {
            return;
        }
        self.push(elapsed, EventCode::Output, text);
    }

    /// Labels posted since the last look become `m` events, the pane's end
    /// staying last. An inbox that cannot be read is given up.
    pub fn take_marks(&mut self, marks: &mut Option<MarkInbox>, elapsed: Duration) {
        let Some(inbox) = marks else { return };
        match inbox.poll() {
            Ok(labels) => {
                let ended = self.events.pop_if(|event| event.code == EventCode::Exit);
                let ended_ms = ended.as_ref().map(|event| event.time_ms);
                let at = ended_ms.map_or(elapsed, Duration::from_millis);
                for label in labels {
                    self.push(at, EventCode::Marker, label);
                }
                self.events.extend(ended);
            }
            Err(err) => {
                tracing::warn!(error = %err, "recording marker inbox could not be read");
                *marks = None;
            }
        }
    }

    /// Emit any residual carry as U+FFFD before a non-output event: a
    /// truncated tail shows the damage rather than vanishing (as
    /// `CastWriter::finish` does).
    fn flush_tail(&mut self, elapsed: Duration) {
        if !self.tail.is_empty() {
            self.tail.clear();
            self.push(elapsed, EventCode::Output, "\u{fffd}".to_owned());
        }
    }

    fn push(&mut self, at: Duration, code: EventCode, data: String) {
        let time_ms = u64::try_from(at.as_millis()).unwrap_or(u64::MAX);
        self.events.push(CastEvent {
            time_ms,
            code,
            data,
        });
    }

    /// Decode `bytes` against the pending carry, retaining an incomplete
    /// trailing sequence for the next frame (characters straddle frames).
    /// Mirrors `CastWriter::output`'s carry in `phux-record`.
    fn decode(&mut self, bytes: &[u8]) -> String {
        self.tail.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.tail) {
                Ok(text) => {
                    out.push_str(text);
                    self.tail.clear();
                    return out;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    out.push_str(std::str::from_utf8(&self.tail[..valid]).unwrap_or_default());
                    match err.error_len() {
                        // A prefix of a legal sequence: hold it.
                        None => {
                            self.tail.drain(..valid);
                            return out;
                        }
                        // Invalid: one U+FFFD, then keep going.
                        Some(bad) => {
                            out.push('\u{fffd}');
                            self.tail.drain(..valid.saturating_add(bad));
                        }
                    }
                }
            }
        }
    }

    /// Close it, flushing a truncated trailing sequence.
    #[must_use]
    pub fn finish(mut self) -> HeadlessRecording {
        let at = self
            .events
            .last()
            .map_or(Duration::ZERO, |last| Duration::from_millis(last.time_ms));
        self.flush_tail(at);
        // No snapshot seen: report 0x0 rather than invent a geometry.
        let (cols, rows) = self.opening.unwrap_or((0, 0));
        HeadlessRecording {
            cols,
            rows,
            started_unix: self.started_unix,
            events: self.events,
        }
    }
}
