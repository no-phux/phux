//! Portable settlement evidence, independent of transport queue acceptance.
use phux_protocol::ResourceId;
/// Terminal-creation settlement, distinct from local submission acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalCreationOutcome {
    /// The host returned a live target; this is not proof of child progress.
    LiveTarget {
        /// The host's live terminal.
        terminal_id: ResourceId,
    },
    /// The host or local preflight proved the request was not admitted.
    Refused {
        /// Host or preflight refusal text.
        message: String,
    },
    /// Receipt or process evidence is missing. Never retry as a fresh create.
    Unknown {
        /// What evidence is missing.
        message: String,
    },
}

/// How one acknowledged input operation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// The server acknowledged the write.
    Delivered,
    /// Nothing was written; retyping is safe.
    Refused,
    /// Some, all, or none of the bytes may have landed; read the pane
    /// before retyping.
    Unknown,
}

/// Typed keys sent on a connection that dropped and were not resent: the
/// server restarted, forgot the connection, or the pane never took input
/// again. Never replayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedLoss {
    /// How many `INPUT_KEY`/`INPUT_PASTE` frames.
    pub frames: usize,
    /// What to tell the user.
    pub message: String,
}
