//! The canonical terminal cell and the native-engine bookkeeping types.

#[allow(
    unused_imports,
    reason = "the parent's namespace is shared across this split"
)]
use super::*;

/// One native checkpoint binding: one client's pump on one stream. Two pumps
/// from one client use different streams; only recapture of the same pair
/// tombstones the prior generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct NativeCursorKey {
    pub(super) owner: u64,
    pub(super) stream_id: phux_protocol::ids::StreamId,
}

impl NativeCursorKey {
    pub(super) const fn new(owner: u64, stream_id: phux_protocol::ids::StreamId) -> Self {
        Self { owner, stream_id }
    }
}

#[derive(Debug)]
pub(super) struct NativeCursorOwner {
    /// Exact unpublished-reply ownership, independent of history paging.
    pub(super) cancellation: CancellationToken,
    /// History may finish before the pump consumes its publication handoff.
    pub(super) history_released: bool,
    /// Only a reflow of an unconsumed publication grants one recovery receipt.
    pub(super) superseded: bool,
    pub(super) cursor: crate::native_state::OpaqueHistoryCursor,
    pub(super) record_index: usize,
    pub(super) touched: tokio::time::Instant,
    pub(super) next_page_seq: u64,
    pub(super) terminal_id: phux_protocol::ids::ResourceId,
    pub(super) stream_id: phux_protocol::ids::StreamId,
    pub(super) bootstrap_id: phux_protocol::ids::BootstrapId,
}

#[derive(Debug)]
pub(super) struct PendingNativeBootstrap {
    pub(super) capture: Option<crate::native_state::NativeManagedCapture>,
    pub(super) waiters: Vec<NativeBootstrapRequest>,
    pub(super) records: Vec<Bytes>,
    pub(super) retained_bytes: usize,
    pub(super) capture_bytes: usize,
    pub(super) scratch: Vec<u8>,
    pub(super) max_chunks: usize,
    pub(super) chunk_bytes: usize,
    pub(super) base_seq: u64,
    pub(super) chunk_count: usize,
    pub(super) limits: phux_protocol::caps::BootstrapLimits,
    pub(super) replay: VecDeque<(u64, Bytes)>,
    pub(super) replay_bytes: usize,
    pub(super) started_at: tokio::time::Instant,
}

#[derive(Debug)]
pub(super) struct PendingNativeHistory {
    pub(super) request: NativeHistoryRequest,
    pub(super) started_at: tokio::time::Instant,
}

#[derive(Debug)]
pub(super) struct NativePublicationGeneration {
    pub(super) base_seq: u64,
    pub(super) replay: VecDeque<(u64, Bytes)>,
    pub(super) replay_bytes: usize,
    pub(super) waiting: HashSet<NativeCursorKey>,
}

/// Takes host bytes for a native capture. A test injects one that fails.
pub(super) type NativeAlloc =
    Box<dyn Fn(usize) -> Result<Vec<u8>, crate::native_state::NativeStateError>>;

/// A byte buffer of `capacity`, refusing rather than aborting when the host
/// is out of memory.
pub(super) fn try_native_bytes(
    capacity: usize,
) -> Result<Vec<u8>, crate::native_state::NativeStateError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|_| crate::native_state::NativeStateError::OutOfMemory)?;
    Ok(bytes)
}

/// Run `alloc`, reporting a panic in it as out of memory.
pub(super) fn reserve_native_bytes(
    alloc: &NativeAlloc,
    capacity: usize,
) -> Result<Vec<u8>, crate::native_state::NativeStateError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| alloc(capacity)))
        .unwrap_or(Err(crate::native_state::NativeStateError::OutOfMemory))
}

pub(super) fn native_step_bytes(
    capture_bytes: usize,
    retained_bytes: usize,
    chunk_bytes: usize,
) -> Result<usize, crate::native_state::NativeStateError> {
    capture_bytes
        .checked_sub(retained_bytes)
        .filter(|bytes| *bytes != 0)
        .map(|remaining| remaining.min(chunk_bytes))
        .ok_or(crate::native_state::NativeStateError::LimitExceeded)
}

#[derive(Debug)]
pub(super) enum CanonicalTerminal {
    Plain(Option<GhosttyTerminal<'static>>),
    /// It goes on from another engine, and not all of its history is there.
    /// Whoever reads that, or a new width, needs [`Self::fill`] before.
    Filling(Box<super::goes_on::Filling>),
    Native(crate::native_state::NativeTerminalManager),
}

impl CanonicalTerminal {
    /// Take in one more part of the history. Whether more is left.
    pub(super) fn fill_a_part(&mut self) -> bool {
        let Self::Filling(filling) = self else {
            return false;
        };
        let more = filling.step().unwrap_or_else(|why| {
            tracing::error!(%why, "a terminal goes on without some of its history");
            false
        });
        if !more && let Self::Filling(filling) = std::mem::replace(self, Self::Plain(None)) {
            *self = Self::Plain(Some(filling.into_terminal()));
        }
        more
    }

