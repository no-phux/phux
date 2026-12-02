//! `phux agent send-keys`: send keys to a pane only if it is still hosting
//! the agent you think it is.
//!
//! 1. All keys are validated before any byte is written; no partial send.
//! 2. The pane's `phux.agent/v1` record is re-read on the same connection
//!    immediately before the write. That closes the resolve-then-type
//!    window, not a race against a concurrent writer.
//! 3. The whole batch is one acknowledged `APPLY_INPUT` operation: `OK` is
//!    a kernel-queue receipt and `INPUT_DELIVERY_UNKNOWN` is terminal.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::agent_meta::AgentRecord;
use phux_client::agent_prompt::{PromptOutcome, deliver_acknowledged, validate_batch};
use phux_client::read::Verb;
use phux_config::socket::default_socket_path;
use phux_protocol::ids::InputOperationId;

use crate::commands::json_err::codes;
use crate::commands::{json_err, parse_selector, resolve_target_for_input};

use super::prompt::{FailureVerb, refusal_code, report_failure};

/// Why one key argument was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct KeySpecError {
    /// Zero-based position of the offending argument.
    pub(super) index: usize,
    /// The argument as typed.
    pub(super) spec: String,
    /// What is wrong with it.
    pub(super) reason: &'static str,
}

/// Validate every key argument, refusing the whole batch on the first
/// problem: shapes that look like a named key but are not (`C-cc`) would
/// otherwise be typed literally inside someone's turn.
pub(super) fn validate_key_specs(keys: &[String]) -> Result<(), KeySpecError> {
    for (index, spec) in keys.iter().enumerate() {
        let refuse = |reason: &'static str| KeySpecError {
            index,
            spec: spec.clone(),
            reason,
        };
        if spec.is_empty() {
            return Err(refuse("an empty argument types nothing"));
        }
        let lower = spec.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("c-") {
            let mut chars = rest.chars();
            match (chars.next(), chars.next()) {
                (Some(first), None) if first.is_ascii() => {}
                (None, _) => return Err(refuse("`C-` names no key")),
                (Some(_), None) => {
                    return Err(refuse(
                        "a control chord takes one ASCII character (`C-c`, `C-a`)",
                    ));
                }
                (Some(_), Some(_)) => {
                    return Err(refuse(
                        "a control chord takes exactly one character; `C-cc` would be \
                         typed literally",
                    ));
                }
            }
        } else if lower.strip_prefix("m-").is_some_and(str::is_empty) {
            return Err(refuse("`M-` names no key"));
        }
    }
    Ok(())
}

