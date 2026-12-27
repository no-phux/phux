//! `phux agent wait` — block until a pane's agent *transitions* into a
//! lifecycle state.
//!
//! `phux agent show` is the level read; this waits for a transition, because
//! `idle` is the detector's fail-safe and a level match would pass a crashed
//! agent. The predicate lives in [`phux_client::agent_wait`].

use std::process::ExitCode;

use phux_client::agent_meta::{AgentMetaState, AgentRecord};
use phux_client::agent_wait::{
    AgentWaitResult, DEFAULT_UNTIL, DepartureReason, FleetAgentWaitResult, parse_until,
};
use phux_protocol::ids::ResourceId;

use crate::commands::json_err;

use phux_client::agent::detect::AgentStateReport;
use phux_client::agent::document::{AgentWaitDocument, V1, WaitAgent, WaitObservations};

/// Resolve `--until` words into the target set (shared with `agent prompt`),
/// or the refusal that replaces the wait.
pub(crate) fn resolve_until(until: &[String]) -> Result<Vec<AgentMetaState>, json_err::CliError> {
    let mut targets: Vec<AgentMetaState> = Vec::with_capacity(until.len());
    for word in until {
        let Some(state) = parse_until(word) else {
            return Err(json_err::CliError::new(
                json_err::codes::INVALID_SELECTOR,
                format!("'{word}' is not a waitable agent state"),
                "use one of: idle, working, blocked, done \
                 ('unknown' is departure, not a state to wait for)",
            ));
        };
        if !targets.contains(&state) {
            targets.push(state);
        }
    }
    if targets.is_empty() {
        targets.extend_from_slice(DEFAULT_UNTIL);
    }
    Ok(targets)
}

/// The pane has no agent.
pub(crate) fn no_record(label: &str) -> json_err::Refusal {
    json_err::Refusal::new(
        json_err::codes::NO_AGENT_RECORD,
        format!(
            "{label} declares no phux.agent/v1 record, so it has no agent \
                 lifecycle to wait on"
        ),
        "declare one with `phux agent set <TARGET> --name ...`, or run \
             `phux agent install-claude` so the agent publishes its own; \
             `phux wait` waits on screen content instead",
        crate::exit_codes::EXIT_USAGE,
    )
}

/// The agent went away during the wait.
pub(crate) fn departed(
    last: Option<&AgentRecord>,
    from: AgentMetaState,
    reason: DepartureReason,
) -> json_err::Refusal {
    let who = last.map_or_else(|| "the agent".to_owned(), |rec| format!("'{}'", rec.name));
    json_err::Refusal::new(
        json_err::codes::AGENT_DEPARTED,
        format!(
            "{who} departed from '{}' while waiting: {}",
            from.as_str(),
            reason.as_str()
        ),
        "a departure is not a completion — the agent went away rather \
             than settling; inspect the pane with `phux agent explain` or \
             `phux snapshot`",
        crate::exit_codes::EXIT_FAILURE,
    )
}

/// Render what `--any` came to and pick the exit code.
pub(crate) fn report_any_agent(
    result: &FleetAgentWaitResult,
    provenance: Option<AgentStateReport>,
    json: bool,
) -> ExitCode {
    let matched = result.matched.as_ref();
    if json {
        let document = AgentWaitDocument {
            schema_version: V1,
            terminal: matched
                .map(|matched| crate::commands::attach::far::address(&matched.terminal)),
            satisfied: result.satisfied(),
            edge: matched.map(|matched| matched.edge.into()),
            baseline: matched.map(|matched| matched.baseline.as_str()),
            state: matched.map(|matched| matched.edge.to.as_str()),
            agent: matched.map(|matched| WaitAgent::from(&matched.record)),
            observations: WaitObservations {
                agents: Some(result.agents),
                edges: result.edges,
                pushes: result.pushes,
                polls: result.polls,
            },
            detection: provenance,
        };
        let code = crate::output::json(&document);
        if code != ExitCode::SUCCESS {
            return code;
        }
    } else if let Some(matched) = matched {
        outln!(
            "{}\t{}\t{} -> {}\tvia {}",
            crate::commands::attach::far::address(&matched.terminal),
            matched.record.name,
            matched.edge.from.as_str(),
            matched.edge.to.as_str(),
            matched.edge.via.as_str(),
        );
    }
    if result.satisfied() {
        ExitCode::SUCCESS
    } else {
        timed_out(
            json,
            format!(
                "agent wait --any timed out; {} agent(s) were tracked and no matching \
                 transition was observed",
                result.agents,
            ),
            "raise `--timeout`, or read each agent's level with `phux agent list`",
        )
    }
}