    /// Take in all of the history.
    pub(super) fn fill(&mut self) {
        while self.fill_a_part() {}
    }

    /// The canonical terminal, or `None` while it is on loan (to the native
    /// manager or a snapshot capture); callers degrade rather than abort.
    pub(super) const fn try_terminal(&self) -> Option<&GhosttyTerminal<'static>> {
        match self {
            Self::Plain(terminal) => terminal.as_ref(),
            Self::Filling(filling) => Some(filling.terminal()),
            Self::Native(manager) => manager.try_terminal(),
        }
    }

    /// Like `try_terminal`, to change it in place.
    pub(super) fn try_terminal_mut(&mut self) -> Option<&mut GhosttyTerminal<'static>> {
        match self {
            Self::Plain(terminal) => terminal.as_mut(),
            Self::Filling(filling) => Some(filling.terminal_mut()),
            Self::Native(manager) => manager.try_terminal_mut(),
        }
    }

    /// Degrades rather than aborts if the terminal is on loan.
    pub(super) fn vt_write(&mut self, bytes: &[u8]) {
        match self {
            Self::Plain(Some(terminal)) => terminal.vt_write(bytes),
            Self::Plain(None) => {
                tracing::error!(
                    bytes = bytes.len(),
                    "vt_write with the plain canonical terminal taken; dropping the write"
                );
            }
            Self::Filling(filling) => filling.terminal_mut().vt_write(bytes),
            Self::Native(manager) => manager.vt_write(bytes),
        }
    }

    /// Refuses rather than aborts when the terminal is taken.
    pub(super) fn resize(
        &mut self,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> libghostty_vt::error::Result<()> {
        self.fill();
        match self {
            Self::Plain(Some(terminal)) => {
                terminal.resize(cols, rows, cell_width_px, cell_height_px)
            }
            Self::Plain(None) => {
                tracing::error!("resize with the plain canonical terminal taken; refusing it");
                Err(libghostty_vt::error::Error::InvalidValue)
            }
            Self::Filling(filling) => {
                let terminal = filling.terminal_mut();
                terminal.resize(cols, rows, cell_width_px, cell_height_px)
            }
            Self::Native(manager) => manager.resize(cols, rows, cell_width_px, cell_height_px),
        }
    }

    pub(super) fn native_manager(
        &mut self,
    ) -> Result<
        &mut crate::native_state::NativeTerminalManager,
        crate::native_state::NativeStateError,
    > {
        self.fill();
        if let Self::Plain(slot) = self {
            let terminal = slot
                .take()
                .ok_or(crate::native_state::NativeStateError::InvalidState)?;
            match crate::native_state::NativeTerminalManager::new(
                terminal,
                MAX_NATIVE_HISTORY_CLIENTS,
            ) {
                Ok(manager) => *self = Self::Native(manager),
                Err(failure) => {
                    let error = failure.error;
                    *self = Self::Plain(Some(failure.terminal));
                    return Err(error);
                }
            }
        }
        match self {
            Self::Native(manager) => Ok(manager),
            Self::Plain(_) | Self::Filling(_) => {
                Err(crate::native_state::NativeStateError::InvalidState)
            }
        }
    }
}

pub(super) enum NativeActorRequest {
    Bootstrap(NativeBootstrapRequest),
    Publication(NativePublicationRequest),
    History(NativeHistoryRequest),
    Release(NativeReleaseRequest),
}

pub(super) struct NativeRequestReceivers {
    pub(super) bootstrap: mpsc::Receiver<NativeBootstrapRequest>,
    pub(super) publication: mpsc::Receiver<NativePublicationRequest>,
    pub(super) history: mpsc::Receiver<NativeHistoryRequest>,
    pub(super) release: mpsc::Receiver<NativeReleaseRequest>,
}

impl NativeRequestReceivers {
    pub(super) async fn recv(&mut self) -> NativeActorRequest {
        tokio::select! {
            Some(request) = self.bootstrap.recv() => NativeActorRequest::Bootstrap(request),
            Some(request) = self.publication.recv() => NativeActorRequest::Publication(request),
            Some(request) = self.history.recv() => NativeActorRequest::History(request),
            Some(request) = self.release.recv() => NativeActorRequest::Release(request),
            else => std::future::pending().await,
        }
    }
}

pub(super) enum NativeOrPty {
    Native(NativeActorRequest),
    Pty(Option<PtyEvent>),
}

pub(super) async fn recv_native_or_pty(
    native: &mut NativeRequestReceivers,
    pty: Option<&mut mpsc::Receiver<PtyEvent>>,
    prefer_native: bool,
) -> NativeOrPty {
    if prefer_native {
        tokio::select! {
            biased;
            request = native.recv() => NativeOrPty::Native(request),
            event = recv_or_pending(pty) => NativeOrPty::Pty(event),
        }
    } else {
        tokio::select! {
            biased;
            event = recv_or_pending(pty) => NativeOrPty::Pty(event),
            request = native.recv() => NativeOrPty::Native(request),
        }
    }
}
