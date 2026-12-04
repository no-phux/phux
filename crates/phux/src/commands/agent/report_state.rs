//! Hook-only ingress for detector-owned lifecycle state.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::read::Verb;
use phux_protocol::caps::ServerFeature;
use phux_protocol::wire::frame::{Command, CommandResult, ReportedAgentState};

use super::record::with_target_pane;

pub(super) fn run(target: &str, state: &str, socket: Option<PathBuf>) -> ExitCode {
    let state = match state {
        "working" => ReportedAgentState::Working,
        "blocked" => ReportedAgentState::Blocked,
        "done" => ReportedAgentState::Done,
        _ => return ExitCode::FAILURE,
    };
    with_target_pane(
        Some(target),
        socket,
        Verb::AgentReportState.name(),
        Some(Verb::AgentReportState),
        false,
        move |conn, pane| {
            Box::pin(async move {
                let supported = conn.negotiated_bootstrap().is_some_and(|bootstrap| {
                    bootstrap
                        .server_features
                        .contains(ServerFeature::ReportAgentState)
                });
                if !supported {
                    error!("server does not support REPORT_AGENT_STATE; upgrade it");
                    return Ok(ExitCode::FAILURE);
                }
                let reply = conn
                    .request(
                        100,
                        Command::ReportAgentState {
                            terminal_id: pane,
                            state,
                        },
                    )
                    .await?
                    .into_result_ignoring_interleaved();
                let Some(why) = report_failure(&reply) else {
                    return Ok(ExitCode::SUCCESS);
                };
                error!("{why}");
                Ok(ExitCode::FAILURE)
            })
        },
    )
}

/// Why a `REPORT_AGENT_STATE` reply is not success, or `None` when it is: a
/// refusal names its code, any other reply its kind.
fn report_failure(reply: &CommandResult) -> Option<String> {
    match reply {
        CommandResult::Ok | CommandResult::OkWith(_) => None,
        CommandResult::Error { code, message } => Some(format!(
            "agent state report refused ({}): {message}",
            crate::replies::code(*code)
        )),
        other => Some(format!(
            "the server answered REPORT_AGENT_STATE with {}",
            crate::replies::kind(other)
        )),
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::wire::frame::{CommandResult, ErrorCode};

    use super::report_failure;

    #[test]
    fn a_refusal_names_its_code() {
        let reply = CommandResult::error(ErrorCode::TerminalNotFound, "no pane @9");
        assert_eq!(
            report_failure(&reply).as_deref(),
            Some("agent state report refused (pane not found): no pane @9")
        );
        assert_eq!(report_failure(&CommandResult::Ok), None);
    }
}
