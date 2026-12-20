//! Per-pane `ATTACH` capture: consumer registration, staging, and the native
//! bootstrap and snapshot requests.

use super::*;
use phux_terminal_api::actor::{
    ConsumerAttachOutcome, ConsumerRegistrationGuard, TerminalResource as _,
};

/// The negotiated shape shared by every pane capture in one ATTACH.
pub(super) struct PaneCaptureContext<'a> {
    pub(in crate::runtime) lease: &'a crate::runtime::apps::StreamLease,
    pub(in crate::runtime) out_tx: &'a tokio::sync::mpsc::Sender<Outbound>,
    /// Released once the aggregate publication is on the wire.
    pub(super) live_gate_rx: tokio::sync::watch::Receiver<bool>,
    pub(in crate::runtime) client_id: ClientId,
    pub(in crate::runtime) client_caps: ClientCapabilities,
    pub(super) stream_id: StreamId,
    pub(super) bootstrap_id: BootstrapId,
    pub(in crate::runtime) profile: BootstrapStreamProfile,
    pub(in crate::runtime) limits: BootstrapLimits,
    /// The ATTACH's scrollback request, capped in lines.
    pub(super) scrollback: Option<u32>,
    pub(super) chunk_bytes: usize,
}

impl PaneCaptureContext<'_> {
    /// Register the per-consumer state-sync entry (ADR-0018) before the
    /// snapshot, so its cache is primed against the same state. When the
    /// actor tick-manages the consumer, its tick is the sole emitter and the
    /// broadcast pump must be suppressed (two `seq` streams on one mailbox
    /// leave a gap). Raw clients can still bootstrap without a registration.
    pub(super) async fn register_consumer(
        &self,
        stream: &TerminalStream<'_>,
        staging: &mut AttachStaging,
        terminal_id: ResourceId,
        snapshot: SnapshotOptions,
    ) -> Result<Option<ConsumerAttachOutcome>, CaptureFailure> {
        let Some(wire_id) = stream.wire.local_id() else {
            return registration_failed(stream, terminal_id, false);
        };
        let guard = ConsumerRegistrationGuard::new(&self.lease.cancellation);
        let outcome = match stream
            .register_consumer(
                wire_id,
                self.bootstrap_id,
                self.live_gate_rx.clone(),
                &guard,
                snapshot,
            )
            .await
        {
            Ok(outcome) => {
                trace!(
                    ?terminal_id,
                    tick_managed = outcome.tick_managed,
                    "per-consumer state-sync entry registered",
                );
                Some(outcome)
            }
            Err(failure) => {
                match &failure {
                    ActorRequestFailure::Refused(err) => warn!(
                        ?terminal_id,
                        error = %err,
                        "per-consumer state-sync register failed; broadcast path still serves this pane",
                    ),
                    ActorRequestFailure::Unsent => warn!(
                        ?terminal_id,
                        "per-consumer state-sync register: actor mailbox closed"
                    ),
                    ActorRequestFailure::Dropped => warn!(
                        ?terminal_id,
                        "per-consumer state-sync register: actor dropped reply",
                    ),
                }
                registration_failed(stream, terminal_id, failure.actor_gone())?
            }
        };
        staging
            .publication
            .registrations
            .try_reserve(1)
            .map_err(|_| "host allocation failed".to_owned())?;
        staging.publication.registrations.push(guard);
        Ok(outcome)
    }

    /// Stage this pane's output pump behind its publication gate. It
    /// subscribes before the snapshot is requested, so nothing is missed, and
    /// forwards nothing until the bootstrap is queued. A fatal fault releases
    /// only this client's consumer state: the pane is shared.
    pub(super) fn spawn_pane_pump(
        &self,
        staging: &mut AttachStaging,
        terminal_id: ResourceId,
        handle: &ResourceHandle,
        stream: TerminalStream<'_>,
    ) -> Result<(), CaptureFailure> {
        let terminal = stream.terminal;
        let Some(gate) = stream.park(
            self.lease,
            OutputPumpSource::SessionAttach,
            handle.output.subscribe(),
            Some(&mut staging.publication.pumps),
        ) else {
            return Err(CaptureFailure::Failed(
                "aggregate stream reservation superseded".to_owned(),
            ));
        };
        staging.publication.gates.push(SnapshotGate {
            terminal_id,
            terminal: terminal.clone(),
            gate,
            cut: None,
            native_capture: None,
        });
        Ok(())
    }

    /// Adapt one pane's synthesized snapshot to the client's capabilities,
    /// frame it, and charge the retained result to the aggregate budget.
    ///
    /// `label` names the capture in the rollback reason the client is told.
    pub(super) fn stage_synthesized_frames(
        &self,
        presentation: &phux_terminal_api::Presentation,
        staging: &mut AttachStaging,
        wire_terminal_id: phux_protocol::ids::ResourceId,
        snapshot: phux_terminal_api::grid::SnapshotBytes,
        base_seq: u64,
        label: &str,
    ) -> Result<(), String> {
        let cols = snapshot.cols;
        let rows = snapshot.rows;
        let Ok(adapted) = adapt_bootstrap_snapshot(
            presentation,
            snapshot,
            self.client_caps,
            staging.budget.remaining_bytes(),
        ) else {
            return Err(format!("{label} adaptation exceeded source budget"));
        };
        debug_assert!(adapted.peak_bytes <= staging.budget.remaining_bytes());
        let Ok(mut frames) = synthesized_bootstrap_frames(
            wire_terminal_id,
            self.stream_id,
            self.bootstrap_id,
            self.profile,
            self.limits,
            cols,
            rows,
            base_seq,
            adapted.payloads,
        ) else {
            return Err(format!("{label} exceeded negotiated bounds"));
        };
        let AttachStaging {
            budget,
            frames: staged,
            ..
        } = staging;
        if budget
            .append_accounted(staged, &mut frames, adapted.retained_bytes)
            .is_err()
        {
            return Err("aggregate bootstrap staging budget exceeded".to_owned());
        }
        Ok(())
    }
}

