//! Read live questions and submit or recover a structured response.

use schemars::JsonSchema;
use serde::Deserialize;

/// `phux_agent_questions`: one exact resource's questions.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionsRequest {
    /// Exact local @N or AUTHORITY/^RESOURCE.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::caps::ServerFeatureExtSet;
    use phux_protocol::wire::frame::FrameKind;
    use tokio::net::UnixListener;

}
