//! The web connection over the shared synchronous client kernel.
//!
//! A [`Connection`] is one attach: one wire connection showing one server
//! session's terminals. The session is the server's record; this type is the
//! browser's view of it.
//!
//! Transport framing stays here; replica lifecycle, generation validation,
//! ordering, READY fences, and input eligibility stay in `phux-client-core`.

use std::collections::HashMap;
use std::rc::Rc;

use crate::panes::{Axis, Layout, PaneRect};
use crate::vt::{Grid, NativeCodecError, NativeDecoder, Terminal, Vt};
use bytes::{Bytes, BytesMut};
use phux_client_core::engine::{
    BootstrapProgress, CanonicalGeometry, EngineAdapter, EngineDamage, EngineEffect,
    EngineEffectBuffer, EngineStatus, HistoryApplyOutcome,
};
use phux_client_core::handshake::{HelloOkError, validate_hello_ok};
use phux_client_core::history::HistoryCacheConfig;
use phux_client_core::session::{
    AgentSessionDeclaration, EffectBuffer, InputEligibility, KernelAction, KernelEffect,
    KernelInput, KernelSend, KernelStatus, SessionKernel,
};
use phux_protocol::caps::{
    BootstrapCapabilities, BootstrapLimits, BootstrapProfile, BootstrapProfileKind,
    BootstrapProfileSet, BootstrapStreamProfile, ClientCapabilities, EngineCodec, EngineFeatureSet,
    ImageProtocolSet, ServerFeature, ServerFeatureExt,
};
use phux_protocol::ids::{GroupId, OperationId, ResourceId, SessionKey};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::KeyEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{
    AgentEvent, AttachTarget, Command, CommandResult, CommandValue, ErrorCode, FrameKind,
    OrgFilter, OrganizationPage, PathQueryResult, PathResults, SpawnResult, TerminateMode,
    ViewportInfo,
};
use phux_protocol::{PROTOCOL_VERSION, ResourceKind, Version};

pub mod approvals;
mod attach;
mod documents;
mod engine;
mod frames;
pub(crate) mod input_delivery;
mod pane_replies;
mod panes;
mod path_query;
mod resources;
mod switch;
mod view;
mod view_only;

pub use attach::AttachPreference;
use attach::Discovery;
pub use documents::WebDocument;
use engine::WebEngine;
pub use switch::{MISSING_SESSION, SessionPin, SwitchNews, is_missing_session};

const HISTORY_LINES: u32 = 5_000;
/// Staged READY prefix and parser-continuation bound, as native clients use.
const NATIVE_DECODER_LIMIT: usize = 64 * 1024 * 1024;

/// The capability set phux-web advertises in `HELLO`.
///
/// Synthesized compatibility remains unconditional. The official snapshot
/// codec (`LibghosttySnapshotV1`) is added only after the loaded engine
/// decoded a snapshot through the browser's reader at load.
#[must_use]
pub fn client_caps(vt: &Vt) -> ClientCapabilities {
    let mut bootstrap = synthesized_bootstrap_caps();
    if vt.native_snapshot_available() {
        bootstrap = bootstrap.with_native(
            EngineCodec::LibghosttySnapshotV1,
            EngineFeatureSet::required_native(),
        );
    }
    ClientCapabilities::new()
        .with_image_protocols(ImageProtocolSet::new())
        .with_layers(phux_protocol::caps::LayerSet::all())
        .with_credential_approvals(true)
        .with_bootstrap(bootstrap)
        .with_resource_kinds(WEB_RESOURCE_KINDS)
}

fn synthesized_bootstrap_caps() -> BootstrapCapabilities {
    BootstrapCapabilities::new().with_profiles(BootstrapProfileSet::with(&[
        BootstrapProfileKind::SynthesizedVtRaw,
        BootstrapProfileKind::SynthesizedVtStateSync,
    ]))
}

fn synthesized_client_caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_layers(phux_protocol::caps::LayerSet::all())
        .with_credential_approvals(true)
        .with_image_protocols(ImageProtocolSet::new())
        .with_bootstrap(synthesized_bootstrap_caps())
        .with_resource_kinds(WEB_RESOURCE_KINDS)
}

/// The web client draws terminals, agent badges, and every document kind
/// it decodes (trees, surfaces and typed documents), so the server streams
/// it those.
const WEB_RESOURCE_KINDS: phux_protocol::caps::ResourceKindSet =
    phux_protocol::caps::ResourceKindSet::with(&[
        ResourceKind::Terminal,
        ResourceKind::AgentSession,
        ResourceKind::AccessibilityTree,
        ResourceKind::PixelSurface,
        ResourceKind::Document,
    ]);

