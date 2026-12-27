//! What finished edits of sessions and panes print, and the requests for them.

pub use phux_client_runtime::control::mint_operation;

mod inventory;
mod requests;
pub use requests::{RelaunchRequest, RmRequest};

pub use inventory::KeyNames;

/// One finished organization edit: what `phux rm|relaunch --json` print and
/// `phux_rm`/`phux_relaunch` return.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct CommittedDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The verb that made the edit.
    pub verb: &'a str,
    /// The target as given.
    pub target: &'a str,
    /// The record's key, as the shortest unique `^` prefix.
    pub key: &'a str,
    /// The primary record's resulting revision.
    pub revision: u64,
    /// The pane a started execution runs in.
    pub terminal_id: Option<String>,
}
