//! The document `phux wait --json` prints for a pane and the `phux_wait` MCP
//! tool returns. Its JSON Schema is that tool's published output schema.

use phux_core::screen::ScreenState;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;

use super::{WaitOutcome, WaitResult};

/// How a wait on a pane ended, with the pane's last screen.
#[derive(Debug, Serialize, JsonSchema)]
pub struct WaitDocument<'a> {
    /// `met` or `timed_out`.
    #[schemars(schema_with = "outcome")]
    pub outcome: &'static str,
    /// How many screen reads it took.
    pub polls: u32,
    /// The last screen read: a `phux snapshot --json` document.
    #[serde(flatten)]
    pub screen: &'a ScreenState,
}

impl<'a> From<&'a WaitResult> for WaitDocument<'a> {
    fn from(result: &'a WaitResult) -> Self {
        Self {
            outcome: match result.outcome {
                WaitOutcome::Met => "met",
                WaitOutcome::TimedOut => "timed_out",
            },
            polls: result.polls,
            screen: &result.screen,
        }
    }
}

fn outcome(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["met", "timed_out"] })
}