/// Leads every failure message for a protocol-major refusal, so a redial
/// loop that sees only the message can tell it from a transient loss.
pub const VERSION_REFUSAL: &str = "incompatible server protocol";

/// Whether a connection failure `message` is a protocol-major refusal.
#[must_use]
pub fn is_version_refusal(message: &str) -> bool {
    message.starts_with(VERSION_REFUSAL)
}

/// One `AgentSession` resource projected for the pane on screen: the badge
/// the DOM shows beside the canvas. Provider and state come from the kernel,
/// which folds the attach snapshot's facet and every stream record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentBadge {
    pub id: ResourceId,
    /// The terminal the session is bound to, when the server reported one.
    pub parent: Option<ResourceId>,
    /// Provider name, for example `claude`; empty until something names one.
    pub provider: String,
    /// Derived lifecycle state word (`working`, `blocked`, `done`, `idle`,
    /// `ended`, or `unknown`).
    pub state: String,
}

/// How a pane's process ended, from its exit event: what makes an agent's
/// badge `failed` (a nonzero code or a signal) rather than `done`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneExit {
    /// The process exit code, when it exited on its own.
    pub code: Option<i32>,
    /// The terminating signal, when one killed it.
    pub signal: Option<i32>,
}

/// The result of handling one incoming frame.
#[derive(Default)]
pub struct Outcome {
    /// Encoded frames for the browser transport to send.
    pub send: Vec<Vec<u8>>,
    /// A published replica changed and should be repainted.
    pub render: bool,
    /// The set of agent badges changed.
    pub badges: bool,
    /// Whether the focused terminal's program rang the bell (BEL).
    pub bell: bool,
    /// Pane inventory, focus, pending operation, or an actionable refusal changed.
    pub panes: bool,
    /// Pending approval records or a decision's confirmation changed.
    pub approvals: bool,
    /// Fatal protocol/kernel failure; the transport must close.
    pub fatal: Option<String>,
}

/// An explicit kill in flight. Against an `ORGANIZATION` server it first
/// reads the session's page to learn the target's current activation.
struct PendingKill {
    request_id: u32,
    target: ResourceId,
    phase: KillPhase,
}

#[derive(Clone, Copy)]
enum KillPhase {
    Resolving(SessionKey),
    Terminate(OperationId),
    Legacy,
}

struct PendingSplit {
    request_id: u32,
    target: ResourceId,
    axis: Axis,
    resource: Option<ResourceId>,
    acknowledged: bool,
}

/// One attach connection whose terminal replicas are owned by [`SessionKernel`].
pub struct Connection {
    approvals: approvals::ApprovalWatch,
    vt: Rc<Vt>,
    blank: Terminal,
    offered_caps: ClientCapabilities,
    kernel: Option<SessionKernel<WebEngine>>,
    input_delivery: Rc<std::cell::RefCell<input_delivery::InputDelivery>>,
    input_server_id: Option<Vec<u8>>,
    acknowledged_input: bool,
    effects: EffectBuffer,
    cols: u16,
    rows: u16,
    /// The pixel size of one cell as the client draws it, when known.
    cell_px: Option<(u16, u16)>,
    focused_terminal: Option<ResourceId>,
    terminal_order: Vec<ResourceId>,
    /// How each exited terminal ended, for its agents' badges.
    exits: HashMap<ResourceId, PaneExit>,
    /// Document resources: read-only tiles after the terminals.
    documents: HashMap<ResourceId, WebDocument>,
    document_order: Vec<ResourceId>,
    bootstrap_limits: Option<BootstrapLimits>,
    selected_profile: Option<BootstrapProfile>,
    /// The server's protocol from `HELLO_OK`: same major, any minor/patch.
    server_protocol: Option<Version>,
    path_query_supported: bool,
    path_request_id: u32,
    path_pending: Option<u32>,
    path_target: Option<ResourceId>,
    path_results: Option<PathResults>,
    path_error: Option<String>,
    failed: bool,
    /// No redial can succeed: the server refused this client's protocol
    /// major, or ended the connection's authorization (a revoked or expired
    /// link).
    refused: bool,
    render_visible: bool,
    attach_ready: bool,
    layout: Option<Layout>,
    /// Last requested geometry, including resizes not yet published by the server.
    pane_sizes: HashMap<ResourceId, CanonicalGeometry>,
    /// Failed views are quarantined, not permission to kill their executions.
    failed_pane_views: Vec<ResourceId>,
    pending_split: Option<PendingSplit>,
    pending_kill: Option<PendingKill>,
    /// Correlate optional child-stream attach refusals without failing its terminal.
    pending_agents: HashMap<u32, ResourceId>,
    /// Bounded announcements observed before an initial or split parent is admitted.
    agent_discoveries: HashMap<ResourceId, resources::AgentDiscovery>,
    awaiting_agent_inventory: bool,
    pane_request_id: u32,
    pane_error: Option<String>,
    spawn_initial_size: bool,
    /// The server advertised `ORGANIZATION` in `HELLO_OK`.
    organization: bool,
    /// The whoami request in flight, and whether its record granted no input.
    whoami_pending: Option<u32>,
    view_only: bool,
    attach_preference: AttachPreference,
    discovery: Discovery,
    /// The attached session's persistent key, when the server reports one.
    session_key: Option<SessionKey>,
    /// The session the page asked for by name or key (`?session=`, or the
    /// last one switched to), instead of Intake or the most recent.
    requested_session: Option<SessionPin>,
    /// The attached session, from the `ATTACHED` snapshot.
    attached_session: Option<phux_protocol::ids::SessionId>,
    /// This attach's id; each ATTACH on a connection needs a fresh one.
    attach_id: u32,
    /// An `ATTACH` is sent and its `ATTACHED` has not arrived: a requestless
    /// `SESSION_NOT_FOUND` now is that attach's refusal.
    awaiting_attached: bool,
    /// A switch in flight, and what the last one has to tell the page.
    switch: Option<switch::Switch>,
    switch_news: Option<SwitchNews>,
    /// Whether the whoami principal is a share link (it sees only its one
    /// session); `None` until whoami answers with a record.
    share_link: Option<bool>,
    /// The picker's `GET_STATE` in flight, and the sessions it listed.
    session_list_pending: Option<u32>,
    session_list: Option<Result<Vec<phux_protocol::wire::info::SessionInfo>, String>>,
    operation_counter: u64,
}

