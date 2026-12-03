//! `ATTACH_RESOURCE` session state, generation setup, output pump and
//! bootstrap completion.

use phux_protocol::caps::{BootstrapLimits, ClientCapabilities};
use phux_protocol::wire::frame::{ErrorCode, FrameKind};
use phux_terminal_api::actor::TerminalHandle;
use tokio::sync::oneshot;
#[cfg(test)]
use tokio_util::sync::CancellationToken;
use tracing::debug;

use crate::resource::ResourceHandle;
use crate::runtime::apps::terminal::attach::{
    ActorRequestFailure, MAX_STAGED_BOOTSTRAP_BYTES, MAX_STAGED_BOOTSTRAP_FRAMES,
    NativeRequestFailure, OutputPumpSource, OutputPumpStart, SnapshotOptions, TerminalStream,
    activate_native_publication, adapt_bootstrap_snapshot, bootstrap_source_ceiling,
    publishes_native_checkpoints, request_full_native_checkpoint, synthesized_bootstrap_frames,
};
use crate::runtime::commands::AttachResourceFailure;
use crate::state::{ClientId, Outbound};

/// One unpublished cut and its lifetime. Only complete publication can hand
/// its interest to the tracked host generation.
pub(in crate::runtime) struct AttachResourceGeneration {
    pub(super) reservation: crate::runtime::apps::StreamReservation,
    pub(super) delivery: GenerationDelivery,
    pub(super) registration: phux_terminal_api::actor::ConsumerRegistrationGuard,
}

pub(super) enum GenerationDelivery {
    Tick {
        bootstrap: phux_terminal_api::actor::StateSyncBootstrap,
        live: tokio::sync::watch::Sender<bool>,
    },
    Raw {
        gate: oneshot::Sender<crate::runtime::apps::terminal::attach::OutputPumpStart>,
    },
}

/// One in-flight `ATTACH_RESOURCE`: the resolved terminal plus the negotiated
/// connection context every stage needs.
pub(in crate::runtime) struct AttachResourceSession<'a> {
    pub(in crate::runtime) out_tx: &'a tokio::sync::mpsc::Sender<Outbound>,
    pub(in crate::runtime) terminal_id: &'a phux_protocol::ids::ResourceId,
    /// The resource's generic channels (output, consumers, control).
    pub(in crate::runtime) handle: ResourceHandle,
    /// The Terminal facet of `handle`, resolved once at entry.
    pub(in crate::runtime) terminal: TerminalHandle,
    pub(in crate::runtime) client_id: ClientId,
    pub(in crate::runtime) stream_id: phux_protocol::ids::StreamId,
    pub(in crate::runtime) client_caps: ClientCapabilities,
    pub(in crate::runtime) stream_profile: phux_protocol::caps::BootstrapStreamProfile,
    pub(in crate::runtime) bootstrap_limits: BootstrapLimits,
}

