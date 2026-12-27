//! `phux_ask`: report that an agent in a pane is asking for human input.

use phux_client::ask::AskRequest;
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

pub(crate) const SPECS: &[ToolSpec] = &[ToolSpec::verb("phux_ask", schema)];

fn schema() -> Value {
    typed_schema::<AskRequest>(
        "phux_ask",
        "Report that an agent in a pane is asking for human input, emitting the same asked event phux watch observes. Set `wait` to get the person's `answer`.",
    )
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;
    use serde_json::json;

}
