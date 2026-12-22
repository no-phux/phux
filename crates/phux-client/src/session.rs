//! Session-identity writes: `phux rename` and `phux new`'s
//! create-without-attach (ADR-0022 §5).
//!
//! Both are organization commands: `SESSION_RENAME` naming the session's key
//! and the revision read from its record, and `SESSION_CREATE` with the seed
//! pane as its launch. Each carries a fresh `OperationId` (a keyed create's
//! idempotency key is its operation id), and the `COMMITTED` or `REFUSED`
//! reply is the outcome.

mod checkout;
mod create;
mod empty;
mod rename;

pub use checkout::{DIRECTORY, recorded_checkout, same_place, sessions_at_checkout};
pub use create::{
    CreateOutcome, CreateSessionError, CreateSessionRequest, create_session, launch_failure_reason,
};
pub use empty::{
    CreateEmptyOutcome, check_session_directory, create_empty_session,
    create_empty_session_with_attrs,
};
pub use rename::{RenameError, rename_checked};

/// The `phux new --json` document for a session started with a seed pane,
/// and `phux_new`'s output. `phux ls --json` reports the lifetime.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct NewSessionDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The created session's name.
    pub session: &'a str,
    /// The seed pane's wire-local id.
    pub terminal_id: u64,
}

/// The `phux rename --json` document for a session, which MCP `phux_rename`
/// also returns.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct RenameDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The new name.
    pub session: &'a str,
    /// The old name.
    pub renamed_from: &'a str,
    /// The rename.
    pub renamed: Renamed<'a>,
}

/// A session's old and new name.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct Renamed<'a> {
    /// The old name.
    pub from: &'a str,
    /// The new name.
    pub to: &'a str,
}

/// The [`RenameDocument`] for `from` renamed to `to`. One builder for the
/// CLI and the MCP `phux_rename` tool.
#[must_use]
pub fn rename_document(from: &str, to: &str) -> serde_json::Value {
    serde_json::json!(RenameDocument {
        schema_version: crate::agent::document::V1,
        session: to,
        renamed_from: from,
        renamed: Renamed { from, to },
    })
}

#[cfg(test)]
mod tests;
