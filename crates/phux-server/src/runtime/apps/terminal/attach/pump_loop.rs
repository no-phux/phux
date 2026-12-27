//! The output pump loop and its fault handling.

use super::*;

/// Where a raw subscription comes from. Only a spawner owns its pane;
/// either attach path can retire just its own subscription.
#[derive(Clone, Copy)]
pub(crate) enum OutputPumpSource {
    SessionAttach,
    ResourceAttach,
    Spawn,
}

/// The pane and the negotiated stream shared by the three raw pump entry points.
pub(crate) struct TerminalStream<'a> {
    pub(crate) terminal: &'a phux_terminal_api::actor::TerminalHandle,
    pub(crate) wire: &'a phux_protocol::ids::ResourceId,
    pub(crate) out_tx: &'a tokio::sync::mpsc::Sender<Outbound>,
    pub(crate) client: ClientId,
    pub(crate) stream: StreamId,
    pub(crate) caps: ClientCapabilities,
    pub(crate) profile: BootstrapStreamProfile,
    pub(crate) limits: BootstrapLimits,
}

impl TerminalStream<'_> {
    pub(crate) const fn wants_state_sync(&self) -> bool {
        matches!(
            self.caps.output_mode,
            phux_protocol::caps::OutputMode::StateSync
        )
    }

    /// Register exact actor interest before capturing or publishing a stream.
    pub(crate) async fn register_consumer(
        &self,
        wire_terminal_id: u32,
        bootstrap_id: BootstrapId,
        live_gate: tokio::sync::watch::Receiver<bool>,
        registration: &phux_terminal_api::actor::ConsumerRegistrationGuard,
        snapshot: SnapshotOptions,
    ) -> Result<
        phux_terminal_api::actor::ConsumerAttachOutcome,
        ActorRequestFailure<phux_terminal_api::actor::ConsumerAttachError>,
    > {
        request_actor(&self.terminal.consumer_attach, |reply| {
            ConsumerAttachRequest {
                client_id: crate::runtime::wire_client(self.client),
                outbound: self.out_tx.clone(),
                wire_terminal_id,
                stream_id: self.stream,
                bootstrap_id,
                cancellation: registration.cancellation(),
                wants_state_sync: self.wants_state_sync(),
                state_sync_scrollback: snapshot.scrollback,
                image_protocols: snapshot.image_protocols,
                bootstrap_max_bytes: snapshot.max_bytes,
                bootstrap_max_frames: snapshot.max_frames,
                bootstrap_chunk_bytes: snapshot.chunk_bytes,
                live_gate,
                // Both attach paths use a reliable, ordered transport.
                loss_tolerant: false,
                reply,
            }
        })
        .await
    }

    /// Start behind a one-shot publication gate. The caller subscribes
    /// before its capture or predecessor fence, whichever comes first.
    pub(crate) fn park(
        self,
        lease: &crate::runtime::apps::StreamLease,
        source: OutputPumpSource,
        live: tokio::sync::broadcast::Receiver<ResourceOutput>,
        tasks: Option<&mut JoinSet<()>>,
    ) -> Option<oneshot::Sender<OutputPumpStart>> {
        let resource_attach = matches!(source, OutputPumpSource::ResourceAttach);
        let ctx = OutputPumpContext {
            out_tx: self.out_tx.clone(),
            resize: self.terminal.resize.clone(),
            wire_terminal_id: self.wire.clone(),
            stream_id: self.stream,
            initial_bootstrap_id: lease.bootstrap,
            client_id: self.client,
            client_caps: self.caps,
            profile: self.profile,
            limits: self.limits,
            lag_label: match source {
                OutputPumpSource::SessionAttach => "ResourceOutput pump",
                OutputPumpSource::ResourceAttach => "ATTACH_RESOURCE output pump",
                OutputPumpSource::Spawn => "SPAWN_RESOURCE output pump",
            },
            stale_skip: !resource_attach,
            cancel: Some(lease.cancellation.clone()),
            drain: Some(CancellationToken::new()),
            snapshot: Some(self.terminal.snapshot.clone()),
            last_seq: Some(std::sync::Arc::clone(&lease.last_seq)),
            terminal: self.terminal.clone(),
        };
        let owner = lease.clone();
        let (gate, published) = oneshot::channel();
        lease
            .spawn(tasks, ctx.drain.clone(), async move {
                let fault = if resource_attach {
                    // An explicit attach gives cancellation priority at the
                    // publication handoff itself as well as at task entry.
                    let Some(Ok(start)) = owner.run(published).await else {
                        return;
                    };
                    run_started_output_pump(&ctx, start, live).await
                } else {
                    run_output_pump(&ctx, published, live).await
                };
                if let Some(fault) = fault {
                    match source {
                        OutputPumpSource::Spawn => owner.retire_spawn_fault(fault),
                        _ => owner.retire_terminal_fault(fault),
                    }
                }
            })
            .then_some(gate)
    }
}

