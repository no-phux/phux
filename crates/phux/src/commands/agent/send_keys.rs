//! `phux agent send-keys`: send keys to a pane only if it is still hosting
//! the agent you think it is.
//!
//! 1. All keys are validated before any byte is written; no partial send.
//! 2. The pane's `phux.agent/v1` record is re-read on the same connection
//!    immediately before the write. That closes the resolve-then-type
//!    window, not a race against a concurrent writer.
//! 3. The whole batch is one acknowledged `APPLY_INPUT` operation: `OK` is
//!    a kernel-queue receipt and `INPUT_DELIVERY_UNKNOWN` is terminal.

use std::process::ExitCode;

use phux_client::agent::document::{AgentSendKeysDocument, SentAgent, V1};
use phux_client::agent_meta::AgentRecord;
use phux_client::agent_prompt::PromptOutcome;

/// Report a delivered batch: silence without `--json`, one document with it.
pub(crate) fn report_delivered(
    json: bool,
    label: &str,
    outcome: &PromptOutcome,
    keys: usize,
) -> ExitCode {
    if !json {
        return ExitCode::SUCCESS;
    }
    crate::output::json(&AgentSendKeysDocument {
        schema_version: V1,
        terminal: label.to_owned(),
        agent: SentAgent {
            name: outcome.agent.name.clone(),
            kind: outcome.agent.kind.clone(),
        },
        keys,
        verified: true,
        delivery: outcome.delivery.as_str(),
        operation_id: outcome.operation_id.clone(),
        attempts: outcome.attempts,
    })
}

/// Describe how `record` fails the caller's expectation, or `None` if it
/// meets it (with no expectation, any identified agent does).
///
/// `--expect-agent` matches the name or the kind: phux names agents after
/// their kind (`opencode`, `opencode-2`), and `--expect-agent opencode`
/// predates the suffix.
pub(crate) fn identity_mismatch(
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
