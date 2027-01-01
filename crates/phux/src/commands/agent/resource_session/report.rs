//! Reading `--data`, and printing documents and session errors.

use super::*;

/// `--data`: inline JSON, `-` for stdin, `{}` when omitted.
pub(crate) fn read_data(data: Option<&str>) -> Result<serde_json::Value, AgentSessionError> {
    let text = match data {
        None => return Ok(serde_json::json!({})),
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|err| AgentSessionError::RecordInvalid(format!("--data - : {err}")))?;
            text
        }
        Some(inline) => inline.to_owned(),
    };
    serde_json::from_str(&text)
        .map_err(|err| AgentSessionError::RecordInvalid(format!("--data is not JSON: {err}")))
}

/// Map a library failure onto the closed error-code vocabulary and exit.
pub(crate) fn report_session_error(
    json: bool,
    err: &AgentSessionError,
    socket_path: &Path,
    verb: &str,
) -> ExitCode {
    let (code, exit_code, remedy): (&'static str, u8, String) = match err {
        AgentSessionError::Unsupported => (
            json_err::codes::UNSUPPORTED_SERVER,
            EXIT_USAGE,
            "upgrade the server (`phux upgrade`), or keep using `phux agent set` / \
             `phux agent report-state`; `phux status --json` lists the advertised `features`"
                .to_owned(),
        ),
        AgentSessionError::NoSession { terminal } => (
            json_err::codes::NO_AGENT_SESSION,
            EXIT_USAGE,
            format!(
                "open one with `phux agent session open {} --provider claude`, or the name of \
                 another agent; `phux ls --json` \
                 lists every resource with its kind and parent",
                phux_client::selector::format_terminal_id(terminal)
            ),
        ),
        AgentSessionError::AmbiguousSession { .. } => (
            json_err::codes::AGENT_SESSION_AMBIGUOUS,
            EXIT_USAGE,
            "address the session directly by its @N".to_owned(),
        ),
        AgentSessionError::WrongKind { expected, .. } => (
            json_err::codes::WRONG_RESOURCE_KIND,
            EXIT_USAGE,
            format!("name a {expected} resource; `phux ls --json` lists every resource's kind"),
        ),
        AgentSessionError::ParentNotFound { .. } => (
            json_err::codes::PARENT_NOT_FOUND,
            EXIT_FAILURE,
            "the pane went away between the lookup and the spawn; re-read `phux ls --json`"
                .to_owned(),
        ),
        AgentSessionError::ParentKindMismatch { .. } => (
            json_err::codes::PARENT_KIND_MISMATCH,
            EXIT_USAGE,
            "name the pane hosting the agent, not another session".to_owned(),
        ),
        AgentSessionError::RecordInvalid(_) => (
            json_err::codes::RECORD_INVALID,
            EXIT_USAGE,
            format!(
                "--type is one of {}; --data is a JSON object under 16 KiB",
                agent_session::EVENT_TYPES.join(", ")
            ),
        ),
        AgentSessionError::NotProducer { .. } => (
            json_err::codes::NOT_PRODUCER,
            EXIT_USAGE,
            "append from a local connection (this machine's socket or localhost); a remote \
             peer cannot feed a session, and an SDK-owned session takes appends only from its \
             native controller"
                .to_owned(),
        ),
        AgentSessionError::Overflow(_) => (
            json_err::codes::OVERFLOW,
            EXIT_USAGE,
            "raise `defaults.agent-log-bytes`, or emit smaller records".to_owned(),
        ),
        AgentSessionError::OutcomeUnknown(_) => (
            json_err::codes::SPAWN_OUTCOME_UNKNOWN,
            EXIT_FAILURE,
            "run `phux ls` to see whether the agent session exists before retrying".to_owned(),
        ),
        AgentSessionError::Refused(_) => (
            json_err::codes::AGENT_SESSION_REFUSED,
            EXIT_FAILURE,
            "run `phux doctor` for a health check".to_owned(),
        ),
        AgentSessionError::Transport(inner) => {
            return crate::commands::no_server::report_no_server(json, inner, socket_path, verb);
        }
    };
    json_err::Refusal::new(code, format!("{verb}: {err}"), remedy, exit_code).emit(json)
}