impl AttachResourceSession<'_> {
    const fn stream(&self) -> TerminalStream<'_> {
        TerminalStream {
            terminal: &self.terminal,
            wire: self.terminal_id,
            out_tx: self.out_tx,
            client: self.client_id,
            stream: self.stream_id,
            caps: self.client_caps,
            profile: self.stream_profile,
            limits: self.bootstrap_limits,
        }
    }

    pub(super) fn snapshot_options(&self) -> Result<SnapshotOptions, std::num::TryFromIntError> {
        Ok(SnapshotOptions {
            scrollback: Some(phux_terminal_api::actor::DEFAULT_REPLAY_SCROLLBACK_LINES),
            image_protocols: self.client_caps.image_protocols,
            max_bytes: bootstrap_source_ceiling(
                &self.terminal.presentation,
                MAX_STAGED_BOOTSTRAP_BYTES,
                self.client_caps,
            ),
            max_frames: MAX_STAGED_BOOTSTRAP_FRAMES,
            chunk_bytes: usize::try_from(self.bootstrap_limits.max_chunk_bytes())?,
        })
    }

    /// Allocate the pump generation for this attach: register the consumer,
    /// tombstone whatever generation it replaces, and start the raw output
    /// pump unless the actor's tick owns emission.
    pub(in crate::runtime) async fn establish_generation(
        &self,
        reservation: crate::runtime::apps::StreamReservation,
    ) -> Result<AttachResourceGeneration, AttachResourceFailure> {
        let lease = reservation.lease.clone();
        lease
            .run(self.establish_reserved(reservation))
            .await
            .unwrap_or_else(|| {
                Err(AttachResourceFailure::internal(
                    "ATTACH_RESOURCE reservation superseded",
                ))
            })
    }

    async fn establish_reserved(
        &self,
        reservation: crate::runtime::apps::StreamReservation,
    ) -> Result<AttachResourceGeneration, AttachResourceFailure> {
        let lease = reservation.lease.clone();
        let bootstrap_id = lease.bootstrap;
        // Subscribe before stopping the old pump so replacement never loses a
        // byte emitted in the handoff window. The new receiver remains gated
        // until this generation reaches READY.
        let output_rx = self.handle.output.subscribe();
        if !reservation.ready().await {
            return Err(AttachResourceFailure::internal(
                "ATTACH_RESOURCE superseded while retiring predecessor",
            ));
        }
        let token = lease.cancellation.clone();
        let (live_gate_tx, live_gate_rx) = tokio::sync::watch::channel(false);

        let stream = self.stream();
        let registration = phux_terminal_api::actor::ConsumerRegistrationGuard::new(&token);
        let outcome = if let Some(wire_id) = stream.wire.local_id()
            && let Ok(snapshot) = self.snapshot_options()
        {
            stream
                .register_consumer(wire_id, bootstrap_id, live_gate_rx, &registration, snapshot)
                .await
                .ok()
        } else {
            None
        };
        if token.is_cancelled() {
            return Err(AttachResourceFailure::internal("ATTACH_RESOURCE cancelled"));
        }
        if stream.wants_state_sync() && outcome.is_none() {
            return Err(AttachResourceFailure::internal(
                "ATTACH_RESOURCE state-sync registration failed",
            ));
        }
        let tick_managed = outcome.as_ref().is_some_and(|outcome| outcome.tick_managed);
        if let Some((prior_bootstrap_id, prior_last_seq)) = &reservation.prior
            && !lease
                .queue(
                    self.out_tx,
                    FrameKind::BootstrapTombstone {
                        terminal_id: self.terminal_id.clone(),
                        stream_id: self.stream_id,
                        bootstrap_id: *prior_bootstrap_id,
                        reason: phux_protocol::wire::frame::TombstoneReason::ExplicitReattach,
                        last_valid_seq: prior_last_seq.load(std::sync::atomic::Ordering::Acquire),
                    },
                )
                .await
        {
            return Err(AttachResourceFailure::internal(
                "consumer went away during ATTACH_RESOURCE replacement",
            ));
        }

        let delivery = if tick_managed {
            let Some(bootstrap) = outcome.and_then(|outcome| outcome.state_sync_bootstrap) else {
                return Err(AttachResourceFailure::internal(
                    "tick consumer omitted its atomic bootstrap",
                ));
            };
            GenerationDelivery::Tick {
                bootstrap,
                live: live_gate_tx,
            }
        } else {
            let Some(gate) = stream.park(&lease, OutputPumpSource::ResourceAttach, output_rx, None)
            else {
                return Err(AttachResourceFailure::internal(
                    "ATTACH_RESOURCE superseded before pump handoff",
                ));
            };
            GenerationDelivery::Raw { gate }
        };
        Ok(AttachResourceGeneration {
            reservation,
            delivery,
            registration,
        })
    }
}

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
mod capture_tests;
#[cfg(test)]
#[path = "attach_resource_tests.rs"]
mod tests;
