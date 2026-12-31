//! The documents `phux insert-pane|move-pane|swap-pane --json` print and the
//! `phux_insert_pane`, `phux_move_pane` and `phux_swap_pane` MCP tools
//! return. Their JSON Schemas are those tools' published output schemas.

use schemars::JsonSchema;
use serde::Serialize;

use crate::agent::document::V1;

/// An inserted pane.
#[derive(Debug, Serialize, JsonSchema)]
pub struct InsertPaneDocument {
    /// Document version.
    pub schema_version: V1,
    /// `insert-pane`.
    pub operation: &'static str,
    /// The session edited.
    pub session_id: u32,
    /// The pane the new leaf went beside.
    pub target_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub target_at: String,
    /// The inserted pane.
    pub new_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub new_at: String,
    /// The divider: `horizontal` or `vertical`.
    pub direction: &'static str,
    /// The split ratio.
    pub ratio: f32,
}

/// A moved pane.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MovePaneDocument {
    /// Document version.
    pub schema_version: V1,
    /// `move-pane`.
    pub operation: &'static str,
    /// The session the pane landed in.
    pub session_id: u32,
    /// The session the pane left, on a move across sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_session_id: Option<u32>,
    /// The moved pane.
    pub source_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub source_at: String,
    /// The pane it landed beside.
    pub target_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub target_at: String,
    /// The divider: `horizontal` or `vertical`.
    pub direction: &'static str,
    /// The split ratio.
    pub ratio: f32,
    /// `true` on a move across sessions; absent otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cross_session: bool,
}

/// Two swapped panes.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SwapPaneDocument {
    /// Document version.
    pub schema_version: V1,
    /// `swap-pane`.
    pub operation: &'static str,
    /// The session edited.
    pub session_id: u32,
    /// One pane.
    pub first_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub first_at: String,
    /// The other pane.
    pub second_terminal_id: u32,
    /// The target that names it here: `@N`, or `HOST/@N` on another computer.
    pub second_at: String,
}
