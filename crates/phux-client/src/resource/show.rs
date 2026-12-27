//! `phux resource show`: one resource's inspection record (inventory entry,
//! process facet, tags, agent record), read on one connection without
//! attaching or subscribing.

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

mod durable;
pub use durable::show_key_level_on;

/// `schema_version` of the `resource show --json` document.
pub const SHOW_SCHEMA_VERSION: u32 = 1;

/// Read the Terminal `resource`'s process facet (`GET_TERMINAL_STATE`'s
/// `process`); `None` when the server could not answer.
///
/// # Errors
///
/// A transport failure.
pub async fn terminal_process(
    conn: &mut Connection,
    resource: &ResourceId,
    notices: &mut Vec<String>,
) -> Result<Option<TerminalProcessState>, AttachError> {
    let (result, interleaved) = conn
        .request(
            1,
            Command::GetTerminalState {
                terminal_id: resource.clone(),
                include_scrollback: false,
                max_scrollback_lines: 0,
            },
        )
        .await?
        .into_parts();
    notices.extend_from_slice(Degradation::from_interleaved(&interleaved).notices());
    let CommandResult::OkWith(CommandValue::Json(json)) = result else {
        return Ok(None);
    };
    Ok(parse_process(&json))
}

/// The `process` object of a `GET_TERMINAL_STATE` document, or `None` when
/// it is absent (an older server) or unreadable.
pub(crate) fn parse_process(json: &str) -> Option<TerminalProcessState> {
    // Skip the per-cell grid instead of allocating it for every pane in `ls --process`.
    #[derive(serde::Deserialize)]
    struct Facet {
        process: TerminalProcessState,
    }
    // Serde also accepts structs encoded as arrays; the wire document is an object.
    if !json.trim_start().starts_with('{') {
        return None;
    }
    Some(serde_json::from_str::<Facet>(json).ok()?.process)
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::{ClientId, SessionId, WindowId};
    use phux_protocol::wire::frame::{CloseReason, ResourceLifecycle};
    use phux_protocol::wire::info::{ExitFacet, SessionInfo, WindowInfo};

    use super::*;
    use crate::agent_meta::RESOURCE_AGENT_KEY;
    use crate::testkit::{ScriptSpec, serve_one};

    #[test]
    fn process_requires_an_object_and_a_complete_document() {
        for invalid in [
            r#"[{"cwd":"/wrong"}]"#,
            r#"{"process":{},"cells":["#,
            r#"{"process":null}"#,
        ] {
            assert!(parse_process(invalid).is_none());
        }
    }

}
