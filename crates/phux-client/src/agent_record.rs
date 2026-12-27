//! Wire round trips for the `phux.agent/v1` record (ADR-0040) behind
//! `phux agent set` / `clear`; the record type lives in [`crate::agent_meta`].

use std::collections::HashMap;
use std::path::Path;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{RESOURCE_AGENT_KEY, Scope};
use phux_protocol::wire::info::SessionSnapshot;

use crate::agent_meta::{AgentRecord, parse_agent_record};
use crate::attach::AttachError;
use crate::attach::connection::{Answer, Connection};
use crate::state::Degradation;

/// One `GET_METADATA` round-trip for `pane`'s agent record; a refusal stays
/// distinct from "no record".
pub async fn get_record(
    conn: &mut Connection,
    pane: &ResourceId,
    request_id: u32,
) -> Result<(Answer<Option<AgentRecord>>, Degradation), AttachError> {
    let (answer, interleaved) = conn
        .request_metadata(
            request_id,
            Scope::Resource(pane.clone()),
            RESOURCE_AGENT_KEY.to_owned(),
        )
        .await?
        .into_parts();
    let degradation = Degradation::from_interleaved(&interleaved);
    Ok((
        answer.map(|value| value.as_deref().and_then(parse_agent_record)),
        degradation,
    ))
}

/// Fetch every pane's decoded `phux.agent/v1` record over one connection.
///
/// The reads are pipelined ([`Connection::request_metadata_many`]), so a
/// swarm costs a handful of round trips, not one per pane. Missing,
/// invalid, or refused records are absent; a transport failure returns
/// nothing. Interleaved degradation notices are appended to `notices` in
/// order.
pub async fn fetch_index(
    socket_path: &Path,
    snapshot: &SessionSnapshot,
    notices: &mut Vec<String>,
) -> HashMap<ResourceId, AgentRecord> {
    if snapshot.resources.is_empty() {
        return HashMap::new();
    }
    let Ok(mut conn) = Connection::connect(socket_path).await else {
        return HashMap::new();
    };
    fetch_index_on(
        &mut conn,
        snapshot.resources.iter().map(|pane| &pane.id),
        1,
        notices,
    )
    .await
}

/// [`fetch_index`] for `panes` on an open connection, numbering its
/// requests from `first_request_id` so they stay clear of the caller's.
pub(crate) async fn fetch_index_on<'a>(
    conn: &mut Connection,
    panes: impl IntoIterator<Item = &'a ResourceId>,
    first_request_id: u32,
    notices: &mut Vec<String>,
) -> HashMap<ResourceId, AgentRecord> {
    let panes: Vec<&ResourceId> = panes.into_iter().collect();
    let Ok((answers, degradation)) = get_records(conn, &panes, first_request_id).await else {
        return HashMap::new();
    };
    notices.extend(degradation.notices().iter().cloned());
    panes
        .into_iter()
        .zip(answers)
        .filter_map(|(pane, answer)| Some((pane.clone(), answer.ok()??)))
        .collect()
}

/// One pipelined `GET_METADATA` per pane for its agent record, answers in
/// `panes` order; a refusal stays distinct from "no record".
pub async fn get_records(
    conn: &mut Connection,
    panes: &[&ResourceId],
    first_request_id: u32,
) -> Result<(Vec<Answer<Option<AgentRecord>>>, Degradation), AttachError> {
    let reads = panes
        .iter()
        .map(|pane| {
            (
                Scope::Resource((*pane).clone()),
                RESOURCE_AGENT_KEY.to_owned(),
            )
        })
        .collect();
    let (answers, interleaved) = conn
        .request_metadata_many(first_request_id, reads)
        .await?
        .into_parts();
    let answers = answers
        .into_iter()
        .map(|answer| answer.map(|value| value.as_deref().and_then(parse_agent_record)))
        .collect();
    Ok((answers, Degradation::from_interleaved(&interleaved)))
}

#[cfg(test)]
mod tests {}
