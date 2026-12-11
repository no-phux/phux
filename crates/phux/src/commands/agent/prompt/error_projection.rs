//! Stable CLI/MCP projection of typed prompt failures and recovery facts.
use super::{AttachError, ExitCode, PromptError, Refusal, codes, json_err};

/// Map the client refusal enum onto the CLI's one closed error-code table.
pub(crate) const fn refusal_code(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::EmptyText => codes::PROMPT_EMPTY,
        Refusal::MultilineText { .. } => codes::PROMPT_MULTILINE,
        Refusal::TooLarge { .. } => codes::INPUT_TOO_LARGE,
        Refusal::SatelliteTarget { .. } => codes::SATELLITE_TARGET,
        Refusal::NoAgentRecord => codes::NO_AGENT_RECORD,
        Refusal::AgentMismatch(_) => codes::AGENT_MISMATCH,
        Refusal::InputLeaseHeld(_) => codes::INPUT_LEASE_HELD,
        Refusal::CanonicalLimitExceeded(_) => codes::CANONICAL_LIMIT_EXCEEDED,
        Refusal::UnsafePaste(_) => codes::UNSAFE_PASTE,
        Refusal::InvalidBatch(_) => codes::INVALID_INPUT_BATCH,
        Refusal::PermissionDenied(_) => codes::PERMISSION_DENIED,
        Refusal::QuietUnsupported => codes::SERVER_TOO_OLD,
    }
}

/// What differs between the verbs that share the failure table.
pub(crate) struct FailureVerb<'a> {
    /// The verb as typed, such as `agent prompt`.
    pub(crate) name: &'static str,
    /// The published code for an input lane that stayed busy.
    pub(crate) busy_code: &'static str,
    /// The invocation's operation id, when the verb publishes
    /// `error.recovery`.
    pub(crate) recovery_operation: Option<&'a str>,
}

/// Map a [`PromptError`] onto its one published reading: code, exit status,
/// and remedy.
fn failure_details(
    verb: &FailureVerb<'_>,
    label: &str,
    socket_path: &std::path::Path,
    err: &PromptError,
) -> json_err::Refusal {
    let name = verb.name;
    let error = |code: &'static str, message: String, remedy: &str| {
        json_err::CliError::new(code, message, remedy)
    };
    let error = match err {
        PromptError::Refused(refusal) => error(
            refusal_code(refusal),
            format!("{label}: {refusal}; nothing was sent"),
            &remedy_for(refusal),
        ),
        PromptError::LaneBusy {
            attempts,
            budget_ms,
            operation_id,
            ..
        } => error(
            verb.busy_code,
            format!(
                "{label}: the pane's acknowledged input stayed busy across {attempts} \
                 attempts over {budget_ms}ms (operation {operation_id}); nothing was written"
            ),
            "re-run once the other acknowledged write to this pane resolves",
        ),
        PromptError::NotQuiet { operation_id } => error(
            codes::TIMED_OUT,
            format!(
                "{label}: someone kept typing into the pane until the timeout (operation \
                 {operation_id}); nothing was written"
            ),
            "nothing reached the pane: re-run later, or with a longer --timeout",
        ),
        PromptError::NotFound(message) => error(
            json_err::codes::NO_SUCH_TARGET,
            format!("{label} is gone: {message}"),
            "re-resolve the target with `phux agent list`",
        ),
        PromptError::DeliveryUnknown {
            operation_id,
            message,
        } => error(
            codes::DELIVERY_UNKNOWN,
            format!("{label}: delivery is unknown (operation {operation_id}): {message}"),
            "DO NOT RESEND: read the pane with `phux agent explain` or `phux snapshot`",
        ),
        PromptError::NotWritten {
            operation_id,
            message,
        } => error(
            codes::INPUT_NOT_WRITTEN,
            format!("{label}: nothing was written (operation {operation_id}): {message}"),
            "nothing reached the pane, so re-running this command is safe",
        ),
        PromptError::OccupantChanged {
            detail,
            operation_id,
            delivery,
        } => error(
            codes::UNKNOWN_OCCUPANT,
            format!(
                "{label}: {detail} while operation {operation_id} was in flight, so a '{}' \
                 delivery went to an unknown occupant",
                delivery.as_str()
            ),
            "read the pane before resending",
        ),
        PromptError::Departed {
            from,
            reason,
            operation_id,
            ..
        } => error(
            codes::AGENT_DEPARTED,
            format!(
                "{label}: the input was delivered (operation {operation_id}) but the agent \
                 departed from '{}' while waiting: {}",
                from.as_str(),
                reason.as_str()
            ),
            "inspect the pane with `phux agent explain` or `phux snapshot`",
        ),
        PromptError::Transport(err @ AttachError::Io(_)) => {
            json_err::no_server_error(err, socket_path, name)
        }
        PromptError::Transport(err) => error(
            json_err::codes::TRANSPORT,
            format!("{name} failed: {err}"),
            "delivery is unknown: read the pane before resending, and run `phux doctor`",
        ),
    };
    let exit = match err {
        PromptError::Refused(_) => crate::exit_codes::EXIT_USAGE,
        PromptError::NotQuiet { .. } => crate::exit_codes::EXIT_WAIT_TIMEOUT,
        _ => crate::exit_codes::EXIT_FAILURE,
    };
    let Some(fallback) = verb.recovery_operation else {
        return json_err::Refusal::from_error(error, exit);
    };
    let mut recovery = err.recovery();
    recovery
        .operation_id
        .get_or_insert_with(|| fallback.to_owned());
    json_err::Refusal::from_error(error.with_recovery(recovery), exit)
}

