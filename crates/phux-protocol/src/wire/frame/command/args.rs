//! Argument and reply payload types the [`Command`] variants carry.

#[cfg(doc)]
use super::{Command, ErrorCode};

/// The size a subscriber shows a Terminal at.
///
/// Sent with [`Command::AttachResource`] so its first screen is captured at
/// that size rather than resized and sent again. Send only to a server
/// advertising
/// [`ServerFeatureExt2::AttachSize`](crate::caps::ServerFeatureExt2::AttachSize).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttachSize {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// Cell size in pixels, as `RESIZE_TERMINAL` carries it; `None` keeps
    /// the server's (wire `0 x 0`).
    pub cell_px: Option<(u16, u16)>,
}

/// Scope argument for [`Command::GetState`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StateScope {
    /// Snapshot the entire server (every Terminal the caller may see).
    Server,
}

wire_enum! { to_u8 / from_u8;
/// Acquisition mode for [`Command::AcquireInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputMode {
    /// Grant only if the lease is free; otherwise
    /// [`ErrorCode::InputLeaseHeld`].
    Cooperative = 0,
    /// Preempt the current holder.
    Seize = 1,
}
}

wire_enum! { to_u8 / from_u8;
/// A POSIX signal for a Terminal's process group via
/// [`Command::SignalTerminal`]. Unlike `KILL_RESOURCE`, the pane
/// stays addressable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TerminalSignal {
    /// SIGINT — the Ctrl-C equivalent; lets the process clean up.
    Interrupt = 0,
    /// SIGSTOP — pause the process group; fully reversible via `Resume`.
    Freeze = 1,
    /// SIGCONT — resume a frozen process group.
    Resume = 2,
    /// SIGTERM — request graceful termination.
    Terminate = 3,
    /// SIGKILL — force termination.
    Kill = 4,
}
}

wire_enum! { to_u8 / from_u8;
/// Lifecycle evidence supplied by an integration hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportedAgentState {
    /// A turn began or resumed.
    Working = 0,
    /// The agent is waiting for human input.
    Blocked = 1,
    /// A turn completed.
    Done = 2,
}
}

/// [`Command::GetScreen::format`]'s low 6 bits: which rendering to
/// produce (D9). `0` none, `1` HTML, `2` VT; `3..=63` are undefined and
/// the decoder refuses them as `UNSUPPORTED`.
pub const GET_SCREEN_FORMAT_SELECTOR_MASK: u8 = 0x3F;

/// [`Command::GetScreen::format`]'s bit 6: only the current agent's rows.
///
/// Read only what the pane printed since its current agent registered
/// (`phux snapshot --since-agent`), with selector `0`. Gated on `features_ext2.SCREEN_SINCE_AGENT`; a server that
/// predates it refuses the bit as an unknown selector, so it never answers
/// with the whole screen.
pub const GET_SCREEN_SINCE_AGENT: u8 = 0x40;

/// [`Command::GetScreen::format`]'s high bit: join soft-wrapped rows.
/// Ignored when the selector is `0`.
pub const GET_SCREEN_FORMAT_UNWRAP: u8 = 0x80;

/// Acknowledgement for one [`Command::PutFile`] chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileUploadAck {
    /// The next byte offset the server expects.
    pub next_offset: u64,
    /// Absolute completed path, present only after the final digest verifies.
    pub path: Option<String>,
}

/// One piece of a file read from a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk {
    /// The file's length when this chunk was read.
    pub size: u64,
    /// Bytes from the requested offset; empty at or past the end.
    pub data: Vec<u8>,
    /// Whole-file SHA-256, present only on the chunk that reaches the end.
    pub sha256: Option<[u8; 32]>,
}
