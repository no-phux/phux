//! The lane thread: spawning it, running its loop, and stopping it on drop.

use phux_protocol::wire::frame::CommandResult;
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::state::SharedState;

use super::{
    ACKNOWLEDGED_COMPLETION_TIMEOUT, AcknowledgedAdmission, ActivityGate, CompletionWaiter,
    CompletionWaiterHandle, INPUT_LANE_CAPACITY, InputLaneHandle, LaneEncoderSet, RoutedInput,
    RoutedInputKind, SharedOperationCache, TicketSource, is_live_input, is_typed_input,
    note_input_activity, note_typed, process_apply_input, process_attached, process_headless,
    prune_closed_encoders,
};

/// Owns the lane's OS thread for the server's lifetime; dropping it joins the
/// thread once every handle clone is gone.
#[derive(Debug)]
pub(crate) struct InputLane {
    handle: InputLaneHandle,
    join: Option<std::thread::JoinHandle<()>>,
    /// Dropped after the lane thread is joined, so no registration can race
    /// the waiter's shutdown.
    #[allow(dead_code, reason = "held for its Drop: stops and joins the waiter")]
    waiter: CompletionWaiter,
}

impl InputLane {
    /// A cloneable routing handle for client tasks.
    pub(crate) fn handle(&self) -> InputLaneHandle {
        self.handle.clone()
    }
}

impl Drop for InputLane {
    fn drop(&mut self) {
        // Swap in a dead sender so the channel closes once every client
        // clone is gone, then join. Callers must drop every handle clone
        // first (the runtime drops its `LocalSet` before the lane), or this
        // join hangs.
        let (dead_tx, _dead_rx) = mpsc::channel(1);
        self.handle.tx = dead_tx;
        if let Some(join) = self.join.take()
            && let Err(err) = join.join()
        {
            tracing::warn!(?err, "input lane thread panicked on shutdown");
        }
    }
}

/// Spawn the input-lane thread. It exits once every sender is dropped.
pub(crate) fn spawn_input_lane(state: SharedState) -> std::io::Result<InputLane> {
    spawn_input_lane_with_completion_timeout(state, ACKNOWLEDGED_COMPLETION_TIMEOUT)
}

pub(super) fn spawn_input_lane_with_completion_timeout(
    state: SharedState,
    completion_timeout: std::time::Duration,
) -> std::io::Result<InputLane> {
    let (tx, rx) = mpsc::channel::<RoutedInput>(INPUT_LANE_CAPACITY);
    let admission = Arc::new(AcknowledgedAdmission::default());
    // The server's one dedupe record (ADR-0126).
    let cache = SharedOperationCache::new(state.with(|s| s.operation_dedupe().clone()));
    let lane_cache = cache.clone();
    let waiter = CompletionWaiter::spawn(cache.clone())?;
    let waiter_handle = waiter.handle();
    let join = std::thread::Builder::new()
        .name("phux-input-lane".to_owned())
        .spawn(move || {
            LaneWorker::new(state, lane_cache, waiter_handle, completion_timeout).run(rx);
        })?;
    Ok(InputLane {
        handle: InputLaneHandle {
            tx,
            admission,
            cache,
        },
        join: Some(join),
        waiter,
    })
}

/// What the lane thread keeps between inputs. Synchronous and non-blocking,
/// so no pane can stall another pane's input.
#[derive(Debug)]
struct LaneWorker {
    state: SharedState,
    cache: SharedOperationCache,
    waiter: CompletionWaiterHandle,
    completion_timeout: std::time::Duration,
    encoders: std::collections::HashMap<phux_core::ids::ResourceId, LaneEncoderSet>,
    tickets: TicketSource,
    activity_gate: ActivityGate,
}

impl LaneWorker {
    fn new(
        state: SharedState,
        cache: SharedOperationCache,
        waiter: CompletionWaiterHandle,
        completion_timeout: std::time::Duration,
    ) -> Self {
        Self {
            state,
            cache,
            waiter,
            completion_timeout,
            encoders: std::collections::HashMap::new(),
            tickets: TicketSource::default(),
            activity_gate: ActivityGate::default(),
        }
    }

