//! Per-pane Terminal actor.
//!
//! Owns a `libghostty_vt::Terminal`, a `portable_pty` master, and per-pane
//! input encoders, and runs a `select!` loop forwarding PTY output to
//! clients and client input to the PTY. `Terminal` is `!Send`, so the actor
//! runs via `spawn_local` on the server's `LocalSet` and is
//! reached only through `Send` channel handles ([`TerminalHandle`]). The
//! writer's half is one thread per pane. Quiet readers share one poller;
//! a pane that is producing output gets its own reader until it goes quiet.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use bytes::Bytes;
use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::report::SizeReportSize;
use phux_protocol::ClientId;
use phux_protocol::wire::frame::{
    AgentEvent, ControlAction, FrameKind, ResourceLifecycle, TerminalSignal,
};
use portable_pty::{CommandBuilder, PtySize};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, trace, warn};

use crate::TerminalInput;
use crate::agent_detect::{AgentDetectEvent, AgentDetector, DetectOutcome};
use crate::grid::{ConsumerReference, SnapshotBytes, SnapshotSynthesizer};
use crate::input::paste::PasteOutcome;
use crate::input::{
    InputEncoderSnapshot, PerTerminalFocusEncoder, PerTerminalKeyEncoder, PerTerminalMouseEncoder,
    PerTerminalPasteEncoder,
};
use phux_resource::mailbox::Outbound;
use phux_resource::{ResourceCore, ResourceHandle, ResourceKind};

/// Depth of the supervisory control mailbox.
const CONTROL_MAILBOX: usize = 64;

mod agent_start;
mod ask_marker;
mod canonical;
mod construct;
mod consumers;
mod echo;
mod effects;
mod events;
pub mod fast_pty;
mod fd_shrink;
pub(crate) mod goes_on;
mod hangup;
mod io;
mod keep;
mod leave;
mod native;
mod osc_scan;
mod pack;
#[cfg(target_os = "linux")]
mod pane_scope;
mod park;
mod process;
mod process_facet;
mod program_resume;
pub mod program_status;
mod pty_adopt;
#[cfg(any(test, feature = "test-support"))]
mod pty_fixture;
mod publication;
pub mod requests;
mod resume;
mod run_loop;
pub mod spawn;
mod sync;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests_lifecycle;
#[cfg(test)]
mod tests_resize;
#[cfg(test)]
mod tests_state_sync;
mod typed;
#[cfg(any(test, feature = "test-support"))]
pub mod typing_fixture;
mod unfinished;

use ask_marker::AskMarker;
pub(crate) use ask_marker::plain_title;
use canonical::*;
use hangup::HangupPolicy;

pub use phux_resource::RESIZE_RESYNC_DEBOUNCE;
pub use phux_resource::replication::{
    DEFAULT_TICK_INTERVAL, MIN_TICK_INTERVAL, TICK_RESET_DEADBAND,
};
pub use phux_terminal_api::input::{DirectWrite, LaneAhead};
pub use requests::*;
pub use spawn::*;
use sync::ConsumerSyncState;

/// Line half of [`DEFAULT_SCROLLBACK`]: a tmux-style mid-range value.
const DEFAULT_MAX_SCROLLBACK: u32 = 10_000;

/// Scrollback bounds for the no-config constructors; the runtime passes the
/// configured `defaults.history-limit`/`history-bytes`.
const DEFAULT_SCROLLBACK: phux_config_core::limits::ScrollbackLimits =
    phux_config_core::limits::ScrollbackLimits::new(
        DEFAULT_MAX_SCROLLBACK,
        phux_config_core::limits::DEFAULT_HISTORY_BYTES,
    );

/// Fallback cell size in pixels until a client reports real metrics, so
/// `TIOCGWINSZ` and `CSI 14 t` never report `0x0` (pixel probes such as
/// `kitten icat` refuse that).
const DEFAULT_CELL_PX: (u16, u16) = (8, 16);

/// Maximum native history cuts retained per terminal (a hard memory bound;
/// the release contract exercises eight clients).
const MAX_NATIVE_HISTORY_CLIENTS: usize = 8;
const MAX_NATIVE_REPLAY_BYTES: usize = 4 * 1024 * 1024;

/// Max ready PTY chunks coalesced into one `vt_write` + broadcast per pump
/// wakeup, so an unbroken stream cannot monopolize the loop.
const MAX_PTY_COALESCE: usize = 64;

/// Byte cap on one coalesced `vt_write`: each is a synchronous parse that
/// blocks the loop, so this bounds how long a queued keystroke waits. The
/// parser is streaming, so splitting here loses nothing.
pub(crate) const MAX_PTY_COALESCE_BYTES: usize = 48 * 1024;

