//! Server-held approvals (ADR-0128, `docs/agents.md#safety`):
//! list the actions awaiting a decision, and decide one.
//!
//! The pending set is the server-owned `phux.approval/v1/<id>` records
//! under `Global` (`docs/agents.md#safety`). A decision is a `SET_METADATA`
//! of `phux.approval.decide/v1/<id>` with `approve` or `deny`, which the
//! server intercepts and never stores. `SET_METADATA` has no reply, so a
//! decision is confirmed by reading its record back on the same connection:
//! the server handles one connection's frames in order, so a refused
//! decision's correlated `ERROR` arrives before the read's answer.

use phux_protocol::ids::ApprovalId;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};

use crate::agent::document::V1;

/// The record and the decision are the runtime's one parse, shared with the
/// control plane's live projection.
pub use phux_client_runtime::approvals::{Approval, Decision, HeldWords, Requester, held_words};

/// `phux approvals --json` and `phux_approvals`: the actions held for a
/// decision.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApprovalsDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// Each held action's record, oldest first.
    #[schemars(schema_with = "crate::agent::document::objects")]
    pub approvals: &'a [Approval],
}

/// `phux_approve`: the decision the server took.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ApprovalDecidedDocument {
    /// Document version.
    pub schema_version: V1,
    /// The approval id.
    pub id: String,
    /// `approve` or `deny`.
    #[schemars(schema_with = "decision")]
    pub decision: &'static str,
}

impl ApprovalDecidedDocument {
    /// Report the accepted decision using the same `id` as the pending list.
    #[must_use]
    pub fn new(id: ApprovalId, decision: Decision) -> Self {
        Self {
            schema_version: V1,
            id: id.to_string(),
            decision: decision.as_str(),
        }
    }
}

/// `phux_approvals`: list the held actions.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsRequest {
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_approve`: decide one held action.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveRequest {
    /// The approval id `phux_approvals` lists.
    #[schemars(length(min = 32, max = 32), pattern(r"^[0-9a-f]{32}$"))]
    pub id: String,
    /// `approve` releases the held action; `deny` refuses it.
    #[schemars(schema_with = "decision")]
    pub decision: String,
    /// Required true to approve: it releases a held destructive action.
    pub confirm: Option<bool>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

fn decision(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["approve", "deny"] })
}

#[cfg(test)]
mod tests {}
