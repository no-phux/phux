//! A recorded session (ADR-0060): what was seen of a terminal, as asciicast
//! events.
//!
//! Timing resolution is the server's output pacing, and a recording that begins
//! in the middle of a session opens on the viewport, not the scrollback.

use phux_record::cast::CastEvent;

mod tape;

pub use tape::Tape;

/// A finished headless capture, ready to be serialized as an asciicast.
///
/// `cols`/`rows` come from the first `BOOTSTRAP_BEGIN`, and `events` use
/// `phux-record`'s absolute-millisecond timebase with `t = 0` at bootstrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessRecording {
    /// Grid width the recording must be replayed at.
    pub cols: u16,
    /// Grid height the recording must be replayed at.
    pub rows: u16,
    /// Wall-clock start of the capture, as Unix seconds — the asciicast
    /// header's `timestamp` key.
    pub started_unix: u64,
    /// The captured events, in arrival order.
    pub events: Vec<CastEvent>,
}