/// Join PTY chunks into one payload, the copy a full actor burst performs.
///
/// The instruction-count guard measures this. Production ingest goes through
/// the actor, which stops before a chunk would cross [`MAX_PTY_COALESCE_BYTES`].
#[doc(hidden)]
#[allow(unreachable_pub, reason = "the icount bench crate is the caller")]
#[must_use]
pub fn icount_join_pty_burst(chunks: Vec<Bytes>) -> Bytes {
    run_loop::icount_join_pty_burst(chunks)
}

/// Max inline input events drained per wakeup, bounding one pathological
/// batch (an expanded paste).
const MAX_INPUT_COALESCE: usize = 16;

/// Grace a PTY child gets after `SIGHUP` on teardown before `SIGKILL`: long
/// enough for an agent to persist its transcript, short enough for snappy
/// close.
const PANE_KILL_GRACE: std::time::Duration = std::time::Duration::from_millis(500);
const PANE_KILL_POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// Ceiling on reaping the child after `SIGHUP`/`SIGKILL` and on joining
/// each bridge thread. Reached only when something already went wrong; the
/// alternative (a blocking `waitpid` or `join`) would freeze every pane on
/// the runtime.
///
/// Expiry leaks boundedly: the child goes to a detached reaper thread (phux
/// has no `SIGCHLD` handler), and a late bridge thread is detached until its
/// descriptor closes.
const PANE_KILL_REAP_BUDGET: std::time::Duration = std::time::Duration::from_millis(500);
const NATIVE_HISTORY_TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a history cursor sits untouched before a viewer that finds the
/// pane full may expire it early to take its slot.
const NATIVE_EVICT_IDLE: std::time::Duration = std::time::Duration::from_secs(2);
const NATIVE_CAPTURE_LIFETIME: std::time::Duration = std::time::Duration::from_secs(30);
/// The Terminal engine: one per-pane actor.
///
/// Owns the `Terminal`, the PTY, the input encoders, and a [`ResourceCore`], serving [`ResourceHandle`]
/// and [`TerminalHandle`]. Shared pieces sit in `RefCell`s so each `select!`
/// arm can borrow what it needs.
#[allow(
    clippy::struct_excessive_bools,
    reason = "DEC mode bits and internal state flags are independent; collapsing them would obscure individual semantics"
)]
pub struct TerminalActor {
    terminal: RefCell<CanonicalTerminal>,
    /// Nothing changed in it since it was copied for an upgrade.
    copied: Cell<bool>,
    synth: RefCell<SnapshotSynthesizer<'static>>,
    /// Set on every canonical mutation, cleared by each `tick_emit`; lets an
    /// idle pane skip the per-consumer walk. Self-owned because libghostty's
    /// dirty bits are consumed by any `RenderState::update`.
    terminal_dirty_since_tick: bool,
    /// Backing-agnostic half: output sequence and broadcast, event fan-out,
    /// lifecycle, control mailbox.
    core: ResourceCore,
    process: process::TerminalProcess,
    snapshot_rx: mpsc::Receiver<SnapshotRequest>,
    native_requests: NativeRequestReceivers,
    publication: publication::PublicationOwner,
    set_default_colors_rx: mpsc::Receiver<SetDefaultColorsRequest>,
    screen_rx: mpsc::Receiver<ScreenRequest>,
    text_rx: mpsc::Receiver<TextRequest>,
    upgrade_rx: mpsc::Receiver<UpgradeHandleRequest>,
    leave: leave::Leave,
    unfinished: unfinished::Unfinished,
    /// Supervisory control.
    control_rx: mpsc::Receiver<ControlRequest>,
    /// Requests addressed to the agent running here.
    agent_parent_rx: mpsc::Receiver<phux_agent_session::parent::AgentParentRequest>,
    pwd_rx: mpsc::Receiver<PwdRequest>,
    process_rx: mpsc::Receiver<ProcessFacetRequest>,
    resize_rx: ResizeReceiver,
    consumer_attach_rx: mpsc::Receiver<ConsumerAttachRequest>,
    consumer_detach_rx: mpsc::Receiver<ConsumerDetachRequest>,
    /// Per-consumer `FRAME_ACK` channel.
    consumer_ack_rx: mpsc::Receiver<ConsumerAckRequest>,
    /// Chunks drained behind the first one of a PTY burst, reused across
    /// bursts so coalescing sizes its one join allocation exactly.
    pty_burst: Vec<Bytes>,
    /// Sink for agent events sourced from the PTY stream, set by
    /// the runtime's spawn path and drained into the event journal.
    /// Non-blocking: a full sink drops and counts, for a `source_gap`.
    event_sink: Option<phux_resource::event_sink::EventSink>,
    /// Last OSC 0/2 title, for `title_changed`. Refreshed on every chunk even
    /// if unwatched: the detector reads it.
    last_title: String,
    /// Latest OSC 9;4 report as `4;<state>;<percent>`, for detection.
    last_progress: String,
    /// OSC 7501 records belong to the terminal, independently of its screens.
    program_status: program_status::ProgramStatus,
    /// Latest-state publication coalesces bursts without dropping a clear.
    program_status_sink: Option<watch::Sender<Vec<program_status::Record>>>,
    /// The OSC 7501 `resume=` token, kept out of the records above.
    resume: resume::Resume,
    /// OSC 7577 program resume. The token stays in this scanner, never in a record.
    program_resume: program_resume::ProgramResumeScan,
    /// The OSC 1337 `phux_icon` scan, and a change from it the agent-state
    /// sink has not taken yet.
    icon: osc_scan::IconScan,
    icon_owed: Option<osc_scan::IconChange>,
    /// OSC 9 / OSC 777 notifications, for the server to map onto notes.
    program_note_sink: Option<watch::Sender<Option<phux_terminal_api::agent_detect::ProgramNote>>>,
    /// `[restore] scrollback`; `None` when off.
    keep: Option<keep::Keep>,
    /// Whether history is left to pack, and when.
    packing: pack::Packing,
    /// Agent-state detector, built in [`Self::run`] for PTY-backed
    /// actors with a sink and rules.
    agent_detect: Option<crate::agent_detect::AgentDetector>,
    /// Detector output sink, drained by `runtime::connections::spawn_agent_state_drain`.
    agent_state_sink: Option<mpsc::Sender<AgentDetectEvent>>,
    /// "Does this pane own a live `AgentSession` child?",
    /// handed to the detector when [`Self::run`] builds it.
    live_session_probe: Option<phux_terminal_api::agent_detect::LiveSessionProbe>,
    /// The bound `AgentSession` child's producer channel. With one bound, a
    /// hook report is appended to its stream; a closed channel
    /// behaves like no child.
    agent_session_append: Option<mpsc::Sender<phux_agent_session::session::AppendRequest>>,
    /// Grid-mutation flag for the detector's slower tick; distinct from
    /// `terminal_dirty_since_tick`, which `tick_emit` clears far more often.
    agent_dirty_since_detect: bool,
    /// The detector has sampled the pane since its first output. A list
    /// names a new pane by what runs in it, so the occupant is read with
    /// the first output rather than at the first tick (`TICK_UNIDENTIFIED`).
    occupant_sampled: bool,
    /// Where the current agent's output starts (`phux snapshot --since-agent`).
    agent_start: Option<agent_start::AgentStart>,
    typed: typed::Typed,
    /// Rows printed between the parts of a search.
    row_count: crate::grid::RowCount,
    /// Last `phux-ask` title marker, an edge filter so a stable title does
    /// not report per chunk. Changes go out as
    /// [`AgentDetectEvent::AskSentinel`]; [`phux_agent_session::asked`] ranks them.
    last_ask: Option<AskMarker>,
    /// An ask edge a full sink refused; retried on the next chunk (parsing
    /// only reruns on a title change).
    ask_retry_owed: bool,
    /// In an output burst: `dirty` emitted, no `idle` yet.
    in_output_burst: bool,
    /// PTY output arrived since the last idle check (independent of the
    /// state-sync mutation flag).
    output_since_idle_tick: bool,
    /// Last known cwd, for `CwdChanged`. Seeded from the child at build,
    /// re-queried at OSC 133 prompts and on output idle.
    last_known_cwd: RefCell<String>,
    /// Whether the cwd has been announced; the first observation always
    /// emits, so late consumers learn the starting directory.
    cwd_announced: Cell<bool>,
    /// Shell-integration effects the engine's callbacks queued during the
    /// current write, drained in stream order after it.
    effects: effects::PendingEffects,
    cols: u16,
    rows: u16,
    /// Cell size in pixels for winsize and XTWINOPS; never zero. Updated by
    /// resizes that carry pixel metrics, kept by those that do not.
    cell_px: (u16, u16),
    /// Geometry shared with libghostty's `on_size` callback, which answers
    /// XTWINOPS queries inside `vt_write`.
    size_report: Rc<Cell<SizeReportSize>>,
}

impl std::fmt::Debug for TerminalActor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalActor")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("has_pty", &self.process.pty.is_some())
            .finish_non_exhaustive()
    }
}

mod actor_types;
pub use actor_types::*;
// Named so it outranks the api crate's same-named error that
// `requests::*` glob-imports; this crate's actors fail with this one.
pub use actor_types::TerminalActorError;
