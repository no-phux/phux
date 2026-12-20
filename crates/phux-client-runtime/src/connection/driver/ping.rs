//! Send a liveness probe, and settle it from the inbound traffic that
//! follows it.

use bytes::Bytes;
use phux_protocol::wire::frame::FrameKind;
use tokio::time::Instant;

use super::{ConnectionEnd, Pump, lock};
use crate::connection::io::is_pong;
use crate::control::encode;

impl Pump<'_> {
    /// Write a probe and arm its deadline unless one is already in flight.
    pub(super) async fn start_probe(&mut self) -> Result<(), ConnectionEnd> {
        // Everything queued goes out ahead of the PING, so its PONG proves
        // the typed frames written before it arrived.
        let mut frames = super::frames::with_input(self.shared, self.wake.as_ref(), |control| {
            let frames = control.take_outbound();
            if self.probe_deadline.is_none() {
                // Nudges during this probe share its original input boundary.
                self.probe_nonce = self.probe_nonce.wrapping_add(1);
                control.typed_probe_sent();
            }
            frames
        });
        frames.push(encode(&FrameKind::Ping {
            nonce: self.probe_nonce,
        }));
        self.write_all(frames).await?;
        if self.probe_deadline.is_none() {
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
        if frames.iter().any(|frame| is_pong(frame, self.probe_nonce)) {
            self.answer_probe();
        } else if let Some(deadline) = self.probe_deadline.as_mut() {
            deadline
                .as_mut()
                .reset(Instant::now() + self.options.probe_timeout);
        }
    }

    /// Clear the probe's deadline and publish the round trip, QUIC's own
    /// estimate or else the time since the probe went out.
    fn answer_probe(&mut self) {
        if self.probe_deadline.take().is_none() {
            return;
        }
        let measured = self
            .io
            .round_trip()
            .unwrap_or_else(|| self.probe_sent.elapsed());
        let mut control = lock(self.shared);
        control.note_round_trip(measured);
        control.typed_probe_answered();
    }
}
