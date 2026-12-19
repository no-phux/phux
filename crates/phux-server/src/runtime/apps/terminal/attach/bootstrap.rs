//! Bootstrap adaptation, staging budgets, and native checkpoint publication.

use super::*;

/// Adapt a chunk to a client's capabilities without copying when neither
/// the capabilities nor the bytes require rewriting.
pub(crate) fn downsample_for_caps(
    presentation: &phux_terminal_api::Presentation,
    bytes: &bytes::Bytes,
    caps: phux_protocol::ClientCapabilities,
) -> bytes::Bytes {
    (presentation.adapt_bytes)(bytes, caps)
}

/// Preserve native live bytes exactly; only synthesized profiles may adapt
/// presentation capabilities.
pub(crate) fn live_bytes_for_profile(
    presentation: &phux_terminal_api::Presentation,
    bytes: &bytes::Bytes,
    caps: phux_protocol::ClientCapabilities,
    profile: phux_protocol::caps::BootstrapStreamProfile,
) -> bytes::Bytes {
    if matches!(
        profile,
        phux_protocol::caps::BootstrapStreamProfile::NativeState { .. }
    ) {
        bytes.clone()
    } else {
        downsample_for_caps(presentation, bytes, caps)
    }
}

pub(crate) fn bootstrap_source_ceiling(
    presentation: &phux_terminal_api::Presentation,
    remaining_bytes: usize,
    caps: phux_protocol::ClientCapabilities,
) -> usize {
    (presentation.source_ceiling)(remaining_bytes, caps)
}

pub(crate) use phux_terminal_api::AdaptedBootstrap;

pub(crate) fn adapt_bootstrap_snapshot(
    presentation: &phux_terminal_api::Presentation,
    snapshot: phux_terminal_api::grid::SnapshotBytes,
    caps: phux_protocol::ClientCapabilities,
    peak_budget: usize,
) -> Result<AdaptedBootstrap, ()> {
    (presentation.adapt_snapshot)(snapshot, caps, peak_budget)
}

pub(crate) const fn bootstrap_stream_profile(
    profile: BootstrapProfile,
) -> Option<BootstrapStreamProfile> {
    match profile {
        BootstrapProfile::NativeState { codec, .. } => {
            Some(BootstrapStreamProfile::NativeState { codec })
        }
        BootstrapProfile::SynthesizedVtStateSync => {
            Some(BootstrapStreamProfile::SynthesizedVtStateSync)
        }
        BootstrapProfile::SynthesizedVtRaw => Some(BootstrapStreamProfile::SynthesizedVtRaw),
        _ => None,
    }
}

pub(in crate::runtime) use crate::runtime::pump::initial_bootstrap_id;

pub(crate) const fn next_bootstrap_id(id: BootstrapId) -> BootstrapId {
    let raw = match id.get().checked_add(1) {
        Some(raw) => raw,
        None => 1,
    };
    match BootstrapId::new(raw) {
        Some(next) => next,
        None => unreachable!(),
    }
}

pub(crate) struct OutputPumpStart {
    pub(crate) superseded: bool,
    pub(crate) published_cut: u64,
    pub(crate) replay: Vec<(u64, bytes::Bytes)>,
    pub(crate) live: Option<tokio::sync::broadcast::Receiver<ResourceOutput>>,
    pub(crate) interest: Option<phux_terminal_api::actor::NativeCaptureInterest>,
}

/// Actor-confirmed retirement is not an activated replay/live handoff.
#[derive(Debug)]
pub(crate) enum NativePublication {
    Activated(phux_terminal_api::actor::NativePublicationReply),
    Superseded,
}

impl OutputPumpStart {
    pub(crate) const fn at_cut(published_cut: u64) -> Self {
        Self {
            superseded: false,
            published_cut,
            replay: Vec::new(),
            live: None,
            interest: None,
        }
    }

    pub(crate) fn adopt_native_publication(&mut self, publication: NativePublication) {
        match publication {
            NativePublication::Activated(publication) => {
                self.replay = publication.replay;
                self.live = Some(publication.live);
                self.interest = Some(publication.interest);
            }
            NativePublication::Superseded => self.superseded = true,
        }
    }
}

