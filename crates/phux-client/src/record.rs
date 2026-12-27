//! Headless terminal capture: the observer half of session recording
//! (ADR-0060).
//!
//! Subscribes to one Terminal with `ATTACH_RESOURCE`
//! (`docs/protocol.md#commands-events-resources`), a non-resizing
//! observer subscription, and projects the pushed
//! frames into asciicast events. It must never send [`FrameKind::Attach`] or
//! [`FrameKind::ViewportResize`]: from a TTY-less recorder those would shrink
//! the live session to 80x24.
//!
//! The recorder negotiates [`ColorSupport::TrueColor`] so the server does not
//! downsample and the captured bytes are the PTY's verbatim. Timing
//! resolution is the server's output pacing, and a mid-session recording
//! opens on the viewport, not the scrollback.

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

#[cfg(test)]
mod tests;