/// Report an acknowledged-input failure for `verb`.
pub(crate) fn report_failure(
    verb: &FailureVerb<'_>,
    json: bool,
    label: &str,
    socket_path: &std::path::Path,
    err: &PromptError,
) -> ExitCode {
    // Only a verb that publishes recovery needs the JSON no-server document
    // built here; the shared one also picks the never-answered exit status.
    if (!json || verb.recovery_operation.is_none())
        && let PromptError::Transport(err @ AttachError::Io(_)) = err
    {
        return json_err::report_no_server(json, err, socket_path, verb.name);
    }
    failure_details(verb, label, socket_path, err).emit(json)
}

/// The way out of each refusal, in one line.
fn remedy_for(refusal: &Refusal) -> String {
    let remedy = match refusal {
        Refusal::EmptyText => "pass the prompt text as the second argument",
        Refusal::MultilineText { .. } => {
            "send a single-line prompt; put multi-line content in a file the agent can read"
        }
        Refusal::TooLarge { .. } => {
            "send less in one operation; phux will not split one batch across operations"
        }
        Refusal::SatelliteTarget { host } => {
            return format!(
                "dial the machine that owns the pane instead of the hub: `phux host add \
                 {host} <endpoint>`"
            );
        }
        Refusal::NoAgentRecord => {
            "use `phux send-keys` to address the pane itself, or declare the agent with \
             `phux agent set`"
        }
        Refusal::AgentMismatch(_) => {
            "re-resolve the target, or use `phux send-keys` if you meant the pane rather \
             than the agent"
        }
        Refusal::InputLeaseHeld(_) => {
            "wait for the holder of this pane's input lease to finish, then re-run"
        }
        Refusal::CanonicalLimitExceeded(_) => {
            "check what is running in the pane: a canonical-mode line reader is not an agent TUI"
        }
        Refusal::UnsafePaste(_) | Refusal::InvalidBatch(_) => {
            "nothing was written; please report this"
        }
        Refusal::PermissionDenied(_) => "this client is not permitted to write to that pane",
        Refusal::QuietUnsupported => "upgrade the server, or send without --when-quiet",
    };
    remedy.to_owned()
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn post_submit_io_failure_keeps_original_identity_and_unknown_effects() {
        let error = PromptError::Transport(AttachError::Io(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "reply lost after submit",
        )));
        let verb = FailureVerb {
            name: "agent prompt",
            busy_code: codes::INPUT_BUSY,
            recovery_operation: Some("original-input-id"),
        };
        let failure = failure_details(
            &verb,
            "@7",
            std::path::Path::new("/tmp/not-an-authority.sock"),
            &error,
        );
        let document = json_err::error_document(&failure.err, failure.exit);
        assert_eq!(
            document["error"]["recovery"]["operation_id"],
            "original-input-id"
        );
        assert_eq!(document["error"]["recovery"]["effect_certainty"], "unknown");
        assert_eq!(
            document["error"]["recovery"]["scope"]["kind"],
            "input_server_incarnation"
        );
        assert!(document["error"]["recovery"]["scope"].get("id").is_none());
    }
}
