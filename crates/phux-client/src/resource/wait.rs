//! How the process of a resource ended, as `phux resource wait` says it (ADR-0123,
//! ADR-0124).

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
