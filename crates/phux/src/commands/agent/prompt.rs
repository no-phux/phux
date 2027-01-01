//! `phux agent prompt`: hand an agent a turn's worth of work, with a
//! receipt, over the acknowledged `APPLY_INPUT` lane.
//!
//! A prompt is not idempotent at the receiver, so the rules callers rely on:
//!
//! 1. `INPUT_DELIVERY_UNKNOWN` is terminal: exit 1, never retried; the
//!    recovery is to read the pane.
//! 2. `INPUT_NOT_WRITTEN` is provably nothing-written: exit 1, and
//!    resubmitting is safe.
//! 3. One operation id per invocation, reused by every internal retry.
//! 4. An older server or a satellite target is refused (exit 2), never
//!    downgraded to `ROUTE_INPUT`.
//!
//! `OK` means the bytes are in the tty input queue, not that they were
//! consumed; `--wait` reports an observed detector transition.

use std::process::ExitCode;

use phux_client::agent::document::{AgentPromptDocument, PromptAgent, V1};
use phux_client::agent_prompt::{PromptError, PromptOutcome, Refusal};
use phux_client::attach::AttachError;

use crate::commands::json_err;
use crate::commands::json_err::codes;

mod error_projection;
pub(crate) use error_projection::FailureVerb;
pub(crate) use error_projection::failure_details;

/// `--until` or `--timeout` without `--wait`.
pub(crate) fn no_gate() -> json_err::Refusal {
    json_err::Refusal::new(
        json_err::codes::INVALID_SELECTOR,
        "--until and --timeout describe a completion gate, which only --wait opens",
        "add --wait, or drop them: without --wait this verb reports delivery, \
             which is a different answer from completion",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// Render a delivered prompt and pick its exit code.
pub(crate) fn report(
    label: &str,
    outcome: &PromptOutcome,
    elapsed_ms: u64,
    json: bool,
) -> ExitCode {
    let waited_ms = elapsed_ms.saturating_sub(outcome.submit_ms);
    let satisfied = outcome.transition_observed();
    let timed_out = outcome.wait.is_some() && !satisfied;

    if json {
        let document = AgentPromptDocument {
            schema_version: V1,
            terminal: label.to_owned(),
            delivery: outcome.delivery.as_str(),
            operation_id: outcome.operation_id.clone(),
            agent: PromptAgent::from(&outcome.agent),
            pre_submit_state: outcome.pre_submit_state.as_str(),
            // Null: L3 cannot tell detector-owned from declared records, so
            // no freshness bound can be claimed.
            staleness_bound_ms: (),
            attempts: outcome.attempts,
            submit_ms: outcome.submit_ms,
            transition_observed: satisfied,
            // "level" is reserved but never emitted: only a transition satisfies.
            matched_by: satisfied.then_some("transition"),
            edge: outcome
                .wait
                .as_ref()
                .and_then(|wait| wait.edge)
                .map(Into::into),
            waited_ms: outcome.wait.as_ref().map(|_| waited_ms),
            degraded_to_polling: outcome.degraded_to_polling,
        };
        let code = crate::output::json(&document);
        if code != ExitCode::SUCCESS {
            return code;
        }
    } else if let Some(edge) = outcome.wait.as_ref().and_then(|wait| wait.edge) {
        outln!(
            "{label}\t{}\t{} -> {}\tvia {}",
            outcome.agent.name,
            edge.from.as_str(),
            edge.to.as_str(),
            edge.via.as_str(),
        );
    }

    if !timed_out {
        return ExitCode::SUCCESS;
    }
    // The prompt landed; the turn did not visibly end. Say both.
    let last = outcome
        .wait
        .as_ref()
        .map_or(outcome.pre_submit_state, |wait| wait.last);
    super::wait::timed_out(
        json,
        format!(
            "prompt delivered to {label} (operation {}), but no transition into a target \
             state was observed before the timeout; it last held '{}'",
            outcome.operation_id,
            last.as_str(),
        ),
        &format!(
            "read the pane with `phux agent explain {label}` before resending: the prompt \
             was delivered, and resending is a duplicate turn"
        ),
    )
}
