//! Exact session creation and truthful admission/execution-stage diagnostics.

use std::process::ExitCode;

use crate::commands::json_err::{Refusal, codes};
use crate::commands::server_target::ServerTarget;
use phux_client::session::CreateSessionError;

/// The refusal of a new session whose name another has.
pub(crate) fn name_taken(name: &str) -> Refusal {
    Refusal::new(
        codes::SESSION_EXISTS,
        format!("session '{name}' already exists"),
        format!("attach it with `phux attach {name}`, or pick another name"),
        1,
    )
}

/// Map a [`CreateSessionError`] to the failure code, attributing transport
/// failures to `"new"`.
pub(crate) fn report_create_session_error(
    server: &ServerTarget,
    json: bool,
    err: CreateSessionError,
) -> ExitCode {
    match err {
        CreateSessionError::Attach(err) => server.report_unreachable(json, &err, "new"),
        CreateSessionError::Org(err) => {
            use crate::commands::json_err::{CliError, emit};
            let error = CliError::new(
                codes::SESSION_CREATE_FAILED,
                format!("create-session failed: {err}"),
                "inspect authoritative state with phux ls; keep the original operation identity and do not blindly retry an uncertain creation",
            ).with_cause_code(err.code()).with_recovery(err.recovery());
            emit(json, &error, 1)
        }
    }
}

/// A receipt proves acceptance, not a usable live pane. Keep that distinction
/// in the frozen error projection and retain every durable identity for recovery.
pub(crate) fn committed_session_error(
    name: &str,
    receipt: &phux_protocol::wire::frame::Committed,
) -> crate::commands::json_err::CliError {
    use crate::commands::json_err::CliError;
    use phux_client::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};
    let authority = receipt.authority.map(|id| id.to_string());
    let session = receipt.session.map(|id| id.to_string());
    let resource = receipt.resource.map(|id| id.to_string());
    CliError::new(
        codes::SESSION_CREATE_FAILED,
        format!(
            "session '{name}' operation {} committed, but no usable live pane was confirmed \
             (session {}; resource {})",
            receipt.operation.to_hex(),
            session.as_deref().unwrap_or("not reported"),
            resource.as_deref().unwrap_or("not reported"),
        ),
        "inspect `phux ls --json` and reconcile the retained session/launch intent; \
         do not automatically create again under a new operation",
    )
    .with_recovery(
        Recovery::new(
            ScopeKind::OrganizationAuthority,
            Some(receipt.operation.to_hex()),
            EffectCertainty::Applied,
            NextAction::Reconcile,
        )
        .with_scope_id(authority.as_deref()),
    )
}
