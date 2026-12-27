//! `phux resource wait`: wait for one resource's process to end, race-free
//! and resumable, from the event journal plus a level read (ADR-0123,
//! ADR-0124).
//!
//! Per connection: subscribe (from the cursor's `seq` when it belongs to this
//! incarnation, else [`NO_REPLAY`]), then `GET_STATE`. An exit facet answers
//! `exited`; a live pane waits for its exit or close event; an absence is
//! `gone` once any replay has reached the snapshot's journal head,
//! since the state answer can overtake the replay. A replay gap marks
//! evidence lost; a live gap resumes on a fresh connection from the last
//! `seq` accounted for. Subscribing before the cut means every exit is in the
//! snapshot, the replay, or the stream. The caller's [`Deadline`] bounds it
//! all, and the cursor reached rides both the answer and the error.

/// `schema_version` of the `resource wait --json` document.
pub const WAIT_SCHEMA_VERSION: u32 = 1;

/// How the process ended. A fact the client could not learn is `None`,
/// never a guess.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct ExitReport {
    /// `_exit(n)` status.
    pub status: Option<i32>,
    /// Terminating signal.
    pub signal: Option<i32>,
    /// Why the process ended, in the `RESOURCE_CLOSED.reason` vocabulary.
    pub reason: Option<&'static str>,
    /// When it ended, Unix milliseconds.
    pub exited_at_ms: Option<u64>,
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::frame::{Command, ControlAction, EventStamp};
    use phux_protocol::wire::info::SessionSnapshot;
    use tokio::net::UnixListener;

    use super::*;
    use crate::testkit::{EndOfScript, ScriptSpec, ScriptedServer, serve_one};

    const SERVER_ID: [u8; 4] = [0xab, 0xcd, 0x01, 0x02];

    fn journal_spec() -> ScriptSpec {
        ScriptSpec::new().server_id(SERVER_ID.to_vec())
    }

}