/// `phux agent send-keys TARGET KEYS... [--expect-agent NAME]
/// [--expect-kind KIND] [--json]`.
pub(super) fn run_agent_send_keys(
    target: &str,
    keys: &[String],
    flags: &super::action_flags::SendKeysFlags,
    socket: Option<PathBuf>,
) -> ExitCode {
    let json = flags.json;
    if keys.is_empty() {
        return json_err::emit(
            json,
            &json_err::CliError::new(
                codes::INVALID_KEY_SPEC,
                "no keys to send",
                "pass at least one key spec, e.g. `phux agent send-keys @7 \"yes\" Enter`",
            ),
            crate::exit_codes::EXIT_USAGE,
        );
    }
    // Contract 1: validate the whole batch before opening a connection.
    if let Err(err) = validate_key_specs(keys) {
        return json_err::emit(
            json,
            &json_err::CliError::new(
                codes::INVALID_KEY_SPEC,
                format!(
                    "key {} ('{}') is not a key spec: {}",
                    err.index.saturating_add(1),
                    err.spec,
                    err.reason
                ),
                "nothing was sent — all keys are validated before any byte is written",
            ),
            crate::exit_codes::EXIT_USAGE,
        );
    }
    let events = phux_client::send_keys::events_for(keys);
    // A literal run not followed by Enter is one event per character, so the
    // event cap is reachable; refuse rather than split the batch.
    if let Err(refusal) = validate_batch(&events) {
        return json_err::emit(
            json,
            &json_err::CliError::new(
                refusal_code(&refusal),
                format!("{refusal}; nothing was sent"),
                "send fewer keys per invocation. phux will not split one batch across two \
                 operations: a half-delivered key sequence is the failure all-or-nothing \
                 exists to prevent",
            ),
            crate::exit_codes::EXIT_USAGE,
        );
    }

    let selector = match parse_selector(Some(target)) {
        Ok(selector) => selector,
        Err(code) => return code,
    };
    let Some(operation_id) = InputOperationId::new(uuid::Uuid::new_v4().into_bytes()) else {
        return json_err::emit(
            json,
            &json_err::CliError::new(
                json_err::codes::INTERNAL_ERROR,
                "could not generate an input operation id",
                "report this: a v4 UUID is all-zero with probability 2^-128",
            ),
            crate::exit_codes::EXIT_FAILURE,
        );
    };
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let (expect_agent, expect_kind) = (flags.expect_agent.clone(), flags.expect_kind.clone());
    let key_count = keys.len();

    super::block_on(async move {
        let pane =
            match resolve_target_for_input(&socket_path, &selector, Verb::AgentSendKeys).await {
                Ok(id) => id,
                Err(refusal) => return refusal.emit(json),
            };
        let label = phux_client::selector::format_terminal_id(&pane);
        let verify = |record: &AgentRecord| {
            identity_mismatch(record, expect_agent.as_deref(), expect_kind.as_deref())
        };
        // Contracts 2 and 3, shared with `agent prompt`.
        let outcome = deliver_acknowledged(
            &socket_path,
            &pane,
            operation_id,
            events,
            &verify,
            // No completion gate: that is `agent prompt --wait`'s question.
            None,
        )
        .await;

        match outcome {
            Ok(outcome) => report_delivered(json, &label, &outcome, key_count),
            Err(err) => {
                // A busy lane keeps this verb's published `transport` code.
                let verb = FailureVerb {
                    name: "agent send-keys",
                    busy_code: json_err::codes::TRANSPORT,
                    recovery_operation: None,
                };
                report_failure(&verb, json, &label, &socket_path, &err)
            }
        }
    })
}

/// Report a delivered batch: silence without `--json`, one document with it.
fn report_delivered(json: bool, label: &str, outcome: &PromptOutcome, keys: usize) -> ExitCode {
    if !json {
        return ExitCode::SUCCESS;
    }
    let document = serde_json::json!({
        "schema_version": 1,
        "terminal": label,
        "agent": { "name": outcome.agent.name, "kind": outcome.agent.kind },
        "keys": keys,
        "verified": true,
        "delivery": outcome.delivery.as_str(),
        "operation_id": outcome.operation_id,
        "attempts": outcome.attempts,
    });
    crate::output::json(&document)
}

/// Describe how `record` fails the caller's expectation, or `None` if it
/// meets it (with no expectation, any identified agent does).
///
/// `--expect-agent` matches the name or the kind: phux names agents after
/// their kind (`opencode`, `opencode-2`), and `--expect-agent opencode`
/// predates the suffix.
pub(super) fn identity_mismatch(
    record: &AgentRecord,
    expect_agent: Option<&str>,
    expect_kind: Option<&str>,
) -> Option<String> {
    let is = |field: &str, expected: &str| field.trim().eq_ignore_ascii_case(expected.trim());
    if let Some(expected) = expect_agent
        && !is(&record.name, expected)
        && !record
            .kind
            .as_deref()
            .is_some_and(|kind| is(kind, expected))
    {
        return Some(format!("'{}', not '{expected}'", record.name));
    }
    if let Some(expected) = expect_kind {
        let actual = record.kind.as_deref().unwrap_or("");
        if !actual.trim().eq_ignore_ascii_case(expected.trim()) {
            return Some(format!(
                "'{}' of kind '{}', not kind '{expected}'",
                record.name, actual
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests;
