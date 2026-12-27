//! `phux agent set` / `clear` — write the structured `phux.agent/v1`
//! record, and the pipelined read-back the detector consumes.
//!
//! The record rides the L3 metadata verbs and is stored opaquely; every
//! consumer reads the same bytes (`docs/agents.md#agent-states`).

use phux_client::agent_meta::AgentRecord;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::info::SessionSnapshot;

/// Fetch the `phux.agent/v1` index — `ResourceId` → decoded record — for
/// every pane in `snapshot`. Best effort: a pane with no valid record is
/// absent, and a transport failure returns what was collected.
pub(crate) async fn fetch_agent_index(
    socket_path: &std::path::Path,
    snapshot: &SessionSnapshot,
) -> std::collections::HashMap<ResourceId, AgentRecord> {
    let mut notices = Vec::new();
    let index = phux_client::agent_record::fetch_index(socket_path, snapshot, &mut notices).await;
    for message in &notices {
        warn!("partial results — {message}");
    }
    index
}

#[cfg(test)]
mod tests {
    
    

    

}
