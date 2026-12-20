//! `phux_approvals` / `phux_approve` (ADR-0128): list the actions a
//! `?signal` grant holds for a decision, and decide one. Approving releases
//! the held action, so it needs `confirm: true`; a denial never asks.

use phux_client::agent::document::V1;
use phux_client::approvals::{
    ApprovalDecidedDocument, ApprovalError, ApprovalsDocument, ApprovalsRequest, ApproveRequest,
    Decision,
};
use phux_client::attach::connection::Connection;
use phux_protocol::ids::ApprovalId;
use serde_json::{Value, json};

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, ToolSpec, socket_or_default};

/// The approval tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::in_process("phux_approvals", approvals_schema, |args| {
        Box::pin(approvals(args))
    }),
    ToolSpec::in_process("phux_approve", approve_schema, |args| {
        Box::pin(approve(args))
    }),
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

async fn approvals(args: &Value) -> Result<Value, ToolError> {
    typed_args::<ApprovalsRequest>(args)?;
    let listed = {
        let mut conn = connect(args).await?;
        phux_client::approvals::list(&mut conn).await
    };
    let approvals = listed.map_err(approval_error)?;
    Ok(json!(ApprovalsDocument {
        schema_version: V1,
        approvals: &approvals,
    }))
}

async fn approve(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<ApproveRequest>(args)?;
    let id = ApprovalId::parse(&request.id)
        .ok_or_else(|| ToolError::new("`id` must be the 32-hex-digit id phux_approvals lists"))?;
    let decision = match request.decision.as_str() {
        "approve" => Decision::Approve,
        "deny" => Decision::Deny,
        _ => return Err(ToolError::new("`decision` must be `approve` or `deny`")),
    };
    let decided = {
        let mut conn = connect(args).await?;
        phux_client::approvals::decide(&mut conn, id, decision).await
    };
    decided.map_err(approval_error)?;
    Ok(json!(ApprovalDecidedDocument {
        schema_version: V1,
        id: id.to_string(),
        decision: decision.as_str(),
    }))
}

async fn connect(args: &Value) -> Result<Connection, ToolError> {
    Ok(Connection::connect(&socket_or_default(args)).await?)
}

fn approval_error(err: ApprovalError) -> ToolError {
    match err {
        ApprovalError::Transport(err) => err.into(),
        other => crate::tools::contract_error(
            "approval_refused",
            other.to_string(),
            "use a caller with inventory and observe on Global approval records; deciding additionally requires the held verbs un-held on the subject",
            1,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::wire::frame::FrameKind;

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

    /// A malformed decision is refused by name before any connection.
    #[tokio::test]
    async fn approve_refuses_malformed_arguments_before_connecting() {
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
            let err = approve(&args).await.expect_err("refused");
            assert!(err.0.contains(named), "{args}: {err:?}");
        }
    }

    #[tokio::test]
    async fn mcp_approval_connections_do_not_claim_interactive_credential_review() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("approval.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let server = ScriptedServer::accept(&listener, ScriptSpec::new());
        let client = async {
            let conn = connect(&json!({ "socket": socket })).await.unwrap();
            conn.shutdown().await;
        };
        let (seen, ()) = tokio::join!(server, client);
        assert!(matches!(
            seen.as_slice(),
            [FrameKind::Hello { client_caps, .. }] if !client_caps.credential_approvals
        ));
    }
}
