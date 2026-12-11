//! The submit leg: one batch under one operation id, retried while the
//! lane is busy and, with `--when-quiet`, while someone types.

use std::time::{Duration, Instant};

use phux_protocol::ids::{InputOperationId, ResourceId};
use phux_protocol::input::InputEvent;
use phux_protocol::wire::frame::FrameKind;

use super::{
    ApplyVerdict, PromptQuiet, Refusal, SUBMIT_REQUEST_ID, apply_input_gated, backoff_schedule,
    submit_with_backoff,
};
use crate::attach::AttachError;
use crate::attach::connection::Connection;

/// How often a quiet-gated prompt asks again while someone types.
const QUIET_POLL: Duration = Duration::from_millis(200);

/// What one `APPLY_INPUT` submit produced, with everything the report needs
/// from it.
pub(super) struct Submitted {
    /// The verdict the last attempt read.
    pub(super) verdict: ApplyVerdict,
    /// How many attempts the batch took.
    pub(super) attempts: u32,
    /// The retry budget the schedule allowed, in milliseconds.
    pub(super) budget_ms: u64,
    /// Wall time the whole submit took, in milliseconds.
    pub(super) submit_ms: u64,
    /// Frames the server pushed ahead of the result.
    pub(super) interleaved: Vec<FrameKind>,
}

/// Submit the batch under `operation_id`, retried on `RESOURCE_EXHAUSTED`
/// and, with `quiet`, while someone types, always under that same id.
pub(super) async fn submit_batch(
    conn: &mut Connection,
    terminal: &ResourceId,
    operation_id: InputOperationId,
    events: Vec<InputEvent>,
    quiet: Option<&PromptQuiet>,
) -> Result<Submitted, AttachError> {
    let schedule = backoff_schedule(&operation_id);
    let budget_ms = schedule
        .iter()
        .map(|step| u64::try_from(step.as_millis()).unwrap_or(u64::MAX))
        .sum();
    let started = Instant::now();
    let quiet_ms = quiet.map(|quiet| u32::try_from(quiet.quiet.as_millis()).unwrap_or(u32::MAX));
    let mut interleaved: Vec<FrameKind> = Vec::new();
    let mut attempts: u32 = 0;
    let verdict = loop {
        let (verdict, tries) = submit_with_backoff(operation_id, &schedule, async |id| {
            let (verdict, frames) = apply_input_gated(
                &mut *conn,
                terminal,
                id,
                events.clone(),
                SUBMIT_REQUEST_ID,
                quiet_ms,
            )
            .await?;
            interleaved.extend(frames);
            Ok::<_, AttachError>(verdict)
        })
        .await?;
        attempts = tries.saturating_add(attempts);
        let left = quiet.map_or(Duration::ZERO, |quiet| {
            quiet.timeout.saturating_sub(started.elapsed())
        });
        if !matches!(verdict, ApplyVerdict::Refused(Refusal::NotQuiet(_))) || left.is_zero() {
            break verdict;
        }
        tokio::time::sleep(QUIET_POLL.min(left)).await;
    };
    let submit_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(Submitted {
        verdict,
        attempts,
        budget_ms,
        submit_ms,
        interleaved,
    })
}
