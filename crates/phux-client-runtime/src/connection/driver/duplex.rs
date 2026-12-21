//! Bounded inbound progress while an attached stream write is pending.

use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use tokio::time::Instant;

use super::super::io::LinkError;
use super::super::{Shared, Wake, lock};
use super::{ConnectionEnd, Pump, QUIET_PROBE, control_error, frames, link_end, ping};
use crate::control::ControlError;

/// Most extra inbound batches processed while one stream write is pending.
pub(super) const MAX_EXTRA_INBOUND_BATCHES: usize = 8;
/// Most reply bytes queued by those extra batches before reads pause.
pub(super) const MAX_EXTRA_RESPONSE_BYTES: usize = 64 * 1024;

struct Progress<'a> {
    name: &'a str,
    shared: &'a Shared,
    wake: &'a Wake,
    probe_nonce: u64,
    probe_sent: Instant,
    probe_timeout: Duration,
    round_trip: Option<Duration>,
    probe_deadline: &'a mut Option<Pin<Box<tokio::time::Sleep>>>,
    quiet_probe_at: &'a mut Instant,
    queued_bytes: usize,
}

impl Progress<'_> {
    fn accept(
        &mut self,
        inbound: Result<Option<Vec<Bytes>>, LinkError>,
    ) -> Result<(), ConnectionEnd> {
        *self.quiet_probe_at = Instant::now() + QUIET_PROBE;
        let mut batch = inbound
            .map_err(|error| link_end(self.name, &error))?
            .ok_or_else(|| {
                ConnectionEnd::Dropped(Some(format!("{} closed the connection", self.name)))
            })?;
        ping::settle_probe_frames(
            &batch,
            self.probe_nonce,
            self.probe_deadline,
            self.probe_timeout,
            self.probe_sent,
            self.round_trip,
            self.shared,
        );
        batch.retain(|frame| !frame.is_empty());
        if batch.is_empty() {
            return Ok(());
        }
        // The lock is released across engine round trips, as on the main path.
        let fed = frames::feed_shared_unlocked(self.shared, batch);
        self.queued_bytes = lock(self.shared).outbound_bytes();
        (self.wake)();
        fed.or_else(|error| match error {
            ControlError::InvalidState(_) => Ok(()),
            error => Err(error),
        })
        .map_err(control_error)
    }
}

impl Pump<'_> {
    /// Write attached frames; a byte stream keeps feeding bounded inbound
    /// batches while its whole batch write is pinned. Probe, HELLO, and
    /// WebSocket writes stay on the blocking path.
    pub(super) async fn write_attached(
        &mut self,
        frames: Vec<Vec<u8>>,
    ) -> Result<(), ConnectionEnd> {
        if frames.is_empty() {
            return Ok(());
        }
        let round_trip = self.io.round_trip();
        let Some((mut reader, mut writer)) = self.io.stream_halves() else {
            return self.write_all(frames).await;
        };
        let mut progress = Progress {
            name: self.name,
            shared: self.shared,
            wake: self.wake,
            probe_nonce: self.probe_nonce,
            probe_sent: self.probe_sent,
            probe_timeout: self.options.probe_timeout,
            round_trip,
            probe_deadline: &mut self.probe_deadline,
            quiet_probe_at: &mut self.quiet_probe_at,
            queued_bytes: 0,
        };
        let mut extra_batches = 0usize;
        let writing = writer.write_batch(&frames);
        tokio::pin!(writing);
        loop {
            let can_read = extra_batches < MAX_EXTRA_INBOUND_BATCHES
                && progress.queued_bytes < MAX_EXTRA_RESPONSE_BYTES;
            tokio::select! {
                // In the common case the write completes immediately. Only
                // read ahead when it actually yields to backpressure.
                biased;
                result = &mut writing => {
                    result.map_err(|error| link_end(progress.name, &error))?;
                    break;
                }
                inbound = reader.read_frames(), if can_read => {
                    extra_batches += 1;
                    progress.accept(inbound)?;
                }
            }
        }
        if progress.queued_bytes != 0 {
            self.signals.outbound.notify_one();
        }
        Ok(())
    }
}