pub(super) struct SnapshotGate {
    pub(super) terminal_id: ResourceId,
    /// Terminal facet, for the native publication fence.
    pub(super) terminal: phux_terminal_api::actor::TerminalHandle,
    pub(super) gate: oneshot::Sender<OutputPumpStart>,
    pub(super) cut: Option<u64>,
    pub(super) native_capture: Option<phux_terminal_api::actor::NativeCapture>,
}

// Compatibility re-exports for Terminal bootstrap helpers and their tests.
#[cfg(test)]
pub(crate) use crate::runtime::session_attach::staging::MAX_AGGREGATE_BOOTSTRAP_PANES;
pub(crate) use crate::runtime::session_attach::staging::{
    MAX_STAGED_BOOTSTRAP_BYTES, MAX_STAGED_BOOTSTRAP_FRAMES,
};

pub(crate) use crate::runtime::session_attach::staging::BootstrapStagingBudget;

/// Is `profile` publishing native libghostty checkpoints?
pub(crate) const fn publishes_native_checkpoints(profile: BootstrapStreamProfile) -> bool {
    matches!(
        profile,
        BootstrapStreamProfile::NativeState {
            codec: phux_protocol::caps::EngineCodec::LibghosttySnapshotV1
        }
    )
}

/// Why a capture, publication, or registration did not produce a value.
#[derive(Debug)]
pub(crate) enum ActorRequestFailure<E> {
    /// The actor mailbox is closed.
    Unsent,
    /// The actor dropped the reply.
    Dropped,
    /// The actor refused the request.
    Refused(E),
}

/// Send a fallible request to the pane actor. Keep a refused request distinct
/// from a closed mailbox or a dropped reply so callers can handle each cut.
pub(super) async fn request_actor<R, T, E>(
    mailbox: &tokio::sync::mpsc::Sender<R>,
    make: impl FnOnce(oneshot::Sender<Result<T, E>>) -> R,
) -> Result<T, ActorRequestFailure<E>> {
    let (reply, receive) = oneshot::channel();
    mailbox
        .send(make(reply))
        .await
        .map_err(|_| ActorRequestFailure::Unsent)?;
    receive
        .await
        .map_err(|_| ActorRequestFailure::Dropped)?
        .map_err(ActorRequestFailure::Refused)
}

/// Actor-side limits shared by a synthesized snapshot and state-sync priming.
#[derive(Clone, Copy)]
pub(crate) struct SnapshotOptions {
    pub(crate) scrollback: Option<u32>,
    pub(crate) image_protocols: phux_protocol::caps::ImageProtocolSet,
    pub(crate) max_bytes: usize,
    pub(crate) max_frames: usize,
    pub(crate) chunk_bytes: usize,
}

impl SnapshotOptions {
    pub(crate) async fn request(
        self,
        snapshot: &tokio::sync::mpsc::Sender<SnapshotRequest>,
    ) -> Result<
        (phux_terminal_api::grid::SnapshotBytes, u64),
        ActorRequestFailure<phux_terminal_api::grid::CaptureError>,
    > {
        request_actor(snapshot, |reply| SnapshotRequest {
            scrollback: self.scrollback,
            image_protocols: self.image_protocols,
            max_bytes: self.max_bytes,
            max_frames: self.max_frames,
            chunk_bytes: self.chunk_bytes,
            reply,
        })
        .await
    }
}

pub(crate) type NativeRequestFailure =
    ActorRequestFailure<phux_terminal_api::native_state::NativeStateError>;

impl<E> ActorRequestFailure<E> {
    /// The pane's actor is gone: the pane exited, and `RESOURCE_CLOSED` is
    /// its end. No generation of it can be published, and that is no fault
    /// of the connection.
    pub(super) const fn actor_gone(&self) -> bool {
        matches!(self, Self::Unsent | Self::Dropped)
    }

    pub(super) fn trace(&self, phase: &'static str) {
        let outcome = match self {
            Self::Unsent => "actor_unsent",
            Self::Dropped => "actor_dropped",
            Self::Refused(_) => "refused",
        };
        publication_phase(phase, outcome);
    }
}

pub(in crate::runtime) use crate::runtime::session_attach::publication_phase;

/// How long a viewer waits for a native slot before its capture fails. A
/// slot frees when its viewer finishes history, or when its cut expires
/// (`NATIVE_HISTORY_TTL`, 30s, in phux-terminal).
const NATIVE_SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(35);

