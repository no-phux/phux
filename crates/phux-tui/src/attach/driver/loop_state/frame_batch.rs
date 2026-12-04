//! Batching server frames and pacing on input: how much of a burst applies
//! before a paint, and which input arms the pacer's reply grace.

use super::{AttachError, Connection, FRAME_COALESCE_CAP, FrameKind};

/// Drain every frame already queued so an output burst applies all its writes
/// and paints once, on the final frame. Stops the moment the socket would block.
pub(in crate::attach::driver) fn drain_frame_batch(
    conn: &mut Connection,
    first: FrameKind,
) -> Result<Vec<FrameKind>, AttachError> {
    let mut batch = vec![first];
    while batch.len() < FRAME_COALESCE_CAP {
        match conn.try_recv() {
            Ok(Some(more)) => batch.push(more),
            // Socket drained, or a clean EOF the next `recv()` will surface
            // as Disconnected.
            Ok(None) | Err(AttachError::Disconnected) => break,
            Err(err) => return Err(err),
        }
    }
    Ok(batch)
}

/// Whether an input event expects output back, and so should arm the pacer's
/// reply grace. Pointer motion does not: under `?1002h` a drag streams motion
/// events fast enough to keep the grace alive and pacing off forever.
pub(in crate::attach::driver) const fn input_expects_a_reply(
    event: &phux_protocol::input::InputEvent,
) -> bool {
    match event {
        phux_protocol::input::InputEvent::Mouse(mouse) => !matches!(
            mouse.action,
            phux_protocol::input::mouse::MouseAction::Motion
        ),
        // Keys, focus, pastes, and any future atom expect a reply.
        _ => true,
    }
}
