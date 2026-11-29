//! `ATTACH_RESOURCE` output pump and bootstrap completion.

use phux_protocol::wire::frame::ErrorCode;
use tracing::debug;

use crate::runtime::apps::terminal::attach::{
    ActorRequestFailure, MAX_STAGED_BOOTSTRAP_BYTES, NativeRequestFailure, OutputPumpStart,
    activate_native_publication, adapt_bootstrap_snapshot, publishes_native_checkpoints,
    request_full_native_checkpoint, synthesized_bootstrap_frames,
};
use crate::runtime::apps::terminal::capture::attach_resource::{
    AttachResourceGeneration, AttachResourceSession, GenerationDelivery,
};
use crate::runtime::commands::AttachResourceFailure;

impl AttachResourceSession<'_> {
    /// Capture, queue the complete bootstrap and transfer the single lifetime
    /// in one continuation. Cancellation while any mailbox is full drops both
    /// the actor registration and the exact tracked generation.
    pub(in crate::runtime) async fn publish_generation(
        &self,
        generation: AttachResourceGeneration,
    ) -> Result<(), AttachResourceFailure> {
        let lease = generation.reservation.lease.clone();
        lease
            .run(self.complete_publication(generation))
            .await
            .unwrap_or_else(|| {
                Err(AttachResourceFailure::internal(
                    "generation superseded during publication",
                ))
            })
    }

    async fn complete_publication(
        &self,
        generation: AttachResourceGeneration,
    ) -> Result<(), AttachResourceFailure> {
        let AttachResourceGeneration {
            reservation,
            delivery,
            registration,
        } = generation;
        let lease = reservation.lease.clone();
        match delivery {
            GenerationDelivery::Tick { bootstrap, live } => {
                self.publish_snapshot(&lease, bootstrap.snapshot, bootstrap.base_seq)
                    .await?;
                if !reservation.published_at(bootstrap.base_seq, || live.send(true).is_ok()) {
                    return Err(AttachResourceFailure::internal(
                        "tick consumer retired before publication",
                    ));
                }
            }
            GenerationDelivery::Raw { gate } => {
                let start = if publishes_native_checkpoints(self.stream_profile) {
                    self.finish_native(&lease).await?
                } else {
                    self.finish_snapshot(&lease).await?
                };
                if !reservation.published_at(start.published_cut, || gate.send(start).is_ok()) {
                    return Err(AttachResourceFailure::internal(
                        "output pump retired before publication",
                    ));
                }
            }
        }
        // No await between opening the gate and handing off lifetime ownership.
        registration.published();
        Ok(())
    }

    /// Capture a native checkpoint bootstrap from the pane actor.
    async fn capture_native_bootstrap(
        &self,
        bootstrap_id: phux_protocol::ids::BootstrapId,
    ) -> Result<phux_terminal_api::actor::NativeBootstrapReply, AttachResourceFailure> {
        use crate::runtime::spawn::terminal::publication::past_invalidation;
        past_invalidation(|| {
            request_full_native_checkpoint(
                &self.terminal,
                self.client_id,
                self.terminal_id,
                self.stream_id,
                bootstrap_id,
                self.bootstrap_limits,
            )
        })
        .await
        .map_err(|failure| match failure {
            NativeRequestFailure::Unsent => {
                AttachResourceFailure::internal("pane actor unavailable for native ATTACH_RESOURCE")
            }
            NativeRequestFailure::Dropped => {
                AttachResourceFailure::internal("pane actor dropped native ATTACH_RESOURCE")
            }
            NativeRequestFailure::Refused(error) => AttachResourceFailure {
                generation: None,
                code: ErrorCode::CodecUnavailable,
                message: format!("native ATTACH_RESOURCE failed: {error}"),
            },
        })
    }

    /// Cross the native fence before handing the cut and receiver to the pump.
    async fn finish_native(
        &self,
        lease: &crate::runtime::apps::StreamLease,
    ) -> Result<OutputPumpStart, AttachResourceFailure> {
        let reply = self.capture_native_bootstrap(lease.bootstrap).await?;
        let cut = reply.base_seq;
        if !lease.queue_frames(self.out_tx, reply.frames).await {
            return Err(AttachResourceFailure::internal(
                "consumer went away during native bootstrap",
            ));
        }
        let capture = reply.capture;
        let publication = activate_native_publication(&self.terminal, capture)
            .await
            .map_err(|_| {
                AttachResourceFailure::internal(
                    "pane actor unavailable at native publication fence",
                )
            })?;
        let mut start = OutputPumpStart::at_cut(cut);
        start.adopt_native_publication(publication);
        Ok(start)
    }

    /// Both synthesized profiles replay bounded history before the current
    /// screen, using the same capability adaptation as session attachments.
    async fn publish_snapshot(
        &self,
        lease: &crate::runtime::apps::StreamLease,
        snapshot: phux_terminal_api::grid::SnapshotBytes,
        cut: u64,
    ) -> Result<(), AttachResourceFailure> {
        let (cols, rows) = (snapshot.cols, snapshot.rows);
        let adapted = adapt_bootstrap_snapshot(
            &self.terminal.presentation,
            snapshot,
            self.client_caps,
            MAX_STAGED_BOOTSTRAP_BYTES,
        )
        .map_err(|()| {
            AttachResourceFailure::internal("resource snapshot exceeds bootstrap budget")
        })?;
        let frames = synthesized_bootstrap_frames(
            self.terminal_id.clone(),
            self.stream_id,
            lease.bootstrap,
            self.stream_profile,
            self.bootstrap_limits,
            cols,
            rows,
            cut,
            adapted.payloads,
        )
        .map_err(|()| {
            AttachResourceFailure::internal("resource bootstrap exceeds negotiated limits")
        })?;
        if !lease.queue_frames(self.out_tx, frames).await {
            return Err(AttachResourceFailure::internal(
                "consumer went away during resource bootstrap",
            ));
        }
        Ok(())
    }

    /// Publish the authoritative snapshot, sent before the pump's first delta
    /// (the gate below releases it) and before the Ok reply.
    async fn finish_snapshot(
        &self,
        lease: &crate::runtime::apps::StreamLease,
    ) -> Result<OutputPumpStart, AttachResourceFailure> {
        let (snap, cut) = self
            .snapshot_options()
            .map_err(|_| AttachResourceFailure::internal("bootstrap chunk bound cannot fit host"))?
            .request(&self.terminal.snapshot)
            .await
            .map_err(|failure| {
                AttachResourceFailure::internal(match failure {
                    ActorRequestFailure::Unsent => "pane actor unavailable for ATTACH_RESOURCE",
                    _ => "pane actor dropped the ATTACH_RESOURCE snapshot",
                })
            })?;
        self.publish_snapshot(lease, snap, cut).await?;
        debug!(client_id = ?self.client_id, terminal_id = ?self.terminal_id, "ATTACH_RESOURCE subscribed");
        Ok(OutputPumpStart::at_cut(cut))
    }
}

#[cfg(test)]
#[path = "attach_capture_tests.rs"]
mod tests;