/// Send the native checkpoint request `make` builds and await its reply. A
/// pane whose viewer slots are all full is asked again with backoff, so a
/// ninth viewer waits for a slot instead of losing its attach.
pub(in crate::runtime) async fn request_native_checkpoint(
    terminal: &phux_terminal_api::actor::TerminalHandle,
    make: impl Fn(
        oneshot::Sender<
            Result<
                phux_terminal_api::actor::NativeBootstrapReply,
                phux_terminal_api::native_state::NativeStateError,
            >,
        >,
    ) -> phux_terminal_api::actor::NativeBootstrapRequest,
) -> Result<phux_terminal_api::actor::NativeBootstrapReply, NativeRequestFailure> {
    publication_phase("native_capture", "started");
    let deadline = tokio::time::Instant::now() + NATIVE_SLOT_WAIT;
    let mut backoff = std::time::Duration::from_millis(50);
    loop {
        match request_actor(&terminal.native_bootstrap, &make).await {
            Err(ActorRequestFailure::Refused(
                phux_terminal_api::native_state::NativeStateError::Saturated,
            )) if tokio::time::Instant::now() + backoff < deadline => {
                publication_phase("native_capture", "saturated");
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(std::time::Duration::from_secs(1));
            }
            result => {
                return result
                    .inspect_err(|failure| failure.trace("native_capture"))
                    .inspect(|_| publication_phase("native_capture", "ready"));
            }
        }
    }
}

/// Capture a native cut with the full per-stream budget. Aggregate `ATTACH`
/// asks with its remaining connection-wide budget instead.
pub(crate) async fn request_full_native_checkpoint(
    terminal: &phux_terminal_api::actor::TerminalHandle,
    client_id: ClientId,
    wire: &phux_protocol::ids::ResourceId,
    stream_id: StreamId,
    bootstrap_id: BootstrapId,
    limits: BootstrapLimits,
) -> Result<phux_terminal_api::actor::NativeBootstrapReply, NativeRequestFailure> {
    request_native_checkpoint(terminal, |reply| {
        phux_terminal_api::actor::NativeBootstrapRequest::full_budget(
            client_id.0,
            wire.clone(),
            stream_id,
            bootstrap_id,
            limits,
            reply,
        )
    })
    .await
}

pub(crate) async fn publish_native_bootstrap(
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
    reply: phux_terminal_api::actor::NativeBootstrapReply,
) -> Result<(u64, phux_terminal_api::actor::NativeCapture), ()> {
    publication_phase("bootstrap_queue", "started");
    let cut = reply.base_seq;
    let capture = reply.capture;
    for frame in reply.frames {
        out_tx.send(Outbound::Frame(frame)).await.map_err(|_| {
            publication_phase("bootstrap_queue", "outbound_closed");
        })?;
    }
    publication_phase("bootstrap_queue", "queued");
    Ok((cut, capture))
}

pub(crate) async fn activate_native_publication(
    handle: &phux_terminal_api::actor::TerminalHandle,
    capture: phux_terminal_api::actor::NativeCapture,
) -> Result<NativePublication, NativeRequestFailure> {
    publication_phase("native_activation", "started");
    match request_actor(&handle.native_publication, |reply| {
        phux_terminal_api::actor::NativePublicationRequest {
            owner: capture.owner,
            terminal_id: capture.terminal_id.clone(),
            stream_id: capture.stream_id,
            bootstrap_id: capture.bootstrap_id,
            cursor: capture.cursor,
            cancellation: capture.cancellation(),
            reply,
        }
    })
    .await
    {
        Ok(publication) => {
            publication_phase("native_activation", "activated");
            Ok(NativePublication::Activated(publication))
        }
        // `InvalidHandle`: the cut's binding expired or was evicted while its
        // frames queued to a slow consumer (phux-lvj4t). Like a resize, the
        // queued generation is void and the pump recaptures; the connection
        // is fine.
        Err(NativeRequestFailure::Refused(
            phux_terminal_api::native_state::NativeStateError::Resize
            | phux_terminal_api::native_state::NativeStateError::InvalidHandle,
        )) => {
            publication_phase("native_activation", "superseded");
            Ok(NativePublication::Superseded)
        }
        Err(failure) => {
            failure.trace("native_activation");
            Err(failure)
        }
    }
}