fn registration_failed(
    stream: &TerminalStream<'_>,
    terminal_id: ResourceId,
    actor_gone: bool,
) -> Result<Option<ConsumerAttachOutcome>, CaptureFailure> {
    if !stream.wants_state_sync() {
        return Ok(None);
    }
    warn!(
        ?terminal_id,
        "state-sync registration failed before aggregate attach publication"
    );
    let reason = "state-sync consumer registration failed".to_owned();
    Err(if actor_gone {
        CaptureFailure::Closed(reason)
    } else {
        CaptureFailure::Failed(reason)
    })
}

impl PaneCaptureContext<'_> {
    /// Capture one pane's native checkpoint against the remaining aggregate
    /// budget and record the cut its pump must resume from.
    async fn stage_native_bootstrap(
        &self,
        staging: &mut AttachStaging,
        terminal_id: ResourceId,
        wire_terminal_id: &phux_protocol::ids::ResourceId,
        terminal: &phux_terminal_api::actor::TerminalHandle,
    ) -> Result<(), CaptureFailure> {
        let max_bytes = staging.budget.remaining_bytes();
        let max_frames = staging.budget.remaining_frames();
        let captured = crate::runtime::spawn::terminal::publication::past_invalidation(|| {
            request_native_checkpoint(terminal, |reply| {
                phux_terminal_api::actor::NativeBootstrapRequest {
                    owner: self.client_id.0,
                    terminal_id: wire_terminal_id.clone(),
                    stream_id: self.stream_id,
                    bootstrap_id: self.bootstrap_id,
                    limits: self.limits,
                    max_bytes,
                    max_frames,
                    reply,
                }
            })
        })
        .await;
        let mut reply = match captured {
            Ok(reply) => reply,
            Err(NativeRequestFailure::Refused(error)) => {
                warn!(resource = %wire_terminal_id, ?terminal_id, %error, "native checkpoint failed before attach publication");
                return Err(CaptureFailure::Failed(
                    "native checkpoint capture failed".to_owned(),
                ));
            }
            Err(NativeRequestFailure::Unsent) => {
                warn!(?terminal_id, "pane actor dropped before native bootstrap");
                return Err(CaptureFailure::Closed(
                    "pane actor dropped native bootstrap request".to_owned(),
                ));
            }
            Err(NativeRequestFailure::Dropped) => {
                warn!(?terminal_id, "pane actor dropped native checkpoint reply");
                return Err(CaptureFailure::Closed(
                    "pane actor dropped native checkpoint reply".to_owned(),
                ));
            }
        };
        let cut = reply.base_seq;
        let capture = reply.capture;
        let AttachStaging {
            budget,
            frames,
            publication,
            ..
        } = staging;
        if budget
            .append_accounted(frames, &mut reply.frames, reply.retained_bytes)
            .is_err()
        {
            return Err(CaptureFailure::Failed(
                "aggregate bootstrap staging budget exceeded".to_owned(),
            ));
        }
        if let Some(gate) = publication
            .gates
            .iter_mut()
            .find(|gate| gate.terminal_id == terminal_id)
        {
            gate.cut = Some(cut);
            gate.native_capture = Some(capture);
        }
        Ok(())
    }

    /// Ask one pane's actor for a bounded synthesized snapshot and the actor
    /// cut it was taken at.
    async fn request_pane_snapshot(
        terminal: &phux_terminal_api::actor::TerminalHandle,
        terminal_id: ResourceId,
        snapshot: SnapshotOptions,
    ) -> Result<(phux_terminal_api::grid::SnapshotBytes, u64), CaptureFailure> {
        match snapshot.request(&terminal.snapshot).await {
            Ok(reply) => Ok(reply),
            Err(ActorRequestFailure::Unsent) => {
                warn!(
                    ?terminal_id,
                    "pane actor dropped before synthesized bootstrap"
                );
                Err(CaptureFailure::Closed(
                    "pane actor dropped synthesized bootstrap request".to_owned(),
                ))
            }
            Err(ActorRequestFailure::Refused(error)) => {
                warn!(?terminal_id, %error, "bounded snapshot synthesis failed");
                Err(CaptureFailure::Failed(
                    "synthesized bootstrap source limit exceeded".to_owned(),
                ))
            }
            Err(ActorRequestFailure::Dropped) => {
                warn!(
                    ?terminal_id,
                    "pane actor dropped synthesized snapshot reply"
                );
                Err(CaptureFailure::Closed(
                    "pane actor dropped synthesized snapshot reply".to_owned(),
                ))
            }
        }
    }

    /// Capture one pane's bounded bootstrap, staging its pump and charging its
    /// retained result to the aggregate budget before the next actor is asked
    /// for its own source.
    pub(super) async fn capture_pane(
        &self,
        staging: &mut AttachStaging,
        pane: AttachSnapshotPane,
    ) -> Result<(), CaptureFailure> {
        let terminal_id = pane.terminal_id;
        let handle = pane.handle;
        let terminal = handle
            .terminal()
            .map_err(|error| error.to_string())?
            .clone();
        let wire_terminal_id = pane.wire_terminal_id;
        let stream = TerminalStream {
            terminal: &terminal,
            wire: &wire_terminal_id,
            out_tx: self.out_tx,
            client: self.client_id,
            stream: self.stream_id,
            caps: self.client_caps,
            profile: self.profile,
            limits: self.limits,
        };
        let snapshot = SnapshotOptions {
            scrollback: self.scrollback,
            image_protocols: self.client_caps.image_protocols,
            max_bytes: bootstrap_source_ceiling(
                &terminal.presentation,
                staging.budget.remaining_bytes(),
                self.client_caps,
            ),
            max_frames: staging.budget.remaining_frames(),
            chunk_bytes: self.chunk_bytes,
        };
        let registration = self
            .register_consumer(&stream, staging, terminal_id, snapshot)
            .await?;
        // A tick-managed consumer's deltas come from the actor, in its own
        // sequence space: a broadcast pump beside it would double-emit.
        if !registration
            .as_ref()
            .is_some_and(|outcome| outcome.tick_managed)
        {
            self.spawn_pane_pump(staging, terminal_id, &handle, stream)?;
        }
        if let Some(state_sync) = registration.and_then(|outcome| outcome.state_sync_bootstrap) {
            return Ok(self.stage_synthesized_frames(
                &terminal.presentation,
                staging,
                wire_terminal_id,
                state_sync.snapshot,
                state_sync.base_seq,
                "state-sync bootstrap",
            )?);
        }
        if publishes_native_checkpoints(self.profile) {
            return self
                .stage_native_bootstrap(staging, terminal_id, &wire_terminal_id, &terminal)
                .await;
        }
        let (snapshot, cut) = Self::request_pane_snapshot(&terminal, terminal_id, snapshot).await?;
        self.stage_synthesized_frames(
            &terminal.presentation,
            staging,
            wire_terminal_id,
            snapshot,
            cut,
            "synthesized bootstrap",
        )?;
        if let Some(gate) = staging
            .publication
            .gates
            .iter_mut()
            .find(|gate| gate.terminal_id == terminal_id)
        {
            gate.cut = Some(cut);
        }
        Ok(())
    }
}
