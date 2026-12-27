use phux_client::agent::document::{AgentSetRequest, AgentTargetRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;

// -----------------------------------------------------------------------------
// set / clear — the declared record.
// -----------------------------------------------------------------------------

pub(super) fn set_schema() -> Value {
    typed_schema::<AgentSetRequest>(
        "phux_agent_set",
        "Declare a pane's agent identity by writing its phux.agent/v1 L3 record. Only `name` is \
         required; without `kind` the pane keeps its current kind. A declared `state` OUTRANKS \
         the server's detector for the record's lifetime, so declare one only when the caller \
         genuinely knows better than the detector does.",
    )
}

pub(super) fn clear_schema() -> Value {
    typed_schema::<AgentTargetRequest>(
        "phux_agent_clear",
        "Delete a pane's declared phux.agent/v1 record. The pane's state reverts to whatever the \
         server's detector projects; anything waiting on that agent sees a departure, not a \
         completion.",
    )
}
