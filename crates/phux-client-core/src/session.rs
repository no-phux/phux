//! Synchronous, transport-neutral session state machine.

use std::collections::{HashMap, HashSet};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use phux_protocol::input::InputEvent;
use phux_protocol::wire::frame::{AgentEvent, CloseReason, ControlAction, TombstoneReason};
use phux_protocol::{
    BootstrapId, BootstrapProfile, BootstrapStreamProfile, ResourceId, ResourceKind, StreamId,
};

use agent_stream::{AgentLog, AgentPublication, AgentRecordError, AgentSessionState, AgentStream};
use document_stream::DocumentStream;

use crate::engine::{
    BootstrapProgress, CanonicalGeometry, DocumentPoint, DocumentSpace, EngineAdapter,
    EngineDamage, EngineDocumentAdapter, EngineDocumentSelection, EngineEffect, EngineEffectBuffer,
    EngineJob, EnginePresentationAdapter, EngineSearchMatch, EngineStatus,
};
use crate::history::{
    DocumentAnchorId, HistoryCache, HistoryCacheConfig, HistoryCacheError, HistoryCursor,
    HistoryLoadState, HistoryPageCheck, HistoryStatus, ViewportAnchor,
};

/// Hard connection-wide ceiling for bootstrap bytes accepted before READY.
const MAX_BOOTSTRAP_STAGING_BYTES: usize = 64 * 1024 * 1024;
/// Hard connection-wide ceiling for bootstrap chunks accepted before READY.
const MAX_BOOTSTRAP_STAGING_CHUNKS: usize = 4_096;
/// A staging generation that receives no chunk for this long has stalled;
/// a fenced document whose recut has not begun by then has too.
const MAX_BOOTSTRAP_STAGING_IDLE_MS: u64 = 30_000;
/// The slowest average rate a staging generation may arrive at once the idle
/// window has passed: its age may not exceed that window plus the time its
/// staged bytes take at this rate.
const MIN_BOOTSTRAP_STAGING_BYTES_PER_SEC: u64 = 32 * 1024;

mod agent_lane;
mod attach;
mod bootstrap;
mod deadlines;
mod document;
mod document_stream;
mod effects;
mod error;
mod history_pages;
mod kernel_input;
mod lane;
mod lifecycle;
mod output;
mod queries;
mod replicas;
mod staging_rules;
mod stream_input;
mod terminal_lane;
mod unsupported;
mod update;

use lane::LaneRegistry;
use lifecycle::drain_engine_effects;
use staging_rules::StagingClock;
use terminal_lane::TerminalState;

pub use document_stream::DocumentLane;
pub use effects::{
    DocumentPublication, EffectBuffer, KernelDamageKind, KernelEffect, KernelSend, KernelStatus,
};
pub use effects::{KernelDamage, KernelJob, TombstoneRecord};
pub use error::{HistoryRejectionReason, HistoryUnavailableReason, KernelError};
pub use kernel_input::{
    AgentSessionDeclaration, InputBlockReason, InputEligibility, KernelAction, KernelInput,
};
pub use replicas::{ClosedReplica, ReplicaKey};
pub use replicas::{LoadedHistorySearch, PublishedReplica, StagingReplica};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GenerationId {
    stream_id: StreamId,
    bootstrap_id: BootstrapId,
}

struct Replica<R> {
    key: ReplicaKey,
    geometry: CanonicalGeometry,
    last_seq: u64,
    next_seq: Option<u64>,
    engine: R,
    history: HistoryCache,
}

struct Staging<R> {
    key: ReplicaKey,
    geometry: CanonicalGeometry,
    base_seq: u64,
    engine_ready: bool,
    protocol_ready: bool,
    history_cursor: Option<HistoryCursor>,
    engine: R,
    pending_effects: Vec<EngineEffect>,
    accepted_bytes: usize,
    accepted_chunks: usize,
    clock: StagingClock,
}

fn retained_engine_effect_bytes(capacity: usize, effects: &[EngineEffect]) -> usize {
    let allocation = capacity.saturating_mul(std::mem::size_of::<EngineEffect>());
    effects.iter().fold(allocation, |total, effect| {
        let owned = match effect {
            EngineEffect::Status(EngineStatus::Title(title)) => title.capacity(),
            EngineEffect::Status(EngineStatus::ClipboardWrite(text)) => text.0.capacity(),
            EngineEffect::Damage(_)
            | EngineEffect::Status(EngineStatus::Bell | EngineStatus::ClipboardRead(_))
            | EngineEffect::Job(_) => 0,
        };
        total.saturating_add(owned)
    })
}