impl Connection {
    #[must_use]
    pub fn new(vt: &Rc<Vt>, cols: u16, rows: u16) -> Self {
        Self::with_caps(vt, cols, rows, client_caps(vt))
    }

    /// Open an explicit synthesized-only compatibility connection.
    ///
    /// This is a fail-closed diagnostic path for drift/unavailability tests;
    /// normal browser connections use [`Self::new`] and prefer exact native v2.
    #[must_use]
    pub fn new_synthesized_compat(vt: &Rc<Vt>, cols: u16, rows: u16) -> Self {
        Self::with_caps(vt, cols, rows, synthesized_client_caps())
    }

    fn with_caps(vt: &Rc<Vt>, cols: u16, rows: u16, offered_caps: ClientCapabilities) -> Self {
        Self {
            approvals: approvals::ApprovalWatch::default(),
            vt: Rc::clone(vt),
            blank: vt.terminal(cols, rows),
            offered_caps,
            kernel: None,
            input_delivery: Rc::new(std::cell::RefCell::new(
                input_delivery::InputDelivery::default(),
            )),
            input_server_id: None,
            acknowledged_input: false,
            effects: EffectBuffer::new(),
            cols,
            rows,
            cell_px: None,
            focused_terminal: None,
            terminal_order: Vec::new(),
            exits: HashMap::new(),
            documents: HashMap::new(),
            document_order: Vec::new(),
            bootstrap_limits: None,
            selected_profile: None,
            server_protocol: None,
            path_query_supported: false,
            path_request_id: 0,
            path_pending: None,
            path_target: None,
            path_results: None,
            path_error: None,
            failed: false,
            refused: false,
            render_visible: false,
            attach_ready: false,
            layout: None,
            pane_sizes: HashMap::new(),
            failed_pane_views: Vec::new(),
            pending_split: None,
            pending_kill: None,
            pending_agents: HashMap::new(),
            agent_discoveries: HashMap::new(),
            awaiting_agent_inventory: true,
            pane_request_id: 0x1000,
            pane_error: None,
            spawn_initial_size: false,
            organization: false,
            whoami_pending: None,
            view_only: false,
            attach_preference: AttachPreference::default(),
            discovery: Discovery::Idle,
            session_key: None,
            requested_session: None,
            attached_session: None,
            attach_id: 1,
            awaiting_attached: false,
            switch: None,
            switch_news: None,
            share_link: None,
            session_list_pending: None,
            session_list: None,
            operation_counter: 0,
        }
    }

    #[must_use]
    pub const fn bootstrap_limits(&self) -> Option<BootstrapLimits> {
        self.bootstrap_limits
    }

    /// Exact profile selected by a validated `HELLO_OK`, if negotiation finished.
    #[must_use]
    pub const fn selected_profile(&self) -> Option<BootstrapProfile> {
        self.selected_profile
    }

