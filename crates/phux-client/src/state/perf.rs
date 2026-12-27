//! `GET_PERF` and `PERF_CONTROL`: server performance telemetry and tracing.

use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// `GET_PERF`: the server's performance telemetry; `reset` zeroes it after
/// the snapshot. A server that predates it refuses.
pub async fn get_perf_on(
    conn: &mut Connection,
    reset: bool,
) -> Result<phux_perf::PerfReport, AttachError> {
    const REQUEST_ID: u32 = 0;
    let (result, _interleaved) = conn
        .request(REQUEST_ID, Command::GetPerf { reset })
        .await?
        .into_parts();
    match result {
        CommandResult::OkWith(CommandValue::Json(json)) => phux_perf::PerfReport::from_json(&json)
            .map_err(|err| {
                AttachError::Protocol(format!("GET_PERF returned unparseable JSON: {err}"))
            }),
        CommandResult::Error { message, .. } => Err(AttachError::Refused(message)),
        other => Err(AttachError::Protocol(crate::explain::explain_unexpected(
            "GET_PERF", &other,
        ))),
    }
}
