//! API-owned request and reply types the Terminal engine serves, and the
//! [`TerminalHandle`] facet. Backing-agnostic channels live in
//! `phux_resource` and are re-exported here.

pub use crate::factory::TerminalActorError;
use crate::grid::SnapshotBytes;
use crate::{Outbound, TerminalInput};
use phux_protocol::ClientId;
use phux_protocol::ids::{BootstrapId, StreamId};
use tokio::sync::{mpsc, oneshot, watch};

pub use crate::mailbox::ControlRequest;
pub use phux_resource::{
    DEFAULT_OUTPUT_BROADCAST, ResourceOutput, ResyncAudience, ResyncReason, ResyncTarget,
};

/// Bounded input admission credits and PTY writer handoff.
#[path = "actor/requests_input.rs"]
pub mod input;
pub use crate::input::{DirectWrite, LaneAhead};
pub use input::{
    DEFAULT_INPUT_MAILBOX, INPUT_CREDITS, InputCredit, InputCreditPool, PTY_WRITER_QUEUE, Turn,
};
pub const DEFAULT_REPLAY_SCROLLBACK_LINES: u32 = 1_000;
pub use input::{EncodedInputRequest, WriteCompletion, WriteCompletionSink, echo_probe_for};

#[path = "actor/requests_native.rs"]
mod native;
pub use native::{
    NativeBootstrapReply, NativeBootstrapRequest, NativeCapture, NativeCaptureInterest,
    NativeHistoryReply, NativeHistoryRequest, NativePublicationReply, NativePublicationRequest,
    NativeReleaseRequest,
};

/// Register a consumer with the actor, sent by the ATTACH path.
///
/// For state-sync consumers the actor synthesizes the bootstrap snapshot,
/// primes the reference from the same terminal cut, and replies with both,
/// with no PTY event in between. Raw consumers only get the lifecycle entry.
#[derive(Debug)]
pub struct ConsumerAttachRequest {
    /// Key for the per-consumer state; must match later detach and ack
    /// routing.
    pub client_id: ClientId,
    /// Per-consumer outbound mailbox for tick-emitted frames.
    pub outbound: mpsc::Sender<Outbound>,
    /// Wire terminal id stamped on every emitted `ResourceOutput`.
    pub wire_terminal_id: u32,
    /// Logical protocol-0.7 subscription identity.
    pub stream_id: StreamId,
    /// Current replica generation for this subscription.
    pub bootstrap_id: BootstrapId,
    /// Generation-owned interest. Cancellation prevents installation and
    /// retires an installed consumer, including raw consumers with no tick output.
    pub cancellation: tokio_util::sync::CancellationToken,
    /// Whether the consumer negotiated `OutputMode::StateSync`; if so the
    /// tick serves it and the runtime suppresses its broadcast pump.
    pub wants_state_sync: bool,
    /// Scrollback for the state-sync bootstrap (ignored otherwise).
    pub state_sync_scrollback: Option<u32>,
    /// Image protocols supported by the bootstrap receiver.
    pub image_protocols: phux_protocol::caps::ImageProtocolSet,
    /// Maximum snapshot bytes this registration may allocate before replying.
    pub bootstrap_max_bytes: usize,
    /// Maximum bootstrap frames the caller can still retain.
    pub bootstrap_max_frames: usize,
    /// Negotiated maximum bytes per synthesized bootstrap chunk.
    pub bootstrap_chunk_bytes: usize,
    /// Ignored; no loss-tolerant model exists. Delete with its one writer
    /// in phux-server.
    pub loss_tolerant: bool,
    /// Aggregate-attach gate: while false, no live state-sync frames.
    pub live_gate: watch::Receiver<bool>,
    /// Acknowledges registration. A lost receiver withdraws this generation.
    pub reply: oneshot::Sender<Result<ConsumerAttachOutcome, ConsumerAttachError>>,
}

/// Snapshot and actor cut produced atomically with state-sync registration.
#[derive(Debug)]
pub struct StateSyncBootstrap {
    /// Synthesized VT snapshot captured from the canonical terminal.
    pub snapshot: SnapshotBytes,
    /// Actor-global raw sequence included by that same cut.
    pub base_seq: u64,
}

/// Outcome of a [`ConsumerAttachRequest`]: whether the tick manages this
/// consumer (so the runtime suppresses its pump), plus any bootstrap.
#[derive(Debug)]
pub struct ConsumerAttachOutcome {
    /// `true` when this actor's tick is the sole live emitter.
    pub tick_managed: bool,
    /// Atomic synthesized bootstrap when the actor owns live emission.
    pub state_sync_bootstrap: Option<StateSyncBootstrap>,
    /// The last `seq` the state-sync consumer this registration replaced
    /// emitted, for the tombstone that retires its generation.
    pub replaced_last_seq: Option<u64>,
}