/// Why a pump gave up on its generation and asked for a resync.
#[derive(Debug, Clone, Copy)]
pub(super) enum GapCause {
    /// The pane's broadcast overwrote this many chunks under the pump.
    Dropped(u64),
    /// The chunk in hand was read from the pane this long ago, past
    /// [`pump::STALE_OUTPUT_BUDGET`].
    Stale(std::time::Duration),
    /// The consumer mailbox was full.
    Backpressure,
}

impl std::fmt::Display for GapCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dropped(n) => write!(f, "broadcast dropped {n} chunks"),
            Self::Stale(age) => write!(f, "chunk {}ms old", age.as_millis()),
            Self::Backpressure => write!(f, "consumer mailbox full"),
        }
    }
}

/// A final drain wins over ready broadcast traffic and expired gap retries.
pub(super) async fn next_wait(
    ctx: &OutputPumpContext,
    generation: &PumpGeneration,
    output_rx: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
    draining: bool,
) -> Option<pump::PumpWait> {
    async fn cancelled(token: Option<&CancellationToken>) {
        match token {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    }
    tokio::select! {
        biased;
        () = cancelled(ctx.drain.as_ref()), if !draining => Some(pump::PumpWait::FinalDrain),
        wait = pump::next_event(generation, output_rx) => Some(wait),
        () = cancelled(ctx.cancel.as_ref()) => None,
    }
}

/// Drive one client's output subscription for a pane: park on the publication
/// gate, then run [`run_started_output_pump`]. Returns the fault that ended
/// it, `None` if orderly.
pub(crate) async fn run_output_pump(
    ctx: &OutputPumpContext,
    gate_rx: oneshot::Receiver<OutputPumpStart>,
    output_rx: tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Option<PumpFault> {
    let start = gate_rx.await.ok()?;
    run_started_output_pump(ctx, start, output_rx).await
}

/// Replay the backlog behind the published cut, then forward live output,
/// ordered control, and generation replacements until the pane or the client
/// goes away.
pub(crate) async fn run_started_output_pump(
    ctx: &OutputPumpContext,
    start: OutputPumpStart,
    mut output_rx: tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Option<PumpFault> {
    if let Some(mut interest) = start.interest {
        // The real running pump now owns this published lifetime.
        interest.published();
    }
    let mut generation = PumpGeneration::opened_at(start.published_cut, ctx.initial_bootstrap_id);
    if let Some(live) = start.live {
        output_rx = live;
    }
    if start.superseded {
        if let Err(fault) = ctx
            .retire_superseded_publication(&mut generation, start.published_cut)
            .await
        {
            return Some(fault);
        }
        if let ControlFlow::Break(fault) = ctx.await_superseded_resync(&mut generation).await {
            return fault;
        }
    }
    if let Err(fault) = ctx
        .forward_gated_replay(&mut generation, start.replay)
        .await
    {
        return Some(fault);
    }
    ctx.publish_last_seq(&generation);
    // The first live chunk waited behind the attach bootstrap and its replay.
    generation.restart_staleness_clock();
    drive_output_pump(ctx, generation, output_rx).await
}

async fn drive_output_pump(
    ctx: &OutputPumpContext,
    mut generation: PumpGeneration,
    mut output_rx: tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Option<PumpFault> {
    let mut draining = false;
    loop {
        let wait = next_wait(ctx, &generation, &mut output_rx, draining).await?;
        if let ControlFlow::Break(fault) =
            dispatch_wait(ctx, &mut generation, &mut output_rx, wait, &mut draining).await
        {
            return fault;
        }
        if draining && generation.is_active() && !generation.is_fenced() {
            return None;
        }
    }
}

async fn dispatch_wait(
    ctx: &OutputPumpContext,
    generation: &mut PumpGeneration,
    output_rx: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
    wait: pump::PumpWait,
    draining: &mut bool,
) -> ControlFlow<Option<PumpFault>> {
    match wait {
        pump::PumpWait::FinalDrain => {
            *draining = true;
            if generation.in_screens()
                && let Err(fault) = ctx.retire_screens(generation).await
            {
                return ControlFlow::Break(Some(fault));
            }
            match ctx.publish_final_generation(generation, output_rx).await {
                Ok(true) => ControlFlow::Break(None),
                Ok(false) => ctx.await_superseded_resync(generation).await,
                Err(fault) => ControlFlow::Break(Some(fault)),
            }
        }
        pump::PumpWait::Event(received) => {
            dispatch_output(ctx, generation, output_rx, received).await
        }
        pump::PumpWait::RetryResync => ctx.retry_gap_resync(generation).await,
        pump::PumpWait::GapUnrecoverable => ctx.abandon_unanswered_gap(generation).await,
        pump::PumpWait::LeaveScreens => Box::pin(ctx.leave_screens(generation, output_rx)).await,
    }
}

/// Handle one broadcast result for this pump's generation.
async fn dispatch_output(
    ctx: &OutputPumpContext,
    generation: &mut PumpGeneration,
    output_rx: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
    received: Result<ResourceOutput, tokio::sync::broadcast::error::RecvError>,
) -> ControlFlow<Option<PumpFault>> {
    match received {
        Ok(ResourceOutput::Live { seq, bytes, at }) => {
            generation.note_output();
            if !generation.in_screens()
                && generation.forwards(seq)
                && generation.floods(bytes.len(), at)
                && ctx.takes_screens(generation)
            {
                // Show the flood as screens before the transport backs up.
                match Box::pin(ctx.enter_screens(generation)).await {
                    Ok(true) => return ControlFlow::Continue(()),
                    Ok(false) => {}
                    Err(fault) => return ControlFlow::Break(Some(fault)),
                }
            }
            let age = generation.chunk_age(at);
            if ctx.stale_skip && pump::is_stale(age) && generation.forwards(seq) {
                // Skip a slow consumer to a fresh checkpoint rather than
                // replay a backlog that only grows.
                ctx.request_gap_resync(generation, GapCause::Stale(age))
                    .await
            } else {
                ctx.forward_live(generation, seq, &bytes).await
            }
        }
        Ok(ResourceOutput::Control { owner, frame }) => {
            ctx.forward_control(generation, owner, frame).await
        }
        Ok(ResourceOutput::Resync {
            cols,
            rows,
            bytes,
            reason,
            audience,
            base_seq,
        }) => {
            ctx.apply_resync(
                generation,
                output_rx,
                &audience,
                &PaneResync {
                    cols,
                    rows,
                    bytes,
                    reason,
                    base_seq,
                },
            )
            .await
        }
        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
            ctx.request_gap_resync(generation, GapCause::Dropped(n))
                .await
        }
        Err(tokio::sync::broadcast::error::RecvError::Closed) => ControlFlow::Break(None),
    }
}
