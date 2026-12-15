//! The raw-archive escape hatch is an interactive, exact owner decision.
use crate::commands::json_err::{Refusal, codes};
use phux_client::attach::connection::Connection;
use phux_client::org::{self, OrgError, OrgOutcome};
use phux_protocol::wire::frame::ResourceRecord;
use std::io::IsTerminal as _;
use std::process::ExitCode;

/// Whether an ordinary relaunch was refused because no current trusted host
/// template admits the saved recipe: only an exact owner review clears it.
pub(super) fn needs_review(err: &OrgError) -> bool {
    matches!(
        err,
        OrgError::Refused(phux_protocol::wire::frame::Refusal::InvalidArgument { field, .. })
            if field == "archived_recipe"
    )
}

/// The command that reviews and approves `target`'s exact recipe.
pub(super) fn review_command(target: &str) -> String {
    format!("phux relaunch {target} --approve-raw")
}

/// [`Refusal::org`], naming the next-step command when the refusal has a
/// concrete CLI remedy (`relaunch --approve-raw`, or `phux kill` before `rm`).
pub(super) fn refusal(verb: &str, target: &str, err: &OrgError) -> Refusal {
    if needs_review(err) {
        return Refusal::new(
            err.code(),
            format!("{verb}: {err}"),
            format!(
                "see what it runs and approve it at a terminal: `{}`",
                review_command(target)
            ),
            2,
        )
        .with_recovery(err.recovery());
    }
    if verb == "rm"
        && let Some(remedy) = rm_remedy(target, err)
    {
        return Refusal::new(err.code(), format!("{verb}: {err}"), remedy, 2)
            .with_recovery(err.recovery());
    }
    Refusal::org(verb, err)
}

/// Concrete next-step hint when `phux rm` refuses a running pane or a
/// session that still holds panes.
fn rm_remedy(target: &str, err: &OrgError) -> Option<String> {
    use phux_protocol::wire::frame::Refusal as WireRefusal;
    let target = crate::commands::sh_quote(target);
    match err {
        OrgError::Refused(WireRefusal::NotEmpty { .. }) => Some(format!(
            "stop the session and its panes with `phux kill -- {target}`, or remove its panes first"
        )),
        OrgError::Refused(WireRefusal::InvalidArgument { field, reason })
            if field == "resource" && reason.contains("terminate it first") =>
        {
            Some(format!("stop it first with `phux kill -- {target}`"))
        }
        _ => None,
    }
}

/// `phux restore`'s lines for one refused pane: the refusal, then the review
/// command when only a review can admit it.
pub(super) fn refused_lines(key: &str, err: &OrgError) -> Vec<String> {
    let mut lines = vec![format!("  {key}  refused: {err}")];
    if needs_review(err) {
        lines.push(format!(
            "  {key}  review and approve it: {}",
            review_command(key)
        ));
    }
    lines
}

pub(super) async fn run(
    conn: &mut Connection,
    record: &ResourceRecord,
    target: &str,
    json: bool,
) -> Result<ExitCode, Refusal> {
    // There is no `--yes`: refuse before preparing anything without a person.
    if !std::io::stdin().is_terminal() {
        return Err(Refusal::new(
            codes::CONFIRMATION_REQUIRED,
            "relaunch --approve-raw: running a saved command again needs a typed yes",
            "nothing was started; run it from an interactive terminal (there is no --yes)",
            crate::commands::confirm::NOT_CONFIRMED,
        ));
    }
    let operation = org::mint_operation();
    let approval = org::prepare_relaunch(conn, operation, record.key, record.revision)
        .await
        .map_err(|error| Refusal::org("relaunch", &error))?;
    // The summary escapes control characters in untrusted recipe content;
    // `--json` shows the complete proposal, where JSON quoting does.
    eprintln!("This runs again on this computer:");
    for line in approval.summary() {
        eprintln!("  {line}");
    }
    if json {
        let displayed = serde_json::to_string_pretty(&approval)
            .map_err(|error| Refusal::org("relaunch", &OrgError::Unexpected(error.to_string())))?;
        eprintln!("Complete proposal (untrusted content):\n{displayed}");
    }
    if let Err(code) =
        crate::commands::confirm::confirmed_for(json, false, &format!("run {target} again"))
    {
        return Ok(code);
    }
    match org::approve_relaunch(conn, approval).await {
        Ok(OrgOutcome::Committed(receipt)) => super::finish(
            json,
            "relaunch",
            target,
            &record.key.to_string(),
            Ok(*receipt),
            &format!("restarting {target}"),
        ),
        Ok(OrgOutcome::Accepted) if json => Ok(crate::output::json(&serde_json::json!({
            "schema_version": 1, "verb": "relaunch", "operation": operation.to_hex(),
            "admission": "accepted", "execution": "unconfirmed",
        }))),
        Ok(OrgOutcome::Accepted) => {
            outln!("restarting {target}; phux hasn't confirmed it started yet");
            Ok(ExitCode::SUCCESS)
        }
        Ok(other) => Err(Refusal::org(
            "relaunch",
            &OrgError::Unexpected(format!("{other:?}")),
        )),
        Err(error) => Err(Refusal::org("relaunch", &error)),
    }
}