/// Errors from registering a consumer.
#[derive(Debug, thiserror::Error)]
pub enum ConsumerAttachError {
    /// libghostty could not allocate the one-shot `RenderState`.
    #[error("libghostty allocation failed: {0}")]
    Ghostty(String),
    /// Priming the per-consumer reference failed.
    #[error("reference priming failed: {0}")]
    Synth(#[from] crate::grid::CaptureError),
    /// The actor-global sequence cannot represent a post-bootstrap frame.
    #[error("state-sync sequence exhausted")]
    SequenceExhausted,
    /// The registration's owner withdrew before installation completed.
    #[error("consumer registration cancelled")]
    Cancelled,
}

/// Withdraw an exact generation, or fence all interest during serialized
/// whole-client teardown/preparation.
#[derive(Debug)]
pub struct ConsumerDetachRequest {
    /// Identifier whose engine-private consumer entry to remove.
    pub client_id: ClientId,
    /// Exact generation to withdraw. `None` is reserved for a serialized
    /// whole-client fence, never cleanup of an in-flight registration.
    pub generation: Option<(StreamId, BootstrapId)>,
    /// Fired once the entry is gone; dropping the receiver is benign.
    pub reply: oneshot::Sender<()>,
}

/// Own unpublished interest until publication transfers it to its parent lifetime.
/// Drop cancels the actor-owned wait directly, without allocating a teardown
/// request or relying on detach-mailbox capacity.
#[derive(Debug)]
pub struct ConsumerRegistrationGuard {
    cancellation: tokio_util::sync::CancellationToken,
    pending: bool,
}

impl ConsumerRegistrationGuard {
    /// Begin unpublished interest under an existing connection/pump lifetime.
    #[must_use]
    pub fn new(lifetime: &tokio_util::sync::CancellationToken) -> Self {
        Self {
            cancellation: lifetime.child_token(),
            pending: true,
        }
    }

    /// The actor's cancellation observation for this exact registration.
    #[must_use]
    pub fn cancellation(&self) -> tokio_util::sync::CancellationToken {
        self.cancellation.clone()
    }

