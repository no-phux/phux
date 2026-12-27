//! `phux kill` — wire primitives and the shared verb orchestration.
//!
//! Covers `SHUTDOWN`, `KILL_RESOURCE` (one Terminal), and killing a whole
//! session with one `SESSION_KILL` ([`kill_session`]): the server ends every
//! member and deletes the session.
//!
//! [`selected`] is the selector resolution and whole-session / per-pane
//! choice both `phux kill` and MCP `phux_kill` call, so those surfaces
//! cannot drift.

mod selection;
mod session;

pub(crate) use session::kill_session;

/// The `phux kill --json` document, which MCP `phux_kill` also returns with
/// its own `killed`.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "KillDocument")]
pub struct KillDocument<'a, Killed> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The target as given.
    pub target: &'a str,
    /// `phux kill`: how many members a session kill ended, null when the
    /// server did not say. `phux_kill`: always `true`, the frozen 1.x
    /// close-ack field. Neither is exit evidence.
    pub killed: Killed,
    /// Always `true`: the server accepted the close.
    pub accepted: bool,
    /// Always `false`: the reply does not wait for the processes to end.
    pub end_observed: bool,
    /// How many members a session kill ended, when the server said.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u32")]
    pub members: Option<u32>,
}

impl<'a, Killed> KillDocument<'a, Killed> {
    /// The accepted close of `target`, which ended `members` when the server
    /// said.
    pub const fn new(target: &'a str, killed: Killed, members: Option<u32>) -> Self {
        Self {
            schema_version: crate::agent::document::V1,
            target,
            killed,
            accepted: true,
            end_observed: false,
            members,
        }
    }
}

#[cfg(test)]
mod tests;
