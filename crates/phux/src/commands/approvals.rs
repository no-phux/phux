//! `phux approvals`, `phux approve ID`, and `phux deny ID`: the
//! human side of server-held approvals.
//!
//! A workload whose grant holds `?signal`, `?terminate`, or `?input@CLASS`
//! has those actions held by the server until a connection holding the same
//! verbs un-held on the same subject decides them. `approvals` lists what is
//! waiting; `approve` releases one held action, which the server then runs once as
//! the workload that asked, under that workload's own grant; `deny` refuses
//! it. The wire work is [`phux_client::approvals`].

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::approvals::{Approval, ApprovalDecidedDocument, ApprovalError, Decision};
use phux_protocol::ids::ApprovalId;
use phux_resource::now_unix_ms as now_ms;

use crate::commands::confirm;
use crate::commands::ctx::{self, Ctx};
use crate::commands::json_err::{self, CliError, Refusal, codes};
use crate::commands::server_target::{ServerSpec, ServerTarget};
use crate::exit_codes::EXIT_USAGE;

/// `phux approvals [--json]`: list the actions awaiting a decision.
pub(crate) fn run(args: crate::commands::ApprovalsArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::ApprovalsArgs { json } = args;
    let json = json.json;
    ctx::run(ServerSpec::local(socket), "approvals", json, |ctx| {
        ctx.rt.block_on(async {
            let mut conn = ctx.connect("approvals").await?;
            let approvals = phux_client::approvals::list(&mut conn)
                .await
                .map_err(|err| approval_refusal(ctx, "approvals", err))?;
            print_approvals(json, &approvals);
            Ok(ExitCode::SUCCESS)
        })
    })
}

/// `phux approve ID [--yes]`: release one held action.
pub(crate) fn run_approve(id: &str, yes: bool, json: bool, socket: Option<PathBuf>) -> ExitCode {
    run_decision(id, Decision::Approve, yes, json, socket)
}

/// `phux deny ID`: refuse one held action. Denying releases nothing, so it
/// never asks.
pub(crate) fn deny(args: crate::commands::DenyArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::DenyArgs { id, json } = args;
    run_decision(&id, Decision::Deny, true, json.json, socket)
}

/// `phux share confirm ID`: release one held share removal. It is the same
/// approval decision as `phux approve`, and it does not ask again.
pub(crate) fn confirm_share(id: &str, json: bool, socket: Option<PathBuf>) -> ExitCode {
    run_decision(id, Decision::Approve, true, json, socket)
}

/// Keep the original CLI `approval` alias for scripts reading v1 replies.
#[derive(serde::Serialize)]
struct CliDecision<'a> {
    #[serde(flatten)]
    document: &'a ApprovalDecidedDocument,
    approval: &'a str,
}

fn run_decision(
    id: &str,
    decision: Decision,
    yes: bool,
    json: bool,
    socket: Option<PathBuf>,
) -> ExitCode {
    let verb = decision.as_str();
    ctx::run(ServerSpec::local(socket), verb, json, |ctx| {
        let approval = read_id(verb, id)?;
        ctx.rt.block_on(async {
            let mut conn = match prepare_decision(&ctx.target, approval, decision, yes, json).await
            {
                Ok(conn) => conn,
                // Already reported: a declined confirmation or a failed read.
                Err(code) => return Ok(code),
            };
            phux_client::approvals::decide(&mut conn, approval, decision)
                .await
                .map_err(|err| approval_refusal(ctx, verb, err))?;
            Ok(print_decided(json, approval, decision))
        })
    })
}

pub(super) fn read_id(verb: &str, id: &str) -> Result<ApprovalId, Refusal> {
    ApprovalId::parse(id).ok_or_else(|| {
        Refusal::new(
            codes::USAGE_ERROR,
            format!(
                "{verb}: {id} is not an approval id (32 lowercase hex digits)",
                id = crate::output::quoted(id)
            ),
            "`phux approvals` lists the pending ids",
            EXIT_USAGE,
        )
    })
}

pub(super) fn print_decided(json: bool, approval: ApprovalId, decision: Decision) -> ExitCode {
    if json {
        let document = ApprovalDecidedDocument::new(approval, decision);
        return crate::output::json(&CliDecision {
            document: &document,
            approval: &document.id,
        });
    }
    let done = match decision {
        Decision::Approve => "approved",
        Decision::Deny => "denied",
    };
    outln!("phux: {done} {approval}");
    ExitCode::SUCCESS
}