    /// Publication succeeded; the enclosing connection/pump now owns interest.
    pub fn published(mut self) {
        self.pending = false;
    }
}

impl Drop for ConsumerRegistrationGuard {
    fn drop(&mut self) {
        if !self.pending {
            return;
        }
        self.cancellation.cancel();
    }
}

/// Inbound `FRAME_ACK` for the state-sync loop, forwarded by the runtime
/// (which strips the terminal id). Unknown clients are ignored; no reply.
#[derive(Debug)]
pub struct ConsumerAckRequest {
    /// Identifier whose engine-private dirty cache to evict.
    pub client_id: ClientId,
    /// Logical subscription being acknowledged.
    pub stream_id: StreamId,
    /// Replica generation being acknowledged.
    pub bootstrap_id: BootstrapId,
    /// Cumulative ack `seq`; stale acks are dropped.
    pub seq: u64,
}

/// Request the pane's replay snapshot (ATTACH).
#[derive(Debug)]
pub struct SnapshotRequest {
    /// Scrollback: `None` viewport only, `Some(0)` all, `Some(n)` last `n`.
    pub scrollback: Option<u32>,
    /// Image protocols the receiver can replay; omitted before charging the source budget.
    pub image_protocols: phux_protocol::caps::ImageProtocolSet,
    /// Maximum aggregate snapshot bytes the actor may allocate.
    pub max_bytes: usize,
    /// Maximum frames the caller can still retain for this snapshot.
    pub max_frames: usize,
    /// Negotiated maximum bytes per synthesized bootstrap chunk.
    pub chunk_bytes: usize,
    /// Snapshot plus its raw cut; dropping the receiver is benign.
    pub reply: oneshot::Sender<Result<(SnapshotBytes, u64), crate::grid::CaptureError>>,
}

/// Install an interactive client's default palette; later OSC 10/11
/// queries see it once acknowledged.
#[derive(Debug)]
pub struct SetDefaultColorsRequest {
    /// Outer terminal defaults to install on the canonical emulator.
    pub colors: phux_protocol::caps::TerminalDefaultColors,
    /// Completion acknowledgement.
    pub reply: oneshot::Sender<()>,
}

/// Project the pane's screen (`GET_SCREEN`); read-only.
#[derive(Debug)]
pub struct ScreenRequest {
    /// Wire-local pane id to stamp into the projected `ScreenState`.
    pub pane: u32,
    /// Scrollback: `None`, `Some(0)` all, or `Some(n)` rows.
    pub scrollback: Option<u32>,
    /// Populate [`phux_core::screen::ScreenState::cells`].
    pub cells: bool,
    /// Formatter rendering: `0` none, `1` HTML, `2` VT (others refused).
    pub format: u8,
    /// Reply channel; dropping the receiver is benign.
    pub reply: oneshot::Sender<ScreenReply>,
}

/// Reply to a [`ScreenRequest`]: the projection (render failures ride in
/// `rendered_error`), or [`Self::TooLarge`] when the rendering would exceed
/// the budget and must be refused as `RESOURCE_EXHAUSTED`.
#[derive(Debug)]
pub enum ScreenReply {
    /// The projection, boxed to keep the enum small.
    Projection(Box<phux_core::screen::ScreenState>),
    /// The requested rendering exceeds the per-read budget.
    TooLarge {
        /// The Formatter's measured byte count.
        required_bytes: usize,
        /// The server's per-read budget the request exceeded.
        budget_bytes: usize,
    },
    /// A since-agent read found no record of where the agent started.
    NoAgentStart,
}

/// Read a block of rows as text (`SEARCH`), going back from the newest.
#[derive(Debug)]
pub struct TextRequest {
    /// Rows to skip from the last row of the screen.
    pub up: u32,
    /// [`TextBlock::last`] when `up` was counted, so that rows printed since are
    /// skipped too; 0 when it is counted now.
    pub then: u32,
    /// `None` when the engine failed; dropping the receiver is benign.
    pub reply: oneshot::Sender<Option<TextBlock>>,
}

/// Whole lines that follow one another, as many as one turn of the actor reads.
#[derive(Debug, Default)]
pub struct TextBlock {
    /// The rows, with a newline after each that does not wrap into the next.
    pub text: String,
    /// The byte of `text` where each row begins.
    pub starts: Vec<u32>,
    /// Rows below the block.
    pub up: u32,
    /// The number of the last row now. It grows with each row printed, also when
    /// the history is full.
    pub last: u32,
}

pub use crate::handoff::{ProcessHandoff, UpgradeHandleRequest};

/// Request the pane's live cwd from the kernel.
///
/// Serves `defaults.cwd-inheritance = inherit-focused`. libghostty's
/// `Terminal::pwd` never populates from OSC 7, so it is not used. `None`
/// when there is no PTY, no pid, or the query fails.
#[derive(Debug)]
pub struct PwdRequest {
    /// Reply channel (`None`: no resolvable cwd).
    pub reply: oneshot::Sender<Option<String>>,
}

/// Request the typed process facet (`GET_TERMINAL_STATE`): child and start
/// time, foreground group, cwd, prompt state, and exit. Served after EOF
/// too; unobtainable facts are `None`.
#[derive(Debug)]
pub struct ProcessFacetRequest {
    /// Reply channel; dropping the receiver is benign.
    pub reply: oneshot::Sender<phux_core::process::TerminalProcessState>,
}

#[path = "actor/requests_resize.rs"]
mod resize;
pub use resize::*;

/// The Terminal facet of a [`ResourceHandle`](phux_resource::ResourceHandle).
///
/// `Send + Clone`; obtained only via [`TerminalResource::terminal`], so
/// Terminal-only requests are refused for other kinds at one seam.
#[derive(Debug, Clone)]
pub struct TerminalHandle {
    /// Concrete presentation adaptation without exposing a VT parser.
    pub presentation: crate::Presentation,
    /// Supervisory control.
    pub control: mpsc::Sender<ControlRequest>,
    /// Register a consumer before its bootstrap goes out.
    pub consumer_attach: mpsc::Sender<ConsumerAttachRequest>,
    /// Drop a consumer (detach or EOF cleanup); idempotent.
    pub consumer_detach: mpsc::Sender<ConsumerDetachRequest>,
    /// Inbound `FRAME_ACK`s for this resource.
    pub consumer_ack: mpsc::Sender<ConsumerAckRequest>,
    /// Graceful-upgrade handoff requests.
    pub upgrade: mpsc::Sender<UpgradeHandleRequest>,
    /// Input events, encoded by the actor and written to the PTY.
    pub input: mpsc::Sender<TerminalInput>,
    /// Engine-owned encoding, ordered writes, inline admission and credits.
    pub ordered_input: crate::input::InputPort,
    /// Snapshot requests (ATTACH).
    pub snapshot: mpsc::Sender<SnapshotRequest>,
    /// Actor-serialized native checkpoint capture.
    pub native_bootstrap: mpsc::Sender<NativeBootstrapRequest>,
    /// Actor-serialized transition from staged READY to replay/live delivery.
    pub native_publication: mpsc::Sender<NativePublicationRequest>,
    /// Actor-serialized native history paging.
    pub native_history: mpsc::Sender<NativeHistoryRequest>,
    /// Actor-serialized detach cleanup for retained native cuts.
    pub native_release: mpsc::Sender<NativeReleaseRequest>,
    /// Host-palette updates; the latest reporting client wins.
    pub set_default_colors: mpsc::Sender<SetDefaultColorsRequest>,
    /// Structured screen reads (`GET_SCREEN`).
    pub screen: mpsc::Sender<ScreenRequest>,
    /// Blocks of text (see [`TextRequest`]), served after all else.
    pub text: mpsc::Sender<TextRequest>,
    /// Live cwd reads (see [`PwdRequest`]).
    pub pwd: mpsc::Sender<PwdRequest>,
    /// Process-facet reads (see [`ProcessFacetRequest`]).
    pub process: mpsc::Sender<ProcessFacetRequest>,
    /// Resize requests (see [`ResizeRequest`]).
    pub resize: ResizeSender,
    /// Pane viewport width in cells at construction time.
    pub cols: u16,
    /// Pane viewport height in cells at construction time.
    pub rows: u16,
}

impl phux_resource::ResourceFacet for TerminalHandle {
    const KIND: phux_resource::ResourceKind = phux_resource::ResourceKind::Terminal;
}

impl phux_resource::ResourceOps for TerminalHandle {
    fn retire(&self) -> phux_resource::Delivery {
        let control = self.control.clone();
        Box::pin(async move {
            let _ = control.send(ControlRequest::Retire).await;
        })
    }
}

/// A host resize: authoritative geometry every client resyncs to.
impl phux_resource::companions::Resize for ResizeSender {
    fn resize(&self, (cols, rows): (u16, u16), cell_px: Option<(u16, u16)>) -> bool {
        self.try_send(ResizeRequest {
            cols,
            rows,
            cell_px,
            resync_clients: true,
            resync_only: false,
            resync_for: None,
        })
        .is_ok()
    }
}

/// Lease changes, delivered on the actor's control mailbox.
struct LeaseControl(mpsc::Sender<ControlRequest>);

impl phux_resource::companions::LeaseSink for LeaseControl {
    fn lease_changed(&self, change: phux_resource::LeaseChange) -> phux_resource::Delivery {
        let control = self.0.clone();
        Box::pin(async move {
            let _ = control.send(ControlRequest::LeaseChanged(change)).await;
        })
    }