/// Why one history page did not reach the cache. `error` is `None` when
/// the page was dropped without a protocol violation.
struct HistoryPageRejection<E> {
    /// What the frontend is told about progressive history.
    reason: HistoryUnavailableReason,
    /// The error the caller returns, when the page was a violation.
    error: Option<KernelError<E>>,
}

impl<E> HistoryPageRejection<E> {
    /// The page violated the protocol or could not be decoded.
    const fn codec_failure(error: KernelError<E>) -> Self {
        Self {
            reason: HistoryUnavailableReason::CodecFailure,
            error: Some(error),
        }
    }
}

/// One inbound progressive-history page, as it arrives on the wire.
struct HistoryPageInput<'a> {
    terminal_id: &'a ResourceId,
    /// Published replica generation the page belongs to.
    generation: GenerationId,
    /// Non-zero cursor-local page sequence.
    page_seq: u64,
    /// Declared decoded row contribution.
    rows: u32,
    /// Borrowed opaque selected-codec history bytes.
    payload: &'a [u8],
    /// Opaque cursor consumed by this response.
    cursor: &'a [u8],
    /// Opaque cursor for the next older page, if any.
    next_cursor: Option<&'a [u8]>,
}

struct AttachParticipant {
    terminal_id: ResourceId,
    resolved: bool,
    pending_removal: bool,
}

/// Authoritative identity and cursor of a committed `AgentSession` generation.
///
/// Staged records never change this value. It survives same-incarnation
/// transport loss and is forgotten on detach, resource closure, or replacement
/// of the server incarnation. A publication's `stream` field is this watermark
/// after the commit, including an empty resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentStreamInfo {
    pub stream_id: StreamId,
    pub bootstrap_id: BootstrapId,
    /// Last fully validated and committed record sequence.
    pub last_seq: u64,
}

/// Borrowed view of one `AgentSession` resource for frontend projection.
#[derive(Debug, Clone, Copy)]
pub struct AgentSessionView<'a> {
    /// The `AgentSession` resource.
    pub terminal_id: &'a ResourceId,
    /// Its Terminal-kind parent, when declared.
    pub parent: Option<&'a ResourceId>,
    /// Identity and lifecycle folded from the declaration and every record.
    pub state: &'a AgentSessionState,
    /// The retained record log, oldest first.
    pub log: &'a AgentLog,
    /// Whether a stream generation is published (records may still arrive
    /// before the first one is).
    pub published: bool,
}

struct AttachState {
    attach_id: u32,
    released: bool,
    terminals: Vec<AttachParticipant>,
}

/// Frontend-neutral synchronous client session kernel.
pub struct SessionKernel<E: EngineAdapter> {
    adapter: E,
    selected_profile: BootstrapProfile,
    /// `HELLO` offered `LAG_SCREENS`: a native stream may also open a
    /// state-sync generation.
    lag_screens: bool,
    /// Every streamed resource's lane: Terminal replicas, `AgentSession`
    /// record streams, and document cuts.
    lanes: LaneRegistry<E::Replica>,
    /// Final published generations awaiting optional frontend transfer.
    closed_replicas: HashMap<ResourceId, ClosedReplica<E>>,
    /// Terminals whose next close should retain the published generation.
    retain_replica_on_close: HashSet<ResourceId>,
    /// Kind per resource; survives closure, released with the resource.
    kinds: HashMap<ResourceId, ResourceKind>,
    /// Resources whose stream codec this build does not know; their stream
    /// frames are ignored until a known `BOOTSTRAP_BEGIN` or a close.
    unsupported: HashSet<ResourceId>,
    /// Last controller views for closed native sources, readable but unavailable.
    closed_native_views: HashMap<ResourceId, phux_protocol::native_agent::NativeView>,
    closed: HashSet<ResourceId>,
    /// Terminals whose [`KernelStatus::Exited`] was already emitted: a retained
    /// resource reports its exit via `TerminalControl` and again at purge.
    exit_reported: HashSet<ResourceId>,
    attach: Option<AttachState>,
    engine_effects: EngineEffectBuffer,
    history_config: HistoryCacheConfig,
    /// Per-terminal echo arming for `crate::perf::ECHO_RTT`.
    perf_echo: crate::perf::EchoProbe,
    /// Caller-supplied monotonic time, selected by [`Self::update_at`].
    injected_now_ms: Option<u64>,
    /// Earliest a lane's staging or awaited recut can be overdue; updates
    /// read the clock only while one is pending and scan lanes only once due.
    next_deadline_ms: Option<u64>,
    /// The host calls the deadline tick, so updates leave deadlines to it.
    host_ticks: bool,
    /// One clock read serves a whole update.
    clock_frozen: bool,
    frozen_now_ms: std::cell::Cell<Option<u64>>,
    /// Consecutive frames dropped off the current generations, per resource.
    benign_drops: HashMap<ResourceId, u32>,
    /// Native default clock. Web hosts inject their own monotonic time because
    /// `std::time::Instant::now` panics on `wasm32-unknown-unknown`.
    #[cfg(not(target_arch = "wasm32"))]
    monotonic_origin: Instant,
}
impl<E: EngineAdapter> std::fmt::Debug for SessionKernel<E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SessionKernel")
            .field("selected_profile", &self.selected_profile)
            .field("lane_count", &self.lanes.len())
            .field("closed_replica_count", &self.closed_replicas.len())
            .field(
                "retain_replica_on_close_count",
                &self.retain_replica_on_close.len(),
            )
            .field("agent_session_count", &self.lanes.agent_count())
            .field("closed_terminal_count", &self.closed.len())
            .field("exit_reported_count", &self.exit_reported.len())
            .field(
                "active_attach_id",
                &self.attach.as_ref().map(|attach| attach.attach_id),
            )
            .finish_non_exhaustive()
    }
}

