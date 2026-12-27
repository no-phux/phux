use super::{AgentKind, };
use crate::agent_meta::{AgentMetaState, AgentRecord};

/// The committed golden the server detector is pinned against, so the
/// provenance test exercises the shipped manifest.
const CLAUDE_BLOCKED: &str =
    include_str!("../../../../phux-agent-rules/src/fixtures/claude/blocked_permission.txt");

fn record(name: &str, kind: &str, state: AgentMetaState) -> AgentRecord {
    AgentRecord {
        name: name.to_owned(),
        kind: Some(kind.to_owned()),
        state,
        ..AgentRecord::default()
    }
}
