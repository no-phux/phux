//! API-owned request and reply types the Terminal engine serves, and the
//! [`TerminalHandle`] facet. Backing-agnostic channels live in
//! `phux_resource` and are re-exported here.

use crate::TerminalInput;
pub use crate::factory::TerminalActorError;
use crate::grid::SnapshotBytes;
use tokio::sync::{mpsc, oneshot};

pub use crate::mailbox::ControlRequest;
pub use phux_resource::{DEFAULT_OUTPUT_BROADCAST, ResourceOutput};

/// Bounded input admission credits and PTY writer handoff.
#[path = "actor/requests_input.rs"]
pub mod input;
pub use crate::input::{DirectWrite, LaneAhead};
pub use input::{
    DEFAULT_INPUT_MAILBOX, INPUT_CREDITS, InputCredit, InputCreditPool, PTY_WRITER_QUEUE, Turn,
};
pub use input::{EncodedInputRequest, WriteCompletion, WriteCompletionSink, echo_probe_for};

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

pub use phux_protocol::search::TextBlock;

pub use crate::handoff::{ProcessHandoff, UpgradeHandleRequest};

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
    /// Supervisory control.
    pub control: mpsc::Sender<ControlRequest>,
    /// Graceful-upgrade handoff requests.
    pub upgrade: mpsc::Sender<UpgradeHandleRequest>,
    /// Input events, encoded by the actor and written to the PTY.
    pub input: mpsc::Sender<TerminalInput>,
    /// Engine-owned encoding, ordered writes, inline admission and credits.
    pub ordered_input: crate::input::InputPort,
    /// Snapshot requests (ATTACH).
    pub snapshot: mpsc::Sender<SnapshotRequest>,
    /// Host-palette updates; the latest reporting client wins.
    pub set_default_colors: mpsc::Sender<SetDefaultColorsRequest>,
    /// Structured screen reads (`GET_SCREEN`).
    pub screen: mpsc::Sender<ScreenRequest>,
    /// Blocks of text (see [`TextRequest`]), served after all else.
    pub text: mpsc::Sender<TextRequest>,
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
    /// A facet whose senders are all disconnected (tests).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn detached_for_test(cols: u16, rows: u16) -> Self {
        Self {
            control: mpsc::channel(1).0,
            upgrade: mpsc::channel(1).0,
            input: mpsc::channel(1).0,
            ordered_input: crate::input::InputPort::new(crate::input::DetachedInput::default()),
            snapshot: mpsc::channel(1).0,
            set_default_colors: mpsc::channel(1).0,
            screen: mpsc::channel(1).0,
            text: mpsc::channel(1).0,
            process: mpsc::channel(1).0,
            resize: ResizeSender::channel().0,
            cols,
            rows,
        }
    }
}
