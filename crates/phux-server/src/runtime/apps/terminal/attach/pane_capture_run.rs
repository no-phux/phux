//! Per-pane `ATTACH` capture: native bootstrap and snapshot requests.
#![allow(
    clippy::wildcard_imports,
    reason = "the split attach modules share the parent attach namespace"
)]

use super::*;
use phux_terminal_api::actor::TerminalResource as _;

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
        let captured = request_native_checkpoint(terminal, |reply| {
            phux_terminal_api::actor::NativeBootstrapRequest {
                owner: self.client_id.0,
                terminal_id: wire_terminal_id.clone(),
                stream_id: self.stream_id,
                bootstrap_id: self.bootstrap_id,
                limits: self.limits,
                max_bytes: staging.budget.remaining_bytes(),
                max_frames: staging.budget.remaining_frames(),
                reply,
            }
        })
        .await;
        let mut reply = match captured {
            Ok(reply) => reply,
            Err(NativeRequestFailure::Refused(error)) => {
                warn!(?terminal_id, %error, "native checkpoint failed before attach publication");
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