/// Render the outcome and pick the exit code.
pub(crate) fn report(
    terminal: &ResourceId,
    result: &AgentWaitResult,
    provenance: Option<&AgentStateReport>,
    json: bool,
) -> ExitCode {
    let label = crate::commands::attach::far::address(terminal);
    if json {
        let document = AgentWaitDocument {
            schema_version: V1,
            terminal: Some(label.clone()),
            satisfied: result.satisfied(),
            edge: result.edge.map(Into::into),
            baseline: Some(result.baseline.as_str()),
            state: Some(result.last.as_str()),
            agent: result.record.as_ref().map(WaitAgent::from),
            observations: WaitObservations {
                agents: None,
                edges: result.edges,
                pushes: result.pushes,
                polls: result.polls,
            },
            // The detector's own evidence for the state the wait landed on.
            detection: provenance.cloned(),
        };
        let code = crate::output::json(&document);
        if code != ExitCode::SUCCESS {
            return code;
        }
    } else if let Some(edge) = result.edge {
        let name = result
            .record
            .as_ref()
            .map_or("agent", |record: &AgentRecord| record.name.as_str());
        let confidence =
            provenance.map_or_else(String::new, |report| format!("\t{:.2}", report.confidence));
        outln!(
            "{label}\t{name}\t{} -> {}\tvia {}{confidence}",
            edge.from.as_str(),
            edge.to.as_str(),
            edge.via.as_str(),
        );
    }

    if result.satisfied() {
        return ExitCode::SUCCESS;
    }
    // A pane already resting in a target state times out by design; say so.
    if result.baseline == result.last {
        return timed_out(
            json,
            format!(
                "agent wait timed out; {label} held '{}' for the whole wait and never \
                 transitioned ({} pushes, {} polls)",
                result.last.as_str(),
                result.pushes,
                result.polls,
            ),
            "a level read is `phux agent show`: this verb reports transitions, so that a \
             crashed agent resting at 'idle' cannot pass for a finished one",
        );
    }
    timed_out(
        json,
        format!(
            "agent wait timed out; {label} last observed '{}' after {} transition(s)",
            result.last.as_str(),
            result.edges,
        ),
        "raise `--timeout`, or read the agent's level with `phux agent show`",
    )
}

/// A wait that ran out of budget: `timed_out` under `--json`, prose otherwise.
pub(super) fn timed_out(json: bool, message: String, remedy: &str) -> ExitCode {
    json_err::Refusal::new(
        json_err::codes::TIMED_OUT,
        message,
        remedy,
        crate::exit_codes::EXIT_WAIT_TIMEOUT,
    )
    .emit(json)
}

#[cfg(test)]
mod tests {

    use super::*;

    /// The whole `--until` resolution, as the verb runs it: every known state
    /// resolves, including hook-produced `done`; unknown words are refused.
    #[test]
    fn resolve_until_accepts_done_and_refuses_unknown_words() {
        assert_eq!(
            resolve_until(&[]).ok().as_deref(),
            Some(DEFAULT_UNTIL),
            "no --until is the default set"
        );
        assert_eq!(
            resolve_until(&["done".to_owned(), "idle".to_owned()]).ok(),
            Some(vec![AgentMetaState::Done, AgentMetaState::Idle])
        );

        let err = resolve_until(&["finished".to_owned()]).expect_err("unknown word is refused");
        assert_eq!(err.code, json_err::codes::INVALID_SELECTOR);
    }

    #[test]
    fn any_is_accepted_without_a_target_and_conflicts_with_one() {
        assert!(crate::parse_cli(["phux", "agent", "wait", "--any"]).is_ok());
        assert!(
            crate::parse_cli(["phux", "agent", "wait", "@7", "--any"]).is_err(),
            "a fleet wait and one resolved target are different ownership scopes"
        );
    }

    /// A satellite target is refused up front, never read back from the hub's
    /// empty store as `no_agent_record`.
    #[test]
    fn a_satellite_target_is_refused_and_a_local_one_is_not() {
        assert!(satellite_refusal(&ResourceId::local(3)).is_none());

        let err = satellite_refusal(&ResourceId::Satellite {
            host: phux_protocol::ids::SatelliteHost::new("gpubox"),
            id: 7,
        })
        .expect("a satellite target is refused");
        assert_eq!(err.code, json_err::codes::SATELLITE_TARGET);
        let doc = json_err::error_document(&err, crate::exit_codes::EXIT_USAGE);
        assert_eq!(doc["exit_code"], 2);
        assert_eq!(doc["error"]["code"], "satellite_target");
    }
}