    /// Drain the lane until every sender is gone.
    fn run(mut self, mut rx: mpsc::Receiver<RoutedInput>) {
        crate::perf::promote_helper_thread("phux-input-lane");
        while let Some(routed) = rx.blocking_recv() {
            self.serve(routed);
        }
        tracing::debug!("input lane thread exiting (channel closed)");
    }

    /// Encode and hand off one input.
    fn serve(&mut self, routed: RoutedInput) {
        phux_perf::echo_hop::record("lane");
        prune_closed_encoders(&mut self.encoders);
        match routed.kind {
            RoutedInputKind::Attached { input, frame_label } => {
                if process_attached(
                    &self.state,
                    &mut self.encoders,
                    routed.client_id,
                    &routed.terminal_id,
                    &input,
                    frame_label,
                    routed.credit,
                    routed.lane_ahead,
                ) {
                    note_input_activity(
                        &mut self.activity_gate,
                        &self.state,
                        routed.client_id,
                        &routed.terminal_id,
                    );
                }
            }
            RoutedInputKind::Headless { event, reply } => {
                let live = is_live_input(&event);
                let typed = is_typed_input(&event);
                let result = process_headless(
                    &self.state,
                    &mut self.encoders,
                    routed.client_id,
                    &routed.terminal_id,
                    event,
                    routed.credit,
                    routed.lane_ahead,
                );
                if typed && matches!(result, CommandResult::Ok) {
                    note_typed(&self.state, routed.client_id, &routed.terminal_id);
                }
                if live && matches!(result, CommandResult::Ok) {
                    note_input_activity(
                        &mut self.activity_gate,
                        &self.state,
                        routed.client_id,
                        &routed.terminal_id,
                    );
                }
                let _ = reply.send(result);
            }
            RoutedInputKind::Acknowledged {
                operation_id,
                events,
                reservation,
                reply,
            } => {
                let live = events.iter().any(is_live_input);
                let typed = events.iter().any(is_typed_input);
                let applied = process_apply_input(
                    &self.state,
                    &mut self.encoders,
                    &self.cache,
                    &self.waiter,
                    self.tickets.next_ticket(),
                    self.completion_timeout,
                    routed.client_id,
                    operation_id,
                    &routed.terminal_id,
                    events,
                    reservation,
                    reply,
                    routed.lane_ahead,
                );
                if applied && typed {
                    note_typed(&self.state, routed.client_id, &routed.terminal_id);
                }
                if applied && live {
                    note_input_activity(
                        &mut self.activity_gate,
                        &self.state,
                        routed.client_id,
                        &routed.terminal_id,
                    );
                }
            }
        }
    }
}

/// The lane without its thread: the caller serves each input itself. For
/// [`crate::runtime::connections::key_path`].
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
pub(crate) struct StagedLane {
    worker: LaneWorker,
    rx: mpsc::Receiver<RoutedInput>,
    handle: InputLaneHandle,
    _waiter: CompletionWaiter,
}

#[cfg(any(test, feature = "testing"))]
impl StagedLane {
    /// A lane over `state`. `pane`'s typing is never announced: that happens
    /// on a timer, so a count would depend on how long the last key took.
    pub(crate) fn new(
        state: &SharedState,
        pane: phux_protocol::ids::ResourceId,
    ) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<RoutedInput>(INPUT_LANE_CAPACITY);
        let cache = SharedOperationCache::new(state.with(|s| s.operation_dedupe().clone()));
        let waiter = CompletionWaiter::spawn(cache.clone())?;
        let mut worker = LaneWorker::new(
            state.clone(),
            cache.clone(),
            waiter.handle(),
            ACKNOWLEDGED_COMPLETION_TIMEOUT,
        );
        let never = std::time::Instant::now() + std::time::Duration::from_secs(1 << 30);
        worker.activity_gate.last.insert(pane, never);
        Ok(Self {
            worker,
            rx,
            handle: InputLaneHandle {
                tx,
                admission: Arc::new(AcknowledgedAdmission::default()),
                cache,
            },
            _waiter: waiter,
        })
    }

    pub(crate) fn handle(&self) -> InputLaneHandle {
        self.handle.clone()
    }

    /// Serve what is queued. Returns how many inputs that was.
    pub(crate) fn serve(&mut self) -> usize {
        let mut served = 0;
        while let Ok(routed) = self.rx.try_recv() {
            self.worker.serve(routed);
            served += 1;
        }
        served
    }
}