impl<E: EngineAdapter> SessionKernel<E> {
    /// Construct a kernel bound to the exact profile selected by `HELLO_OK`.
    #[must_use]
    pub fn new(adapter: E, selected_profile: BootstrapProfile) -> Self {
        Self::with_history_config(adapter, selected_profile, HistoryCacheConfig::default())
    }

    /// Construct a kernel with explicit client-local history bounds.
    #[must_use]
    pub fn with_history_config(
        adapter: E,
        selected_profile: BootstrapProfile,
        history_config: HistoryCacheConfig,
    ) -> Self {
        let history_config = history_config.normalized();
        Self {
            adapter,
            selected_profile,
            lag_screens: false,
            lanes: LaneRegistry::default(),
            closed_replicas: HashMap::new(),
            retain_replica_on_close: HashSet::new(),
            kinds: HashMap::new(),
            unsupported: HashSet::new(),
            closed_native_views: HashMap::new(),
            closed: HashSet::new(),
            exit_reported: HashSet::new(),
            attach: None,
            engine_effects: EngineEffectBuffer::new(),
            history_config,
            perf_echo: crate::perf::EchoProbe::default(),
            injected_now_ms: None,
            next_deadline_ms: None,
            host_ticks: false,
            clock_frozen: false,
            frozen_now_ms: std::cell::Cell::new(None),
            benign_drops: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            monotonic_origin: Instant::now(),
        }
    }

    /// Apply one input at a caller-supplied monotonic millisecond timestamp.
    ///
    /// This is the portable clock seam for browser and deterministic hosts.
    /// Once selected, callers must keep supplying timestamps; values that move
    /// backward are clamped to the last observed value. Native hosts may keep
    /// using [`Self::update`], which uses a process-local monotonic clock.
    pub fn update_at(
        &mut self,
        now_ms: u64,
        input: KernelInput<'_>,
        effects: &mut EffectBuffer,
    ) -> Result<(), KernelError<E::Error>> {
        self.inject_now(now_ms);
        self.update(input, effects)
    }

    fn inject_now(&mut self, now_ms: u64) {
        self.injected_now_ms = Some(
            self.injected_now_ms
                .map_or(now_ms, |previous| previous.max(now_ms)),
        );
    }

