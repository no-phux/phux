//! The lane thread: spawning it, running its loop, and stopping it on drop.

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
