//! Screen mode (`HELLO.LAG_SCREENS`). While a client lags behind a flood, its
//! native stream becomes a state-sync generation: the pane's actor sends it row
//! diffs paced by its acks, and this pump forwards no raw output. Once the pane
//! is quiet, a native generation replaces it.

use super::*;
use phux_terminal_api::actor::{
    ConsumerAttachError, ConsumerAttachOutcome, ConsumerRegistrationGuard,
};

impl OutputPumpContext {
    /// Whether a flood or a lag may switch this stream to row diffs.
    pub(super) const fn takes_screens(&self, generation: &PumpGeneration) -> bool {
        self.client_caps.lag_screens
            && publishes_native_checkpoints(self.profile)
            && self.cancel.is_some()
            && self.wire_terminal_id.local_id().is_some()
            && !generation.is_fenced()
    }

    /// Register this client's consumer again, as row diffs or as raw output,
    /// replacing its current registration on the pane's actor.
    async fn reregister(
        &self,
        bootstrap_id: BootstrapId,
        state_sync: bool,
        live_gate: tokio::sync::watch::Receiver<bool>,
    ) -> Result<ConsumerAttachOutcome, ActorRequestFailure<ConsumerAttachError>> {
        // `takes_screens` admitted only a stream with both.
        let (Some(lifetime), Some(wire_terminal_id)) =
            (&self.cancel, self.wire_terminal_id.local_id())
        else {
            return Err(ActorRequestFailure::Unsent);
        };
        let guard = ConsumerRegistrationGuard::new(lifetime);
        let outcome = request_actor(&self.terminal.consumer_attach, |reply| {
            ConsumerAttachRequest {
                client_id: crate::runtime::wire_client(self.client_id),
                outbound: self.out_tx.clone(),
                wire_terminal_id,
                stream_id: self.stream_id,
                bootstrap_id,
                cancellation: guard.cancellation(),
                wants_state_sync: state_sync,
                // The live screen only: history waits for the native return.
                state_sync_scrollback: None,
                image_protocols: phux_protocol::caps::ImageProtocolSet::new(),
                bootstrap_max_bytes: bootstrap_source_ceiling(
                    &self.terminal.presentation,
                    MAX_STAGED_BOOTSTRAP_BYTES,
                    self.client_caps,
                ),
                bootstrap_max_frames: MAX_STAGED_BOOTSTRAP_FRAMES - 1,
                bootstrap_chunk_bytes: self.limits.max_chunk_bytes() as usize,
                loss_tolerant: false,
                live_gate,
                reply,
            }
        })
        .await?;
        guard.published();
        Ok(outcome)
    }

    /// Retire the native generation and publish a state-sync one in its
    /// place. `false` when the actor refused: the caller recuts natively.
    pub(super) async fn enter_screens(
        &self,
        generation: &mut PumpGeneration,
    ) -> Result<bool, PumpFault> {
        if generation.is_active() {
            let tombstone =
                self.tombstone_frame(generation, crate::resource::ResyncReason::OutboundGap);
            self.out_tx
                .send(Outbound::Frame(tombstone))
                .await
                .map_err(|_| PumpFault::TombstoneNotQueued)?;
            generation.retire();
        }
        let bootstrap_id = next_bootstrap_id(generation.bootstrap_id());
        // Diffs wait until the bootstrap below is queued ahead of them.
        let (gate, live_gate) = tokio::sync::watch::channel(false);
        let bootstrap = match self.reregister(bootstrap_id, true, live_gate).await {
            Ok(outcome) => outcome.state_sync_bootstrap,
            Err(failure) if failure.actor_gone() => return Err(PumpFault::PaneGone),
            Err(_) => None,
        };
        let Some(bootstrap) = bootstrap else {
            debug!(terminal_id = ?self.wire_terminal_id, "screen mode refused; recutting natively");
            return Ok(false);
        };
        let snapshot = bootstrap.snapshot;
        let payload = downsample_for_caps(
            &self.terminal.presentation,
            &snapshot.bytes.into(),
            self.client_caps,
        );
        let frames = synthesized_bootstrap_frames(
            self.wire_terminal_id.clone(),
            self.stream_id,
            bootstrap_id,
            BootstrapStreamProfile::SynthesizedVtStateSync,
            self.limits,
            snapshot.cols,
            snapshot.rows,
            bootstrap.base_seq,
            [payload],
        )
        .map_err(|()| PumpFault::GenerationLost)?;
        for frame in frames {
            self.out_tx
                .send(Outbound::Frame(frame))
                .await
                .map_err(|_| PumpFault::OutboundClosed)?;
        }
        gate.send_replace(true);
        generation.set_bootstrap_id(bootstrap_id);
        generation.enter_screens();
        crate::perf::PUMP_SCREENS.incr();
        debug!(terminal_id = ?self.wire_terminal_id, ?bootstrap_id, "screen mode on");
        Ok(true)
    }

    /// Stop the actor's diffs and retire the state-sync generation. The
    /// caller publishes the native replacement.
    pub(super) async fn retire_screens(
        &self,
        generation: &mut PumpGeneration,
    ) -> Result<(), PumpFault> {
        // The native capture that follows takes this same next id.
        let bootstrap_id = next_bootstrap_id(generation.bootstrap_id());
        let (_gate, live_gate) = tokio::sync::watch::channel(true);
        let outcome = self
            .reregister(bootstrap_id, false, live_gate)
            .await
            .map_err(|failure| {
                if failure.actor_gone() {
                    PumpFault::PaneGone
                } else {
                    PumpFault::GenerationLost
                }
            })?;
        // Every diff the actor sent is queued ahead of this tombstone.
        let last_valid_seq = outcome
            .replaced_last_seq
            .unwrap_or_else(|| generation.last_forwarded_seq());
        self.out_tx
            .send(Outbound::Frame(FrameKind::BootstrapTombstone {
                terminal_id: self.wire_terminal_id.clone(),
                stream_id: self.stream_id,
                bootstrap_id: generation.bootstrap_id(),
                reason: tombstone_reason_for(crate::resource::ResyncReason::OutboundGap),
                last_valid_seq,
            }))
            .await
            .map_err(|_| PumpFault::TombstoneNotQueued)?;
        generation.leave_screens();
        debug!(terminal_id = ?self.wire_terminal_id, last_valid_seq, "screen mode off");
        Ok(())
    }

    /// The pane went quiet, resized, or the stream is ending: retire the
    /// state-sync generation and publish a native one.
    pub(super) async fn leave_screens(
        &self,
        generation: &mut PumpGeneration,
        output_rx: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
    ) -> ControlFlow<Option<PumpFault>> {
        if let Err(fault) = self.retire_screens(generation).await {
            return ControlFlow::Break(Some(fault));
        }
        let prior_bootstrap_id = generation.bootstrap_id();
        match self
            .republish_native_generation(
                generation,
                output_rx,
                prior_bootstrap_id,
                crate::resource::ResyncReason::OutboundGap,
            )
            .await
        {
            Ok(true) => ControlFlow::Continue(()),
            Ok(false) => self.await_superseded_resync(generation).await,
            Err(fault) => ControlFlow::Break(Some(fault)),
        }
    }
}
