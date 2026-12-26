//! Owned engine inputs, outcomes, configuration, and query results.

#[cfg(all(doc, feature = "engine"))]
use super::EngineHandle;
#[cfg(feature = "engine")]
use super::HistoryStatus;
use super::{
    AgentEvent, BootstrapLimits, BootstrapProfile, CloseReason, HistoryCacheConfig, KernelEffect,
    KernelError, KernelStatus, ResourceId,
};
use phux_client_core::session::{AgentSessionDeclaration, KernelInput};
#[cfg(feature = "engine")]
use phux_protocol::BootstrapStreamProfile;
use phux_protocol::wire::frame::FrameKind;

/// What the control plane hands to the engine owner.
#[derive(Debug)]
pub(crate) enum EngineEvent {
    /// A decoded bootstrap, output, or history frame.
    Stream(FrameKind),
    /// `ATTACHED`: the aggregate attach and its terminal inventory.
    AttachStarted {
        attach_id: u32,
        terminals: Vec<ResourceId>,
    },
    /// `ATTACH_READY`.
    AttachReady { attach_id: u32 },
    /// `RESOURCE_CLOSED`, or a close inferred from a topology that no
    /// longer lists the terminal.
    Closed {
        terminal_id: ResourceId,
        exit_status: Option<i32>,
        signal: Option<i32>,
        reason: CloseReason,
    },
    /// One subscribed `EVENT` scoped to a terminal.
    Agent {
        terminal_id: ResourceId,
        event: AgentEvent,
    },
    /// An `AgentSession` resource the attach snapshot declared.
    AgentSessionDeclared {
        terminal_id: ResourceId,
        parent: Option<ResourceId>,
        provider: Option<String>,
        native_id: Option<String>,
        state: Option<String>,
    },
}

impl EngineEvent {
    /// A close the control plane inferred (a pane the same snapshot view
    /// listed before and no longer lists) rather than received.
    #[must_use]
    pub(crate) const fn closed_unknown(terminal_id: ResourceId) -> Self {
        Self::Closed {
            terminal_id,
            exit_status: None,
            signal: None,
            reason: CloseReason::Unknown,
        }
    }

    pub(super) fn input(&self) -> Option<KernelInput<'_>> {
        let input = match self {
            Self::Stream(frame) => return KernelInput::from_stream_frame(frame),
            Self::AttachStarted {
                attach_id,
                terminals,
            } => KernelInput::AttachStarted {
                attach_id: *attach_id,
                terminals,
            },
            Self::AttachReady { attach_id } => KernelInput::AttachReady {
                attach_id: *attach_id,
            },
            Self::Closed {
                terminal_id,
                exit_status,
                signal,
                reason,
            } => KernelInput::ResourceClosed {
                terminal_id,
                exit_status: *exit_status,
                signal: *signal,
                reason: *reason,
            },
            Self::Agent { terminal_id, event } => KernelInput::Event { terminal_id, event },
            Self::AgentSessionDeclared {
                terminal_id,
                parent,
                provider,
                native_id,
                state,
            } => KernelInput::AgentSessionDeclared(AgentSessionDeclaration {
                terminal_id,
                parent: parent.as_ref(),
                provider: provider.as_deref(),
                native_id: native_id.as_deref(),
                state: state.as_deref(),
            }),
        };
        Some(input)
    }
}

/// A kernel refusal classified by protocol semantics rather than display text.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineApplyError {
    /// A stale, retired, or duplicate generation
    /// ([`KernelError::is_benign_generation`]). The frame is rejected but the
    /// connection and current replica remain valid.
    #[error("{0}")]
    InvalidState(String),
    /// Any other kernel refusal means the peer violated the active session
    /// contract and the connection must be replaced.
    #[error("{0}")]
    Protocol(String),
}

impl EngineApplyError {
    pub(super) fn from_kernel<E: std::fmt::Display>(error: &KernelError<E>) -> Self {
        let message = error.to_string();
        if error.is_benign_generation() {
            Self::InvalidState(message)
        } else {
            Self::Protocol(message)
        }
    }
}

/// Declarative effects plus any typed refusal produced by one engine event.
///
/// Effects are handed back even when the update failed: a codec error can
/// require an acknowledgement and a resync in the same outcome, and
/// dropping them would break the kernel contract.
#[derive(Debug, Default)]
pub struct EngineOutcome {
    /// The kernel effects this event produced.
    pub effects: Vec<KernelEffect>,
    /// The kernel's typed refusal, if any.
    pub error: Option<EngineApplyError>,
    /// Documents this event published into the publication table, as
    /// `(resource, generation)` in publish order. The owner thread takes
    /// each [`KernelEffect::Document`] out of `effects` to publish it, so
    /// with the engine none reaches the control plane.
    pub documents: Vec<(ResourceId, u64)>,
}

