//! `ATTACH_RESOURCE` session state and generation setup.

use phux_protocol::caps::{BootstrapLimits, ClientCapabilities};
use phux_protocol::wire::frame::FrameKind;
use phux_terminal_api::actor::TerminalHandle;
use tokio::sync::oneshot;
#[cfg(test)]
use tokio_util::sync::CancellationToken;

use crate::resource::ResourceHandle;
use crate::runtime::apps::terminal::attach::{
    MAX_STAGED_BOOTSTRAP_BYTES, MAX_STAGED_BOOTSTRAP_FRAMES, OutputPumpSource, SnapshotOptions,
    TerminalStream, bootstrap_source_ceiling,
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

#[cfg(test)]
#[path = "attach_resource_tests.rs"]
mod tests;
