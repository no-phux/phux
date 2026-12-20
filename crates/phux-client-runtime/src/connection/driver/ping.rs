//! Send a liveness probe, and settle it from the inbound traffic that
//! follows it.

use bytes::Bytes;
use phux_protocol::wire::frame::{FrameKind, TYPE_PONG};
use phux_protocol::wire::framing::LENGTH_PREFIX_LEN;
use tokio::time::Instant;

use super::{ConnectionEnd, Pump, lock};
use crate::connection::io::PROBE_NONCE;

impl Pump<'_> {
    /// Write a probe and arm its deadline unless one is already in flight.
    pub(super) async fn start_probe(&mut self) -> Result<(), ConnectionEnd> {
        // Everything queued goes out ahead of the PING, so its PONG proves
        // the typed frames written before it arrived.
        let frames = {
            let mut control = lock(self.shared);
            let frames = control.take_outbound();
            if self.probe_deadline.is_none() {
                control.typed_probe_sent();
            }
            frames
        };
        self.write_all(frames).await?;
        self.io
            .probe()
            .await
            .map_err(|error| self.dropped(&error))?;
        if self.probe_deadline.is_none() {
            self.probe_sent = Instant::now();
            self.probe_deadline = Some(Box::pin(tokio::time::sleep(self.options.probe_timeout)));
        }
        Ok(())
    }

    /// Only the probe's PONG answers it, or an empty frame (a WebSocket
    /// control frame, the lane's pong). Frames the peer sent before the
    /// probe can still land after it on a link that just died, so other
    /// traffic only pushes the deadline out: a live link draining a backlog
    /// ahead of the PONG stays up, and a dead one drops a timeout after its
    /// last stale frame (phux-kjoap).
    pub(super) fn settle_probe(&mut self, frames: &[Bytes]) {
        let answered = frames
            .iter()
            .any(|frame| frame.is_empty() || is_probe_pong(frame));
        if answered {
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

/// Whether `frame` is the probe's `PONG`; only a `PONG`-typed frame is decoded.
fn is_probe_pong(frame: &[u8]) -> bool {
    frame.get(LENGTH_PREFIX_LEN) == Some(&TYPE_PONG)
        && matches!(
            FrameKind::decode(frame),
            Ok((FrameKind::Pong { nonce: PROBE_NONCE }, []))
        )
}