impl EngineOutcome {
    /// Whether an effect asked for a fresh bootstrap.
    #[must_use]
    pub(crate) fn resync_required(&self) -> bool {
        self.effects.iter().any(|effect| {
            matches!(
                effect,
                KernelEffect::Status(KernelStatus::ResyncRequired { .. })
            )
        })
    }
}

/// A viewport scroll a consumer asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// The top of the scrollback.
    Top,
    /// The live tail.
    Bottom,
    /// Relative rows; negative scrolls toward the top.
    Delta(i64),
    /// An absolute row offset from the top of the scrollable area.
    Row(u64),
    /// Put the `n`th shell prompt (OSC 133) above (negative) or below
    /// (positive) the viewport's top row at the top, as Ghostty's
    /// `jump_to_prompt` does; a prompt in the active area follows the tail.
    /// Without that many prompts, the farthest one found is used; with none,
    /// the viewport stays put.
    Prompt(i64),
}

/// One document coordinate accepted by the owner thread.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineDocumentPoint {
    /// `0` history, `1` viewport, `2` active screen.
    pub space: u32,
    /// Column.
    pub column: u16,
    /// Row in the selected space.
    pub row: u32,
}

/// Owned facts about one published replica.
#[cfg(feature = "engine")]
#[derive(Debug, Clone)]
pub struct ReplicaInfo {
    /// Negotiated payload profile for this generation.
    pub profile: BootstrapStreamProfile,
    /// Logical stream.
    pub stream_id: u64,
    /// Bootstrap generation.
    pub bootstrap_id: u64,
    /// Highest applied live sequence.
    pub last_seq: u64,
    /// Progressive history state, when enabled.
    pub history: Option<HistoryStatus>,
    /// Whether the terminal accepts input now, as [`EngineHandle::input_ready`]
    /// answers, read in the same owner turn so a consumer validating a
    /// presentation needs one round trip, not two.
    pub input_ready: bool,
}

/// Where a replica's shell is in its OSC 133 prompt cycle, read from the
/// replica's own marks rather than from events, so it survives a reconnect
/// and an attach while a command already runs.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplicaPrompt {
    /// The cursor sits on a prompt or input row: the shell reads a command
    /// line.
    AtPrompt,
    /// Prompt marks exist, but the cursor is off them: a command has the
    /// screen.
    Running,
    /// No marks, the alternate screen, or no replica: shell integration is
    /// off or unknowable here.
    Unknown,
}

/// Mouse tracking mode, with a stable numeric vocabulary.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseMode {
    /// Tracking disabled.
    None,
    /// X10 press tracking.
    X10,
    /// Normal press/release tracking.
    Normal,
    /// Button-motion tracking.
    Button,
    /// Any-motion tracking.
    Any,
}

/// A search result represented by owner-thread document-anchor handles.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    /// Start anchor.
    pub start: u64,
    /// End anchor.
    pub end: u64,
}

/// The most matches one search registers; each match holds two anchors.
#[cfg(feature = "engine")]
pub const SEARCH_MATCH_LIMIT: usize = 4096;

/// One bounded search: its matches and whether a bound hid more.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResults {
    /// Matches in document order.
    pub matches: Vec<SearchMatch>,
    /// The requested bound, [`SEARCH_MATCH_LIMIT`], or the replica's anchor
    /// budget hid at least one more match.
    pub truncated: bool,
}

/// Provider-owned pointer gesture input. Positions and geometry share units.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy)]
pub struct SelectionGestureEvent {
    /// 0 press, 1 drag, 2 release.
    pub phase: u32,
    /// 1, 2, or 3 for a press.
    pub clicks: u32,
    /// Existing gesture handle for drag/release.
    pub handle: u64,
    /// Viewport column.
    pub column: u16,
    /// Rectangular selection.
    pub rectangle: bool,
    /// Viewport row.
    pub row: u32,
    /// Surface x.
    pub x: f64,
    /// Surface y.
    pub y: f64,
    /// Surface columns.
    pub columns: u32,
    /// Cell width.
    pub cell_width: u32,
    /// Screen height.
    pub screen_height: u32,
    /// Left padding.
    pub padding_left: u32,
}

