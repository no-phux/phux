use std::path::Path;
use std::process::ExitCode;

use phux_client::layout::SplitDir;
use phux_client::spatial::Direction;
use phux_protocol::wire::frame::{FrameKind, SpawnError, SpawnResult};

use crate::commands::json_err::codes;
use crate::commands::{SpawnSplit, cli_runtime, json_err, parse_target, partial};
use phux_client::agent_session_record::AgentSessionRecord;
use phux_client::spawn::{PlacedSpawn, PlacedSpawnError};

/// Resolve an explicit anchor and atomically create and place a Terminal.
#[allow(
    clippy::too_many_arguments,
    reason = "shared spawn placement keeps the complete CLI operation explicit"
)]
pub(crate) fn dispatch_spawn_placed(
    socket_path: &Path,
    frame: FrameKind,
    request_id: u32,
    verb: &str,
    target_text: &str,
    split: SpawnSplit,
    ratio: f32,
    agent_session: Option<&AgentSessionRecord>,
    json: bool,
) -> Result<SpawnResult, ExitCode> {
    let report = |err| report_placement_error(&err, socket_path, verb, target_text, json);
    let spawn = PlacedSpawn::from_spawn_frame(frame, split_dir(split), ratio, agent_session)
        .map_err(report)?;
    let selector = parse_target(Some(target_text)).map_err(|refusal| refusal.emit(json))?;
    let (result, degradation) = cli_runtime()?
        .block_on(spawn.run(socket_path, &selector, request_id))
        .map_err(report)?;
    if !json {
        for notice in degradation.notices() {
            warn!("{}", phux_client::state::partial_view_warning(verb, notice));
        }
    }
    Ok(result)
}

pub(crate) fn report_placement_error(
    err: &PlacedSpawnError,
    socket: &Path,
    verb: &str,
    target: &str,
    json: bool,
) -> ExitCode {
    if let PlacedSpawnError::Attach(err) = err {
        return json_err::report_no_server(json, err, socket, verb);
    }
    let (refusal, exit) = err.refusal(target);
    match err {
        PlacedSpawnError::Miss(miss) => partial::explained(refusal, exit, miss.why.clone()),
        _ => json_err::Refusal::from_error(refusal, exit),
    }
    .emit(json)
}

/// `--split` names the divider, the same word `mv` and `insert-pane` use.
/// Horizontal stacks the new pane below; vertical places it to the right.
pub(crate) fn split_dir(split: SpawnSplit) -> SplitDir {
    Direction::from(split).wire()
}

/// Report a spawn reply after the caller handles its success and replay cases.
pub(super) fn report_spawn_failure(json: bool, reply: &SpawnResult) -> ExitCode {
    if let SpawnResult::Err(err) = reply {
        return report_spawn_error(json, err);
    }
    // Any other reply is outside the vocabulary this command understands.
    error!(
        "{}",
        phux_client::explain::unexpected_reply("SPAWN_RESOURCE")
    );
    ExitCode::FAILURE
}

/// Map the typed `SpawnError` to an actionable diagnostic
/// ([`phux_client::spawn::spawn_error_message`]), as the JSON error document
/// under `json`. Exits 1.
pub(crate) fn report_spawn_error(json: bool, err: &SpawnError) -> ExitCode {
    if phux_client::spawn::spawn_outcome_unknown(err) {
        return json_err::Refusal::new(
            codes::SPAWN_OUTCOME_UNKNOWN,
            phux_client::spawn::spawn_error_message(err),
            "run `phux ls` to see whether the pane exists before retrying",
            1,
        )
        .emit(json);
    }
    json_err::Refusal::new(
        codes::SPAWN_FAILED,
        phux_client::spawn::spawn_error_message(err),
        "check the command and working directory; `phux logs` has the server's view",
        1,
    )
    .emit(json)
}

#[cfg(test)]
mod tests;
