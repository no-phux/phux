//! Existing-pane edits of a session's arrangement: `insert-pane`,
//! `move-pane`, `swap-pane` (ADR-0049, ADR-0056).
//!
//! Shared by the CLI verbs and the MCP tools, so both return the same
//! document and refusal codes. These edits never spawn a Terminal, every
//! selector must resolve to exactly one local Terminal, and only a move may
//! cross sessions.

mod document;
mod plan;
mod refusal;
mod slot;

pub use document::{InsertPaneDocument, MovePaneDocument, SwapPaneDocument};

/// The refusal codes a spatial edit reports: its slice of the one closed
/// `--json` vocabulary in [`crate::contract::codes`]
/// (`docs/scripting.md#json-output-and-errors`).
pub mod codes {}

/// The user-facing divider direction of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// A horizontal divider: the panes stack.
    Horizontal,
    /// A vertical divider: the panes sit side by side.
    Vertical,
}

#[cfg(test)]
mod tests;