    fn try_lease_changed(&self, change: phux_resource::LeaseChange) {
        let _ = self.0.try_send(ControlRequest::LeaseChanged(change));
    }
}

/// The Terminal facet of a [`phux_resource::ResourceHandle`].
pub trait TerminalResource {
    /// The Terminal facet.
    ///
    /// # Errors
    ///
    /// [`phux_resource::WrongResourceKind`] when this resource is not a
    /// Terminal.
    fn terminal(&self) -> Result<&TerminalHandle, phux_resource::WrongResourceKind>;
}

impl TerminalResource for phux_resource::ResourceHandle {
    fn terminal(&self) -> Result<&TerminalHandle, phux_resource::WrongResourceKind> {
        self.facet::<TerminalHandle>()
    }
}

impl TerminalHandle {
    /// The resource handle for this facet, with the companions every
    /// Terminal offers: it is sized in cells and has an input lease.
    #[must_use]
    pub fn into_resource(
        self,
        parent: Option<phux_resource::ResourceId>,
        output: tokio::sync::broadcast::Sender<phux_resource::ResourceOutput>,
    ) -> phux_resource::ResourceHandle {
        let resizable = phux_resource::companions::Resizable::new(self.resize.clone());
        let leasable = phux_resource::companions::Leasable::new(LeaseControl(self.control.clone()));
        phux_resource::ResourceHandle::new(parent, output, self)
            .with_companion(resizable)
            .with_companion(leasable)
    }

    /// A facet whose senders are all disconnected (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn detached_for_test(cols: u16, rows: u16) -> Self {
        Self {
            presentation: crate::Presentation::detached(),
            control: mpsc::channel(1).0,
            consumer_attach: mpsc::channel(1).0,
            consumer_detach: mpsc::channel(1).0,
            consumer_ack: mpsc::channel(1).0,
            upgrade: mpsc::channel(1).0,
            input: mpsc::channel(1).0,
            ordered_input: crate::input::InputPort::new(crate::input::DetachedInput::default()),
            snapshot: mpsc::channel(1).0,
            native_bootstrap: mpsc::channel(1).0,
            native_publication: mpsc::channel(1).0,
            native_history: mpsc::channel(1).0,
            native_release: mpsc::channel(1).0,
            set_default_colors: mpsc::channel(1).0,
            screen: mpsc::channel(1).0,
            text: mpsc::channel(1).0,
            pwd: mpsc::channel(1).0,
            process: mpsc::channel(1).0,
            resize: ResizeSender::channel(1).0,
            cols,
            rows,
        }
    }
}
