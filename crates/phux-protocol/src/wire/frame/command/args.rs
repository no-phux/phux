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

wire_enum! { to_u8 / from_u8;
/// Event class filter for [`Command::SubscribeResourceEvents`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceEventType {
    /// Shell state transition (awaiting input → running → idle).
    ShellStateChanged = 0,
    /// Command started (OSC-133 B marker or equivalent).
    CommandStarted = 1,
    /// Command exited with exit code (OSC-133 D marker).
    CommandEnded = 2,
    /// Output arrived on terminal (PTY bytes detected).
    OutputReceived = 3,
    /// Shell prompt ready for input (no output + OSC-133 C or heuristic).
    PromptReady = 4,
    /// Grid mutated (scroll, output, cursor, clear).
    GridChanged = 5,
    /// Working directory changed.
    CwdChanged = 6,
}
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

open_wire_enum! { u8; to_u8 / from_u8;
/// The transport a [`Command::OpenListener`] asks for (`u8` on the wire).
///
/// Only [`Self::Quic`] is defined. The command decoder refuses any other
/// value with a correlated `UNSUPPORTED`; a server that holds one built in
/// process refuses it by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListenerTransport {
    /// A value this build does not define. The decoder refuses it as
    /// `UNSUPPORTED`.
    Unknown(u8),
    /// QUIC over TLS 1.3, admitting a listener-scoped bearer token.
    Quic = 0,
}
}

open_wire_enum! { u8; to_u8 / from_u8;
/// The operation a [`Command::PerfControl`] asks for (`u8` on the wire).
///
/// The command decoder refuses an undefined op with a correlated
/// `UNSUPPORTED`; a server that holds one built in process refuses it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerfOp {
    /// A value this build does not define. The decoder refuses it as
    /// `UNSUPPORTED`.
    Unknown(u8),
    /// Start recording a span trace.
    TraceStart = 0,
    /// Stop the trace and write it to a file.
    TraceStop = 1,
    /// Turn heap accounting on.
    AllocOn = 2,
    /// Turn heap accounting off.
    AllocOff = 3,
}
}

/// The preconditions a [`Command::KillResourceIf`] carries.
///
/// Wire body, after the tagged `ResourceId`: an `Option` tag (`0`/`1`), the
/// 16 instance bytes when it is `1`, then the condition bits as one `u8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct KillPrecondition {
    /// When `Some`, the server's current instance token must equal it: the
    /// id is meaningful only in the id space the caller learned it from.
    pub instance: Option<crate::ids::ServerInstance>,
    /// Further conditions, as a bitset.
    pub conditions: KillConditions,
}

impl KillPrecondition {
    /// The precondition for a late kill of a resource this client spawned
    /// and bound to `instance`: the id space must be unchanged, and no other
    /// connection may have attached or used it since.
    #[must_use]
    pub const fn spawned_and_unattached(instance: crate::ids::ServerInstance) -> Self {
        Self {
            instance: Some(instance),
            conditions: KillConditions::UNATTACHED_SINCE_SPAWN,
        }
    }
}

/// Condition bits of a [`KillPrecondition`] (`u8` on the wire).
///
/// A decoder keeps bits it does not know, and a server that receives one
/// refuses the kill with `PRECONDITION_FAILED`: an unknown condition can never
/// be ignored into an unconditional kill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct KillConditions(u8);

impl KillConditions {
    /// No condition beyond the instance token.
    pub const NONE: Self = Self(0);
    /// No connection other than the one that spawned the resource has
    /// attached or used it since it was spawned, and it has no child
    /// resource. Requires [`KillPrecondition::instance`]; a server refuses the
    /// bit without it (`docs/protocol.md#receipts-retries-and-backpressure` defines it exactly).
    pub const UNATTACHED_SINCE_SPAWN: Self = Self(0x01);
    /// Every bit this build assigns a meaning to.
    const KNOWN: u8 = Self::UNATTACHED_SINCE_SPAWN.0;

    /// Wrap raw wire bits, keeping unknown ones.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// The raw wire bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// `true` iff every bit of `other` is set here.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The set with `other`'s bits added.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The bits this build does not know; nonzero means the server must
    /// refuse.
    #[must_use]
    pub const fn unknown_bits(self) -> u8 {
        self.0 & !Self::KNOWN
    }
}

/// Acknowledgement for one [`Command::PutFile`] chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileUploadAck {
    /// The next byte offset the server expects.
    pub next_offset: u64,
    /// Absolute completed path, present only after the final digest verifies.
    pub path: Option<String>,
}

/// One [`Command::GetFile`] reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChunk {
    /// The file's length when this chunk was read.
    pub size: u64,
    /// Bytes from the requested offset; empty at or past the end.
    pub data: Vec<u8>,
    /// Whole-file SHA-256, present only on the chunk that reaches the end.
    pub sha256: Option<[u8; 32]>,
}
