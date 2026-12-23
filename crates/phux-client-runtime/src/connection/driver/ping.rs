//! Send a liveness probe, and settle it from the inbound traffic that
//! follows it.

use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use phux_protocol::wire::frame::FrameKind;
use tokio::time::Instant;

use super::super::{Shared, lock};
use super::{ConnectionEnd, Pump};
use crate::connection::io::is_pong;
use crate::control::encode;

impl Pump<'_> {
    /// Write a probe and arm its deadline unless one is already in flight.
    pub(super) async fn start_probe(&mut self) -> Result<(), ConnectionEnd> {
        // Everything queued goes out ahead of the PING, so its PONG proves
        // the typed frames written before it arrived.
        let fresh = self.probe_deadline.is_none();
        let mut frames = super::frames::with_input(self.shared, self.wake.as_ref(), |control| {
            let frames = control.take_outbound();
            if fresh {
                // Nudges during this probe share its original input boundary.
                self.probe_nonce = self.probe_nonce.wrapping_add(1);
                control.typed_probe_sent();
            }
            frames
        });
        frames.push(encode(&FrameKind::Ping {
            nonce: self.probe_nonce,
        }));
        self.write_attached(frames).await?;
        // A PONG for a repeated nudge can arrive while the earlier bytes
        // drain. Only a new nonce needs a deadline after the write.
        if fresh {
            self.probe_sent = Instant::now();
            self.probe_deadline = Some(Box::pin(tokio::time::sleep(self.options.probe_timeout)));
        }
        Ok(())
    }

    /// Only the matching protocol PONG confirms ordered input. WebSocket
    /// controls show activity alone. Frames the peer sent before the
    /// probe can still land after it on a link that just died, so other
    /// traffic only pushes the deadline out: a live link draining a backlog
    /// ahead of the PONG stays up, and a dead one drops a timeout after its
    /// last stale frame (phux-kjoap).
    pub(super) fn settle_probe(&mut self, frames: &[Bytes]) {
        settle_probe_frames(
            frames,
            self.probe_nonce,
            &mut self.probe_deadline,
            self.options.probe_timeout,
            self.probe_sent,
            self.io.round_trip(),
            self.shared,
        );
    }
}

/// Settle a probe from one inbound batch, including during a duplex write.
pub(super) fn settle_probe_frames(
    frames: &[Bytes],
    probe_nonce: u64,
    probe_deadline: &mut Option<Pin<Box<tokio::time::Sleep>>>,
    probe_timeout: Duration,
    probe_sent: Instant,
    round_trip: Option<Duration>,
    shared: &Shared,
) {
    if frames.iter().any(|frame| is_pong(frame, probe_nonce)) {
        if probe_deadline.take().is_none() {
            return;
        }
        let measured = round_trip.unwrap_or_else(|| probe_sent.elapsed());
        let mut control = lock(shared);
        control.note_round_trip(measured);
        control.typed_probe_answered();
    } else if let Some(deadline) = probe_deadline.as_mut() {
        deadline.as_mut().reset(Instant::now() + probe_timeout);
    }
}
