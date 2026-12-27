//! Snapshot synthesis, input encoding, resize handling, and PTY
//! lifecycle plumbing for [`TerminalActor`].

use super::{
    EncodedInputRequest, PtySize, SizeReportSize, SnapshotBytes, TerminalActor, TerminalInput,
    debug, warn,
};

mod input;
mod lifecycle;
mod resize;
