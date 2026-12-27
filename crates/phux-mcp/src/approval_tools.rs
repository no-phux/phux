//! `phux_approvals` / `phux_approve` (ADR-0128): list the actions a
//! `?signal` grant holds for a decision, and decide one. Approving releases
//! the held action, so it needs `confirm: true`; a denial never asks.

use phux_client::approvals::{ApprovalsRequest, ApproveRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;
use crate::tools::ToolSpec;

/// The approval tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::verb("phux_approvals", approvals_schema),
    ToolSpec::verb("phux_approve", approve_schema),
];

fn approvals_schema() -> Value {
    typed_schema::<ApprovalsRequest>(
        "phux_approvals",
        "List the actions the server is holding for approval: kills, signals, and forced detaches from a workload whose grant holds `?signal`. Each entry has the approval `id`, the `requester`, the held `method` (and `signal`), its `subjects`, and `expires_at_ms`. Read-only; the document `phux approvals --json` prints.",
    )
}

fn approve_schema() -> Value {
    typed_schema::<ApproveRequest>(
        "phux_approve",
        "Decide one held action. `approve` releases it: the server runs it once, as the workload that asked, under that workload's own grant. `deny` refuses it and nothing runs. Deciding needs the held verbs (`signal`, `terminate`, or `input`) un-held on the held action's subject. Approving requires confirm=true; a denial never does. Credential requests may be denied but require a supported interactive review client to approve.",
    )
}

#[cfg(test)]
mod tests {
    use phux_client::agent::document::V1;
    use phux_client::approvals::{ApprovalDecidedDocument, ApprovalsDocument, Decision};
    use serde_json::json;

    /// Both replies, built from the shared types, match their schemas.
    #[test]
    fn replies_match_their_published_schemas() {
        let approval = phux_client::approvals::Approval {
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            requester: phux_client::approvals::Requester {
                client: 4,
                credential_id: None,
                client_name: None,
            },
            method: "KILL_RESOURCE".to_owned(),
            signal: None,
            subjects: vec!["@7".to_owned()],
            credential: None,
            says: None,
            sent: None,
            requested_at_ms: 1,
            expires_at_ms: 2,
        };
        let listed = json!(ApprovalsDocument {
            schema_version: V1,
            approvals: &[approval],
        });
        crate::contract_tests::validate_output("phux_approvals", &listed);
        let decided = json!(ApprovalDecidedDocument {
            schema_version: V1,
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            decision: Decision::Deny.as_str(),
        });
        crate::contract_tests::validate_output("phux_approve", &decided);
    }

    /// A malformed decision is refused by name before the verb runs.
    #[tokio::test]
    async fn approve_refuses_malformed_arguments() {
        let id = "0123456789abcdef0123456789abcdef";
        for (args, named) in [
            (json!({ "id": "0123", "decision": "deny" }), "`id`"),
            (json!({ "id": id, "decision": "allow" }), "`decision`"),
            (
                json!({ "id": id, "decision": "deny", "socket": 5 }),
                "`socket`",
            ),
            (
                json!({ "id": id, "decision": "deny", "bogus": 1 }),
                "`bogus`",
            ),
        ] {
            let err = crate::tools::call_registered("phux_approve", &args).await;
            let err = err.expect_err("refused");
            assert!(err.0.contains(named), "{args}: {err:?}");
        }
    }
}