/// A failed approvals exchange: unreachable, exit 1, else exit 2.
fn approval_refusal(ctx: &Ctx, verb: &str, err: ApprovalError) -> Refusal {
    if let ApprovalError::Transport(err) = err {
        return ctx.unreachable(&err, verb);
    }
    Refusal::from_error(approval_error(verb, &err), EXIT_USAGE)
}

async fn approval_connection(
    target: &ServerTarget,
    json: bool,
    verb: &str,
    credential_details: bool,
) -> Result<phux_client::attach::connection::Connection, ExitCode> {
    phux_client::approvals::connect(&target.dial(), format!("phux {verb}"), credential_details)
        .await
        .map_err(|error| target.report_unreachable(json, &error, verb))
}

async fn prepare_decision(
    target: &ServerTarget,
    id: ApprovalId,
    decision: Decision,
    yes: bool,
    json: bool,
) -> Result<phux_client::attach::connection::Connection, ExitCode> {
    // Explicit --yes keeps the existing no-read, least-privilege automation
    // contract. Interactive clients offer credential review only after reading
    // and confirming the exact record; an opaque fallback cannot release secrets.
    let mut conn = approval_connection(target, json, decision.as_str(), false).await?;
    if decision == Decision::Approve && confirm_approval(&mut conn, id, yes, json).await? {
        conn.shutdown().await;
        return approval_connection(target, json, decision.as_str(), true).await;
    }
    Ok(conn)
}

pub(super) fn not_pending() -> Refusal {
    Refusal::new(
        codes::USAGE_ERROR,
        "approval is no longer pending",
        "`phux approvals` lists the pending ids",
        EXIT_USAGE,
    )
}

async fn confirm_approval(
    conn: &mut phux_client::attach::connection::Connection,
    id: ApprovalId,
    yes: bool,
    json: bool,
) -> Result<bool, ExitCode> {
    if yes {
        return Ok(false);
    }
    let record = match phux_client::approvals::get(conn, id).await {
        Ok(record) => record,
        Err(ApprovalError::Refused(refusal))
            if refusal.code == phux_protocol::wire::frame::ErrorCode::PermissionDenied =>
        {
            confirm::confirmed_for(
                json,
                false,
                &format!(
                    "approve held action {id} (details unavailable; credential approval is disabled)"
                ),
            )?;
            return Ok(false);
        }
        Err(error) => return Err(json_err::emit(json, &approval_error("approve", &error), 2)),
    };
    let record = record.ok_or_else(|| not_pending().emit(json))?;
    if record.credential.is_some() && !std::io::stdin().is_terminal() {
        return Err(json_err::Refusal::new(
            codes::CONFIRMATION_REQUIRED,
            "credential approval requires interactive review",
            "run `phux approve ID` in a terminal without --yes, or use a supported approval view",
            2,
        )
        .emit(json));
    }
    confirm::confirmed_for(json, yes, &confirmation_prompt(&record, now_ms()))?;
    Ok(record.credential.is_some())
}

/// The `phux approve ID` prompt: the table row in words, then the exact
/// method, signal and every subject, quoted. The row may count panes
/// ("Close 4 panes"); consent names each one.
pub(super) fn confirmation_prompt(record: &Approval, now_ms: u64) -> String {
    let mut lines = vec!["approve held action:".to_owned()];
    lines.extend(approvals_table(std::slice::from_ref(record), now_ms).lines());
    lines.extend(
        exact_lines(record)
            .into_iter()
            .map(|line| format!("  {line}")),
    );
    lines.join("\n")
}

/// A non-credential held action exactly as the server will run it:
/// method, signal and every subject, quoted.
fn exact_lines(approval: &Approval) -> Vec<String> {
    use crate::output::quoted;
    if approval.credential.is_some() {
        return Vec::new();
    }
    let subjects = if approval.subjects.is_empty() {
        "none".to_owned()
    } else {
        let quoted: Vec<String> = approval.subjects.iter().map(quoted).collect();
        quoted.join(", ")
    };
    let signal = approval.signal.as_deref();
    let mut lines = vec![
        format!("Method: {}", quoted(&approval.method)),
        format!(
            "Signal: {}",
            signal.map_or_else(|| "none".to_owned(), quoted)
        ),
        format!("Subjects: {subjects}"),
    ];
    if let Some(sent) = &approval.sent {
        lines.push("Sent with it (whoever asks wrote this):".to_owned());
        let sent = phux_protocol::text::plain_message(sent);
        lines.extend(sent.lines().map(|line| format!("  {line}")));
    }
    lines
}

