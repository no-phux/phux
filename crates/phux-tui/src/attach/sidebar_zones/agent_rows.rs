//! The agent rows the sidebar's needs-you strip lists, local and peer.

use std::collections::HashSet;

use phux_client::agent_meta::{AgentAttention, AgentMetaState};
use phux_protocol::ids::ResourceId;

use super::{PeerInputs, peer_leaves, satellite_terminal_ids};
use crate::render::chrome::sidebar::AgentEntry;

/// Label for a peer pane that asked for a human but declares no agent
/// record, so the strip can say WHAT happened without claiming to know who.
const UNNAMED_AGENT: &str = "unnamed agent";

/// Full agent list in stable session-id, window and leaf order. Status and
/// review changes affect the row's badge only. Truncation belongs to the
/// painter's fixed Agents panel, never to this projection.
pub(in crate::attach) fn needs_you_queue(
    local: Vec<AgentEntry>,
    peers: &PeerInputs<'_>,
) -> Vec<AgentEntry> {
    let mut rows = Vec::new();
    let mut local = Some(local);
    for session in peers.ordered_sessions() {
        if Some(session.id) == peers.focused_session {
            rows.extend(local.take().unwrap_or_default());
            continue;
        }
        for leaf in peer_leaves(peers, session) {
            let asked = peers.foreign_attention.contains(&leaf.id);
            let record = peers.foreign_agents.get(&leaf.id);
            // A pane with neither a record nor an ask is a shell, not an
            // agent. The queue lists agents — otherwise every idle prompt on
            // the server competes with a blocked agent for the strip.
            let named = record.is_some_and(|r| !r.name.is_empty());
            if !named && !asked {
                continue;
            }
            // An ask with no record still earns a row: it is blocked on a
            // human by definition, which is the most important thing the
            // strip can say. It just cannot say who.
            let (name, state) = record.filter(|_| named).map_or_else(
                || (asker_label(peers, &leaf.id), AgentMetaState::Blocked),
                |r| (r.name.clone(), r.state),
            );
            let host = leaf.id.host().map(|host| host.as_str().to_owned());
            let seen = peers.review.is_seen(&leaf.id);
            rows.push(AgentEntry {
                session: Some(session.name.clone()),
                session_id: Some(session.id),
                resource: Some(leaf.id),
                window: leaf.window,
                window_name: leaf.window_name,
                pane: leaf.pane,
                name,
                state,
                attention: asked
                    || record.is_some_and(|r| r.effective_attention() == AgentAttention::High),
                host,
                seen,
                unseen: None,
            });
        }
    }
    // Synthetic or not-yet-snapshotted local state still remains navigable.
    rows.extend(local.unwrap_or_default());
    rows
}

/// The row label for a pane that asked but names no agent: its question,
/// else [`UNNAMED_AGENT`].
fn asker_label(peers: &PeerInputs<'_>, id: &ResourceId) -> String {
    peers
        .foreign_questions
        .get(id)
        .cloned()
        .unwrap_or_else(|| UNNAMED_AGENT.to_owned())
}

/// Satellite agents not already open, grouped by agent name then host and
/// appended so a state change cannot jump an existing row.
pub(in crate::attach) fn satellite_agent_rows(
    peers: &PeerInputs<'_>,
    open: &HashSet<ResourceId>,
) -> Vec<AgentEntry> {
    let mut rows = Vec::new();
    for id in satellite_terminal_ids(peers) {
        if open.contains(&id) {
            continue;
        }
        let asked = peers.foreign_attention.contains(&id);
        let record = peers.foreign_agents.get(&id);
        let named = record.is_some_and(|r| !r.name.is_empty());
        if !named && !asked {
            continue;
        }
        let (name, state) = record.filter(|_| named).map_or_else(
            || (asker_label(peers, &id), AgentMetaState::Blocked),
            |r| (r.name.clone(), r.state),
        );
        let host = id.host().map(|host| host.as_str().to_owned());
        rows.push(AgentEntry {
            session: Some(name.clone()),
            session_id: None,
            resource: Some(id.clone()),
            window: 0,
            window_name: host.clone().unwrap_or_default(),
            pane: None,
            name,
            state,
            attention: asked
                || record.is_some_and(|r| r.effective_attention() == AgentAttention::High),
            host,
            seen: peers.review.is_seen(&id),
            unseen: None,
        });
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.host.cmp(&b.host)));
    rows
}