    fn monotonic_now_ms(&self) -> u64 {
        if let Some(now_ms) = self.injected_now_ms.or_else(|| self.frozen_now_ms.get()) {
            return now_ms;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let now_ms = u64::try_from(self.monotonic_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        #[cfg(target_arch = "wasm32")]
        let now_ms = 0;
        if self.clock_frozen {
            self.frozen_now_ms.set(Some(now_ms));
        }
        now_ms
    }

    /// Admit a state-sync generation on a native stream, as `HELLO` offered
    /// with `LAG_SCREENS`.
    #[must_use]
    pub const fn with_lag_screens(mut self, enabled: bool) -> Self {
        self.lag_screens = enabled;
        self
    }

    /// The immutable profile selected for this connection.
    #[must_use]
    pub const fn selected_profile(&self) -> BootstrapProfile {
        self.selected_profile
    }

    /// Borrow the engine adapter for diagnostics or frontend-owned projection helpers.
    #[must_use]
    pub const fn adapter(&self) -> &E {
        &self.adapter
    }

    /// Mutably borrow the engine adapter outside an update.
    #[must_use]
    pub const fn adapter_mut(&mut self) -> &mut E {
        &mut self.adapter
    }
}

const fn progressive_finish_missing(
    profile: BootstrapStreamProfile,
    progress: BootstrapProgress,
    has_history_cursor: bool,
) -> bool {
    matches!(
        profile,
        BootstrapStreamProfile::NativeState {
            codec: phux_protocol::EngineCodec::LibghosttySnapshotV1,
        }
    ) && matches!(progress, BootstrapProgress::Ready)
        && !has_history_cursor
}

const fn generation_of(key: &ReplicaKey) -> GenerationId {
    GenerationId {
        stream_id: key.stream_id,
        bootstrap_id: key.bootstrap_id,
    }
}

fn duplicate_error<E>(terminal_id: &ResourceId, generation: GenerationId) -> KernelError<E> {
    KernelError::DuplicateGeneration {
        terminal_id: terminal_id.clone(),
        stream_id: generation.stream_id,
        bootstrap_id: generation.bootstrap_id,
    }
}

fn mismatch_error<E>(terminal_id: &ResourceId, generation: GenerationId) -> KernelError<E> {
    KernelError::GenerationMismatch {
        terminal_id: terminal_id.clone(),
        stream_id: generation.stream_id,
        bootstrap_id: generation.bootstrap_id,
    }
}

fn retired_error<E>(terminal_id: &ResourceId, generation: GenerationId) -> KernelError<E> {
    KernelError::RetiredGeneration {
        terminal_id: terminal_id.clone(),
        stream_id: generation.stream_id,
        bootstrap_id: generation.bootstrap_id,
    }
}

/// The resource kinds this kernel decodes, for a host's `HELLO`.
///
/// A kind gains its bit here with its decoder; a host that draws fewer
/// kinds lists fewer in `RESOURCE_KINDS`.
pub const KERNEL_RESOURCE_KINDS: phux_protocol::caps::ResourceKindSet =
    phux_protocol::caps::ResourceKindSet::with(&[
        ResourceKind::Terminal,
        ResourceKind::AgentSession,
        ResourceKind::AccessibilityTree,
        ResourceKind::PixelSurface,
        ResourceKind::Document,
    ]);

/// The kernel lane a stream joins, as its codec's catalog stream contract
/// says. Classified once per `BOOTSTRAP_BEGIN`: one catalog lookup, on the
/// resync hot path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamLane {
    /// Whole documents of this kind. The kernel models no replica for one:
    /// a bootstrap is the document in chunks and every live frame is a whole
    /// newer document, each handed on as a [`KernelEffect::Document`].
    Document(ResourceKind),
    /// A record log, the `AgentSession` lane's. Such a stream is legal under
    /// every connection profile: it carries no engine checkpoint and no VT,
    /// so profile negotiation does not constrain it.
    Agent,
    /// Anything else: the Terminal replica, which checks the profile.
    Terminal,
}

const fn stream_lane(profile: BootstrapStreamProfile) -> StreamLane {
    use phux_protocol::kinds::Delivery;
    let Some(spec) = profile.kind_spec() else {
        return StreamLane::Terminal;
    };
    if spec.stream.delivers(Delivery::WholeDocument) {
        StreamLane::Document(spec.kind)
    } else if spec.stream.delivers(Delivery::Log) {
        StreamLane::Agent
    } else {
        StreamLane::Terminal
    }
}

/// Whether a stream profile names a record-log codec ([`StreamLane::Agent`]).
const fn is_agent_profile(profile: BootstrapStreamProfile) -> bool {
    matches!(stream_lane(profile), StreamLane::Agent)
}

/// The document kind a stream profile carries ([`StreamLane::Document`]).
const fn document_kind(profile: BootstrapStreamProfile) -> Option<ResourceKind> {
    match stream_lane(profile) {
        StreamLane::Document(kind) => Some(kind),
        StreamLane::Agent | StreamLane::Terminal => None,
    }
}

const fn profile_matches(selected: BootstrapProfile, incoming: BootstrapStreamProfile) -> bool {
    match (selected, incoming) {
        (
            BootstrapProfile::NativeState {
                codec: selected, ..
            },
            BootstrapStreamProfile::NativeState { codec: incoming },
        ) => selected as u8 == incoming as u8,
        (BootstrapProfile::SynthesizedVtRaw, BootstrapStreamProfile::SynthesizedVtRaw)
        | (
            BootstrapProfile::SynthesizedVtStateSync,
            BootstrapStreamProfile::SynthesizedVtStateSync,
        ) => true,
        _ => false,
    }
}

pub mod agent_stream;
pub mod agent_transcript;

#[cfg(test)]
mod agent_gap_tests;
#[cfg(test)]
mod document_stream_tests;

#[cfg(test)]
mod kernel_rig;

#[cfg(test)]
mod property_tests;

#[cfg(test)]
mod test_rig;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod unsupported_tests;
