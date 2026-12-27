//! Existing-pane layout edits over the shared L3 workspace envelope.
//!
//! These verbs never spawn a Terminal. `insert-pane` requires a Terminal that
//! already exists in the same session but is not yet present in its persisted
//! layout; implicit spawn-and-place remains a separate placement concern. All
//! selectors must resolve to exactly one local Terminal. The resulting
//! metadata write changes topology only: attached clients preserve their own
//! focus while reconciling it.
//!
//! Resolution, planning, execution, and the refusal vocabulary live in
//! [`phux_client::spatial`], the one implementation the MCP spatial tools
//! also call; this file parses nothing but the CLI's own flags and reports.

use crate::commands::SpawnSplit;

pub(crate) use phux_client::spatial::Direction;

impl From<SpawnSplit> for Direction {
    fn from(split: SpawnSplit) -> Self {
        match split {
            SpawnSplit::Horizontal => Self::Horizontal,
            SpawnSplit::Vertical => Self::Vertical,
        }
    }
}
