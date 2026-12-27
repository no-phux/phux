//! The coalescing resize channel: [`ResizeSender`], [`ResizeReceiver`].

#[allow(
    unused_imports,
    reason = "the parent's namespace is shared across this split"
)]
use super::*;

/// A resize request.
///
/// Once it stands, everyone who follows the pane hears
/// [`ResourceOutput::Resized`].
#[derive(Debug, Clone, Copy)]
pub struct ResizeRequest {
    /// New grid width in cells.
    pub cols: u16,
    /// New grid height in cells.
    pub rows: u16,
    /// Donor cell size in pixels. `None` keeps the last-known size, so a
    /// pixel-less resize cannot zero established geometry.
    pub cell_px: Option<(u16, u16)>,
}

/// The size a pane is to have.
#[derive(Debug, Default)]
struct Asked {
    /// The newest one, and when the first one not applied yet was asked for.
    newest: std::sync::Mutex<Option<(Turn, ResizeRequest)>>,
    /// Whether the pane still lacks one, for [`SizeWaits`].
    waits: std::sync::atomic::AtomicBool,
}

impl Asked {
    fn newest(&self) -> std::sync::MutexGuard<'_, Option<(Turn, ResizeRequest)>> {
        self.newest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn wait(&self, waits: bool) {
        self.waits
            .store(waits, std::sync::atomic::Ordering::Release);
    }
}

/// Whether a size was asked for that the pane does not have yet. A key that
/// goes past the actor looks here first, so it is one load and no lock.
#[derive(Debug, Clone, Default)]
pub struct SizeWaits(std::sync::Arc<Asked>);

impl SizeWaits {
    /// Whether input has to go through the actor to come after a size.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.0.waits.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// The latest size asked for.
///
/// It is state, not a work item: replacing it must never lose the final size
/// or the pixel donor.
#[derive(Debug, Clone)]
pub struct ResizeSender {
    geometry: std::sync::Arc<Asked>,
    wake: mpsc::Sender<()>,
}

/// Actor-side receiver for [`ResizeSender`].
#[derive(Debug)]
pub struct ResizeReceiver {
    geometry: std::sync::Arc<Asked>,
    wake: mpsc::Receiver<()>,
}

impl ResizeSender {
    /// Keeps at most one size that waits.
    #[must_use]
    pub fn channel() -> (Self, ResizeReceiver) {
        let geometry = std::sync::Arc::new(Asked::default());
        let (wake, wake_rx) = mpsc::channel(1);
        (
            Self {
                geometry: geometry.clone(),
                wake,
            },
            ResizeReceiver {
                geometry,
                wake: wake_rx,
            },
        )
    }

    /// Never fails for lack of room, only when the actor is gone.
    pub fn try_send(
        &self,
        mut request: ResizeRequest,
    ) -> Result<(), mpsc::error::TrySendError<ResizeRequest>> {
        let mut pending = self.geometry.newest();
        if self.wake.try_send(()) == Err(mpsc::error::TrySendError::Closed(())) {
            return Err(mpsc::error::TrySendError::Closed(request));
        }
        let mut turn = Turn::now();
        if let Some((first, previous)) = pending.as_ref() {
            // Input that came between the two must not see an older size.
            turn = *first;
            request.cell_px = request.cell_px.or(previous.cell_px);
        }
        *pending = Some((turn, request));
        self.geometry.wait(true);
        drop(pending);
        Ok(())
    }

    /// What says whether a size still waits.
    #[must_use]
    pub fn waits(&self) -> SizeWaits {
        SizeWaits(self.geometry.clone())
    }

    /// Whether the actor has dropped its receiver.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.wake.is_closed()
    }
}

impl ResizeReceiver {
    fn take_geometry(&self) -> Option<ResizeRequest> {
        self.geometry.newest().take().map(|(_, request)| request)
    }

    /// The size to apply before input that came in at `turn`, if one that
    /// was asked for earlier still waits.
    #[must_use]
    pub fn take_geometry_before(&self, turn: Turn) -> Option<ResizeRequest> {
        self.geometry
            .newest()
            .take_if(|(first, _)| *first < turn)
            .map(|(_, request)| request)
    }

    /// The pane has the size that was taken last. Taking it is not enough:
    /// a key could still pass it. Another may have been asked for since.
    pub fn applied(&self) {
        let pending = self.geometry.newest();
        self.geometry.wait(pending.is_some());
    }

    /// The next size, or `None` once nobody can ask for one.
    pub async fn recv(&mut self) -> Option<ResizeRequest> {
        loop {
            self.wake.recv().await?;
            if let Some(request) = self.take_geometry() {
                return Some(request);
            }
        }
    }

    /// The size that waits, if one does.
    pub fn try_recv(&mut self) -> Result<ResizeRequest, mpsc::error::TryRecvError> {
        loop {
            self.wake.try_recv()?;
            if let Some(request) = self.take_geometry() {
                return Ok(request);
            }
        }
    }
}