    /// Capabilities frozen into this connection's outbound `HELLO`.
    #[must_use]
    pub const fn advertised_capabilities(&self) -> ClientCapabilities {
        self.offered_caps
    }

    #[must_use]
    pub const fn is_failed(&self) -> bool {
        self.failed
    }

    /// Whether the failure is one a redial cannot fix (a protocol-major
    /// refusal, or revoked or expired authorization): the page should stop
    /// and say so instead of looping.
    #[must_use]
    pub const fn is_refused(&self) -> bool {
        self.refused
    }

    /// The protocol the server answered `HELLO_OK` with, once negotiated.
    /// It may be older or newer than this build's on the same major.
    #[must_use]
    pub const fn server_protocol(&self) -> Option<Version> {
        self.server_protocol
    }

    /// Whether the aggregate attach and every terminal bootstrap reached READY.
    #[must_use]
    pub const fn is_attach_ready(&self) -> bool {
        self.attach_ready
    }

    /// Permanently fail this connection after a transport or framing violation.
    pub fn fail_protocol(&mut self, _message: &str) {
        self.failed = true;
        self.input_delivery.borrow_mut().journal.connection_lost();
        self.lose_pending_kill();
        self.approvals.disconnect();
        self.cancel_path_query();
    }

    /// Frame sent when the transport opens. Stateful frames wait for `HELLO_OK`.
    #[must_use]
    pub fn handshake(&self) -> Vec<Vec<u8>> {
        vec![encode(&FrameKind::Hello {
            client_name: "phux-web".to_owned(),
            protocol_major: PROTOCOL_VERSION.major,
            protocol_minor: PROTOCOL_VERSION.minor,
            protocol_patch: PROTOCOL_VERSION.patch,
            client_caps: self
                .offered_caps
                .with_platform(phux_protocol::caps::ClientPlatform::host()),
        })]
    }

    /// Agent badges for the pane on screen: every `AgentSession` the kernel
    /// holds whose parent is that terminal, in resource-id order. Empty when
    /// the server reported none or every parent is another pane.
    #[must_use]
    pub fn agent_badges(&self) -> Vec<AgentBadge> {
        let Some(kernel) = self.kernel.as_ref() else {
            return Vec::new();
        };
        let focused = self
            .first_published_terminal()
            .or_else(|| self.focused_terminal.clone());
        let mut badges: Vec<AgentBadge> = kernel
            .agent_sessions()
            .filter(|view| view.parent.is_none() || view.parent == focused.as_ref())
            .map(|view| AgentBadge {
                id: view.terminal_id.clone(),
                parent: view.parent.cloned(),
                provider: view.state.provider.clone().unwrap_or_default(),
                state: view.state.status.as_str().to_owned(),
            })
            .collect();
        badges.sort_by(|left, right| left.id.cmp(&right.id));
        badges
    }

    /// How `terminal_id`'s process ended, once its exit event arrived.
    #[must_use]
    pub fn pane_exit(&self, terminal_id: &ResourceId) -> Option<PaneExit> {
        self.exits.get(terminal_id).copied()
    }

    /// Whether the kernel knows `terminal_id` as an `AgentSession` resource.
    fn is_agent_session(&self, terminal_id: &ResourceId) -> bool {
        self.kernel.as_ref().is_some_and(|kernel| {
            kernel.resource_kind(terminal_id) == Some(ResourceKind::AgentSession)
        })
    }
}

/// Single quotes keep shell metacharacters inert, including embedded apostrophes.
/// Reject terminal controls rather than pasting an executable newline or escape.
fn shell_quote_path(path: &str) -> Option<String> {
    if !path.starts_with('/') || path.chars().any(char::is_control) {
        return None;
    }
    Some(format!("'{}'", path.replace('\'', "'\\''")))
}

fn browser_monotonic_ms() -> u64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0, |performance| performance.now().max(0.0) as u64)
}

pub(crate) fn encode(frame: &FrameKind) -> Vec<u8> {
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    buf.to_vec()
}

/// The encoded `HISTORY_REQUEST` for a kernel history request.
fn history_request_frame(send: &KernelSend) -> Option<Vec<u8>> {
    let KernelSend::HistoryRequest {
        key,
        cursor,
        max_bytes,
        max_rows,
    } = send
    else {
        return None;
    };
    Some(encode(&FrameKind::HistoryRequest {
        terminal_id: key.terminal_id.clone(),
        stream_id: key.stream_id,
        bootstrap_id: key.bootstrap_id,
        cursor: Bytes::copy_from_slice(cursor),
        max_bytes: *max_bytes,
        max_rows: *max_rows,
    }))
}