fn approval_error(verb: &str, err: &ApprovalError) -> CliError {
    CliError::new(
        codes::TRANSPORT,
        format!("{verb} failed: {err}"),
        "`phux approvals` lists what is still pending",
    )
}

pub(super) fn print_approvals(json: bool, approvals: &[Approval]) {
    if json {
        let doc = phux_client::approvals::ApprovalsDocument {
            schema_version: phux_client::agent::document::V1,
            approvals,
        };
        outln!("{}", serde_json::json!(doc));
        return;
    }
    if approvals.is_empty() {
        outln!("phux: no actions await approval");
        return;
    }
    for line in approvals_table(approvals, now_ms()).lines() {
        outln!("{line}");
    }
}

/// `ID  ACTION  REQUESTER  EXPIRES`: what each held action would do in
/// words ("Close pane @4"), a credential request's details indented
/// under its row.
fn approvals_table(approvals: &[Approval], now_ms: u64) -> crate::human::Table {
    let mut table = crate::human::Table::new(&["ID", "ACTION", "REQUESTER", "EXPIRES"]);
    for approval in approvals {
        let requester = approval.requester.credential_id.as_deref().map_or_else(
            || format!("client {}", approval.requester.client),
            |credential| format!("client {} ({credential})", approval.requester.client),
        );
        let action = if approval.credential.is_some() {
            "1Password credential request".to_owned()
        } else {
            phux_client::approvals::held_words(approval).line()
        };
        let left = approval.expires_at_ms.saturating_sub(now_ms) / 1000;
        table.row([
            approval.id.clone(),
            action,
            requester,
            format!("in {left}s"),
        ]);
        for detail in credential_lines(approval) {
            table.line(format!("  {detail}"));
        }
    }
    table
}

/// A credential request's nonsecret details, values quoted.
fn credential_lines(approval: &Approval) -> Vec<String> {
    use crate::output::quoted;
    let Some(credential) = &approval.credential else {
        return Vec::new();
    };
    let provider = &credential.provider;
    let mut lines = vec![
        format!(
            "Purpose (untrusted requester text): {}",
            quoted(&credential.request.purpose)
        ),
        format!(
            "Provider label (not identity): {}",
            quoted(&credential.request.provider)
        ),
        format!(
            "Bound provider: client {} ({})",
            provider.client,
            provider
                .credential_id
                .as_deref()
                .unwrap_or("local connection; no workload credential")
        ),
        format!(
            "Announced name (not identity): {}",
            provider
                .client_name
                .as_deref()
                .map_or_else(|| "none".to_owned(), quoted)
        ),
    ];
    for reference in &credential.request.references {
        lines.push(format!("Reference: {}", quoted(reference)));
    }
    lines.push(
        "The provider desktop must unlock 1Password locally; no secret values are shown."
            .to_owned(),
    );
    lines
}

