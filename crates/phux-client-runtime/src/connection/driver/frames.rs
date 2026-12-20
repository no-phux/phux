//! Native lock handoff and engine execution for one ordered transport batch.

use std::sync::MutexGuard;

use bytes::Bytes;
use phux_protocol::wire::frame::{CommandResult, CommandValue, FrameKind};

use super::super::{Shared, lock, trace};
use crate::control::frames::stepped::{BatchStep, FrameBatch};
use crate::control::{ControlError, ControlPlane, Status};

/// Execute each handed-out engine batch once, with no control lock held.
/// Borrowed socket payloads and contiguous engine batching stay unchanged.
pub(crate) fn feed_shared_unlocked(
    shared: &Shared,
    frames: Vec<Bytes>,
) -> Result<(), ControlError> {
    drive(
        shared,
        FrameBatch::new(frames.into_iter(), |plane, bytes| {
            plane.decode_shared_frame(&bytes)
        }),
    )
}

/// Already-decoded embedded frames keep their owned payload without copying.
pub(crate) fn feed_unlocked(shared: &Shared, frame: FrameKind) -> Result<(), ControlError> {
    drive(
        shared,
        FrameBatch::new(std::iter::once(frame), |_, frame| Ok(Some(frame))),
    )
}

fn drive(shared: &Shared, mut batch: FrameBatch<impl Iterator>) -> Result<(), ControlError> {
    let mut step = with_plane(shared, |plane| {
        let step = plane.step_frame_batch(&mut batch);
        advance_frames(plane, &mut batch, step)
    });
    loop {
        match step {
            BatchStep::Done(result) => return result,
            BatchStep::Apply(apply) => {
                let outcomes = apply.engine.apply_batch(apply.events);
                step = with_plane(shared, |plane| {
                    let completed =
                        plane.complete_frame_apply(&mut batch, apply.geometry, outcomes);
                    advance_frames(plane, &mut batch, completed)
                });
            }
            BatchStep::Frame(_) => unreachable!("advance_frames consumes semantic frames"),
        }
    }
}

/// Run `f` under the control lock, after stamping the plane with the time.
pub(super) fn with_plane<R>(shared: &Shared, f: impl FnOnce(&mut ControlPlane) -> R) -> R {
    f(&mut stamped(lock(shared)))
}

/// A drain or new input can beat the driver's timer to an expired key.
/// Publish that loss after unlocking, even if no more frames arrive.
pub(crate) fn with_input<R>(
    shared: &Shared,
    wake: impl FnOnce(),
    f: impl FnOnce(&mut ControlPlane) -> R,
) -> R {
    let (expired, result) = with_plane(shared, |plane| {
        // A getter can also use this lock. Only wake if the operation
        // actually removed a due deadline; reads leave it for the timer.
        let due = plane
            .typed_deadline()
            .filter(|by| *by <= plane.observed_time());
        let result = f(plane);
        (due.is_some() && due != plane.typed_deadline(), result)
    });
    if expired {
        wake();
    }
    result
}

fn stamped(mut plane: MutexGuard<'_, ControlPlane>) -> MutexGuard<'_, ControlPlane> {
    plane.observe_time(std::time::Instant::now());
    plane
}

fn advance_frames(
    plane: &mut ControlPlane,
    batch: &mut FrameBatch<impl Iterator>,
    mut step: BatchStep,
) -> BatchStep {
    while let BatchStep::Frame(frame) = step {
        let hello = matches!(frame, FrameKind::HelloOk { .. });
        let topology = matches!(
            &frame,
            FrameKind::CommandResult {
                request_id, result: CommandResult::OkWith(CommandValue::State(_)),
            } if plane.expects_topology_reply(*request_id)
        );
        let attach = matches!(frame, FrameKind::AttachReady { .. });
        if hello {
            trace::phase("hello_received");
        }
        if topology {
            trace::phase("topology_received");
        }
        let result = plane.feed(frame);
        if result.is_ok() {
            if hello && plane.server().is_some() {
                trace::phase("hello_accepted");
            }
            if topology && plane.topology().is_some() {
                trace::phase("topology_applied");
            }
            if attach && plane.status() == Status::Attached {
                trace::phase("attach_ready");
            }
        }
        step = plane.complete_frame_feed(batch, result);
    }
    step
}

#[cfg(test)]
mod tests;