/// Pointer gesture output.
#[cfg(feature = "engine")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionGestureResult {
    /// Runtime gesture handle.
    pub handle: u64,
    /// Start anchor; zero means no current range.
    pub start: u64,
    /// End anchor; zero means no current range.
    pub end: u64,
}

/// Why an engine request failed.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The owner thread is gone; the runtime is unusable.
    #[error("the engine owner thread stopped")]
    Stopped,
    /// The requested terminal has no available replica to project.
    #[error("no projection for this terminal")]
    ProjectionUnavailable,
    /// An asynchronous view intent belongs to a retired owner or generation.
    #[error("the original view source was retired")]
    StaleViewSource,
    /// The owner thread could not be spawned.
    #[error("could not start the engine owner thread: {0}")]
    Spawn(std::io::Error),
    /// The engine refused a render or a viewport operation.
    #[error("engine: {0}")]
    Engine(String),
    /// A document-anchor handle no longer resolves: it was released, its
    /// history row was evicted, or a new replica generation invalidated it.
    #[error("engine: {0}")]
    AnchorUnavailable(String),
}

/// The complete result of a bounded selection copy.
#[cfg(feature = "engine")]
pub use phux_client_core::engine::BoundedSelectionText;

/// Client-side terminal colours: palette entries 0..=15, optionally
/// 16..=255, plus the default foreground, background, and cursor, each `[r, g, b]`.
///
/// Installed as engine *defaults* on every replica, so an application's OSC
/// 4 / 10 / 11 / 12 still override them and OSC 104 / 110 / 111 / 112 revert
/// to the theme. The mapping from a theme's semantic colours to these slots
/// is fixed by ADR-0157 decision 4 (`phux_config::theme::ANSI16_KEYS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalTheme {
    /// Palette entries 0..=15.
    pub ansi16: [[u8; 3]; 16],
    /// Generate palette entries 16..=255 from this theme
    /// (`phux_design::extended`); the xterm cube and ramp when false.
    pub extended: bool,
    /// Default foreground.
    pub foreground: [u8; 3],
    /// Default background.
    pub background: [u8; 3],
    /// Default cursor colour.
    pub cursor: [u8; 3],
}

/// As the engine takes them.
#[cfg(feature = "engine")]
impl From<&TerminalTheme> for phux_client_core::engine::ghostty::TerminalTheme {
    fn from(theme: &TerminalTheme) -> Self {
        let rgb = |[r, g, b]: [u8; 3]| libghostty_vt::color::Rgb { r, g, b };
        Self {
            ansi16: theme.ansi16.map(rgb),
            extended: theme.extended.then(|| extended(theme).map(rgb)),
            foreground: rgb(theme.foreground),
            background: rgb(theme.background),
            cursor: rgb(theme.cursor),
        }
    }
}

/// Palette entries 16..=255 generated from `theme`'s ground, text and ANSI
/// colours, oriented so 16 stays on the dark end even on a light theme.
#[cfg(feature = "engine")]
fn extended(theme: &TerminalTheme) -> [[u8; 3]; 240] {
    let rgb8 = |[r, g, b]: [u8; 3]| phux_design::Rgb8 { r, g, b };
    phux_design::extended(
        rgb8(theme.background),
        rgb8(theme.foreground),
        theme.ansi16.map(rgb8),
        true,
    )
    .map(|c| [c.r, c.g, c.b])
}

/// What the owner thread needs to build its kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// The bootstrap profile `HELLO_OK` selected.
    pub profile: BootstrapProfile,
    /// The payload limits `HELLO_OK` selected.
    pub limits: BootstrapLimits,
    /// The scrollback depth the attach requested; bounds the default history cache.
    pub scrollback_lines: u32,
    /// An exact binding-supplied history policy, when present.
    pub history: Option<HistoryCacheConfig>,
    /// Whether `HELLO` offered `LAG_SCREENS`: the kernel then admits a
    /// state-sync generation on a native stream.
    pub lag_screens: bool,
}

impl EngineConfig {
    pub(crate) fn history(&self) -> HistoryCacheConfig {
        self.history.unwrap_or_else(|| HistoryCacheConfig {
            max_materialized_rows: self.scrollback_lines as usize,
            request_max_bytes: self.limits.max_history_page_bytes(),
            request_max_rows: self.scrollback_lines,
            ..HistoryCacheConfig::default()
        })
    }
}