/// Run `phux approve` as parsed.
pub(crate) fn approve(args: crate::commands::ApproveArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::ApproveArgs { id, yes, json } = args;
    run_approve(&id, yes, json.json, socket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client::approvals::Requester;

    mod live;

    #[test]
    fn a_line_names_the_requester_method_subjects_and_time_left() {
        let approval = Approval {
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            requester: Requester {
                client: 4,
                credential_id: Some("sha256:ab".to_owned()),
                client_name: None,
            },
            method: "SIGNAL_TERMINAL".to_owned(),
            signal: Some("kill".to_owned()),
            subjects: vec!["terminal:3".to_owned()],
            credential: None,
            says: None,
            sent: None,
            requested_at_ms: 1_000,
            expires_at_ms: 121_000,
        };
        assert_eq!(
            approvals_table(&[approval], 21_000).lines(),
            [
                "ID                                ACTION              REQUESTER             EXPIRES",
                "0123456789abcdef0123456789abcdef  Force-quit pane @3  client 4 (sha256:ab)  in 100s",
            ]
        );
    }

    #[test]
    fn a_confirmation_names_every_subject_even_when_the_row_counts_them() {
        let approval = Approval {
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            requester: Requester {
                client: 4,
                credential_id: None,
                client_name: None,
            },
            method: "KILL_RESOURCES".to_owned(),
            signal: None,
            subjects: ["terminal:1", "terminal:2", "terminal:3", "terminal:5"]
                .map(str::to_owned)
                .to_vec(),
            credential: None,
            says: None,
            sent: None,
            requested_at_ms: 1_000,
            expires_at_ms: 121_000,
        };
        let prompt = confirmation_prompt(&approval, 21_000);
        assert!(prompt.contains("Close 4 panes"), "{prompt}");
        for detail in [
            "Method: 'KILL_RESOURCES'",
            "Signal: none",
            "Subjects: 'terminal:1', 'terminal:2', 'terminal:3', 'terminal:5'",
        ] {
            assert!(prompt.contains(detail), "missing {detail}: {prompt}");
        }
    }

    #[test]
    fn a_confirmation_quotes_the_exact_signal() {
        let approval = Approval {
            id: "0123456789abcdef0123456789abcdef".to_owned(),
            requester: Requester {
                client: 4,
                credential_id: None,
                client_name: None,
            },
            method: "SIGNAL_TERMINAL".to_owned(),
            signal: Some("kill".to_owned()),
            subjects: vec!["terminal:3".to_owned()],
            credential: None,
            says: None,
            sent: None,
            requested_at_ms: 1_000,
            expires_at_ms: 121_000,
        };
        let prompt = confirmation_prompt(&approval, 21_000);
        assert!(prompt.contains("Signal: 'kill'"), "{prompt}");
        assert!(prompt.contains("Subjects: 'terminal:3'"), "{prompt}");
    }

    #[test]
    fn share_confirm_rejects_a_malformed_id_before_any_dial() {
        assert_eq!(
            confirm_share("nope", false, Some(PathBuf::from("/nonexistent/phux.sock"))),
            ExitCode::from(2)
        );
    }

    #[test]
    fn a_malformed_id_is_a_usage_error_before_any_dial() {
        for json in [false, true] {
            assert_eq!(
                run_decision(
                    "nope",
                    Decision::Deny,
                    true,
                    json,
                    Some(PathBuf::from("/nonexistent/phux.sock"))
                ),
                ExitCode::from(2)
            );
        }
    }

    #[test]
    fn credential_confirmation_names_exact_refs_purpose_and_bound_identity() {
        let record = br#"{"id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","requester":{"client":3,"credential_id":"sha256:requester"},"method":"CREDENTIAL_REQUEST","requested_at_ms":1,"expires_at_ms":20000,"credential":{"request":{"provider":"desktop","references":["op://vault/item/field"],"purpose":"Run tests"},"provider":{"client":8,"credential_id":"sha256:bound","client_name":"a label"}}}"#;
        let line = approvals_table(&[Approval::parse(record).unwrap()], 1000)
            .lines()
            .join("\n");
        for detail in [
            "1Password",
            "Purpose (untrusted requester text): 'Run tests'",
            "Announced name (not identity): 'a label'",
            "op://vault/item/field",
            "client 3 (sha256:requester)",
            "Bound provider: client 8 (sha256:bound)",
            "Announced name (not identity)",
            "unlock 1Password locally",
        ] {
            assert!(line.contains(detail), "missing {detail}");
        }
    }

    #[tokio::test]
    async fn unattended_decisions_neither_offer_credential_review_nor_preread_metadata() {
        use phux_client::testkit::{ScriptSpec, ScriptedServer};
        use phux_protocol::wire::frame::{ErrorCode, FrameKind};
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("approvals.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let id = ApprovalId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        for decision in [Decision::Approve, Decision::Deny] {
            let spec = ScriptSpec::new()
                .refuse_metadata(ErrorCode::PermissionDenied, "no Global observation");
            let server = ScriptedServer::accept(&listener, spec);
            let client = async {
                let target = ServerTarget::local(&socket);
                let conn = prepare_decision(&target, id, decision, true, false)
                    .await
                    .unwrap();
                conn.shutdown().await;
            };
            let (seen, ()) = tokio::join!(server, client);
            assert!(
                matches!(
                    seen.as_slice(),
                    [FrameKind::Hello { client_caps, .. }] if !client_caps.credential_approvals
                ),
                "unattended preparation must only send an opaque HELLO: {seen:?}"
            );
        }
    }
}
