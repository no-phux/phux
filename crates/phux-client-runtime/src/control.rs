//! The sans-IO control plane.
//!
//! A synchronous state machine over the session kernel. Frames go in through
//! [`ControlPlane::feed`], encoded frames come out of
//! [`ControlPlane::take_outbound`] and owned [`Event`]s out of
//! [`ControlPlane::take_events`]. It never touches a socket or a clock it is
//! not handed; terminal state is the kernel's, on the [`engine`](crate::engine)
//! thread.

use std::collections::{HashMap, HashSet};
#[cfg(feature = "engine")]
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::BytesMut;
use phux_client_core::history::HistoryCacheConfig;
use phux_client_core::input_replay::{
    INPUT_RETRY_HORIZON, InputReplayJournal, ReplayDisposition, ReplayReport,
};
use phux_client_core::session::{KernelEffect, KernelSend, KernelStatus};
use phux_protocol::caps::{BootstrapLimits, BootstrapProfile, ClientCapabilities};
use phux_protocol::ids::{ClientId, GroupId, InputOperationId, ResourceId, ResourceKind};
use phux_protocol::input::InputEvent;
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::input::key::KeyEvent;
use phux_protocol::input::mouse::MouseEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{
    AgentEvent, AttachTarget, Command, CommandResult, CommandValue, DetachReason, ErrorCode,
    FrameKind, MAX_APPLY_INPUT_COMMAND_BODY, RolePolicy, SpawnResult, StateScope, ViewportInfo,
};
use phux_protocol::wire::info::SessionSnapshot;

use crate::engine::{EngineApplyError, EngineConfig, EngineEvent, EngineHandle, EngineOutcome};
#[cfg(feature = "engine")]
use crate::engine::{EngineError, Scroll};
pub use crate::handshake::ServerInfo;
#[cfg(feature = "engine")]
use crate::publication::Publication;

mod agent_delivery;
mod agent_endpoint;
mod agents;
mod answer;
mod approvals;
mod calls;
mod checklist;
mod checkout;
mod clipboard;
mod commands;
mod error;
mod events;
mod extensions;
pub mod forward;
pub(crate) mod frames;
mod geometry;
mod global_metadata;
mod input;
mod input_delivery;
mod kernel;
pub mod keys;
mod lifecycle;
mod mirror;
mod native_agent;
mod options;
mod org_plane;
pub mod organization;
mod prefetch;
mod private_upload;
mod responses;
mod roster;
mod state;
mod subscriptions;
mod tab_lock;
mod topology;
mod typed;

pub use agent_endpoint::EndpointError;
pub use checklist::ChecklistError;
pub use checkout::{CheckoutFailure, CheckoutOutcome, CheckoutResponse, MAX_CHECKOUT_ANSWERS};
pub use commands::WorkflowSubmission;
pub use error::ControlError;
pub use events::TerminalCreationOutcome;
pub use events::{
    AgentPublication, AgentRecordMode, AgentSessionInfo, DeliveryOutcome, DocumentPublication,
    Event, Observation, Status, TypedLoss,
};
pub use extensions::{
    DirectoryChild, DirectoryFailure, DirectoryListing, FileUploadOutcome, FileUploadReceipt,
    MAX_PATH_ANSWERS, PathAnswer, PathFailure, PathMatch, PathMatchKind, PathSearchStatus,
    TranscribeOutcome, TranscribeReceipt,
};
pub use geometry::TerminalResizeOutcome;
pub use global_metadata::{GlobalMetadata, MAX_WATCHED_GLOBAL_KEYS};
pub use input::mint_input_operation_id;
pub use mirror::{MirrorCall, MirrorError};
pub use options::{ControlOptions, PredictionStyle, SessionRecovery};
pub use org_plane::{ArrangementSubmitError, mint_operation};
pub use organization::{IntakeView, OrganizationReplica, ReplicaAction, ReplicaState};
/// A pane's sizing client (`phux.sized-by/v1`), kept on [`PaneDescriptor::sized_by`].
pub use phux_client_core::sized_by::SizedBy;
/// A pane's listening TCP sockets, as [`ControlPlane::listening_ports`] returns them.
pub use phux_core::process::{ListeningPort, PortFamily};
pub use private_upload::PrivateUploadDestination;
pub use topology::{
    AgentSessionDescriptor, DocumentDescriptor, PaneDescriptor, ResourceDescriptor,
    SatelliteSession, SessionDescriptor, Topology,
};

/// Upper bound on undrained events.
///
/// A wedged consumer must not grow the queue without bound. On overflow the
/// droppable events go and a fresh `TopologyChanged` is queued, so a
/// consumer re-derives from the topology, which is authoritative; lossless
/// events (see [`Event::is_lossless`]) stay.
pub const EVENT_QUEUE_CAP: usize = 4096;

/// Maximum retained clipboard payload capacity in the undrained event queue.
/// Clipboard events are droppable, never replayed to recover an overflow.
pub(crate) const CLIPBOARD_QUEUE_BYTES: usize = 4 * 1024 * 1024;

/// A spawn a consumer asks for.
#[derive(Debug, Clone, Default)]
pub struct SpawnRequest {
    /// The command, or the server's default shell.
    pub command: Option<Vec<String>>,
    /// The working directory, or the server's default.
    pub cwd: Option<String>,
    /// Extra environment.
    pub env: Option<Vec<(String, String)>>,
    /// The session to spawn into, by id; `None` is the attached session.
    pub session_id: Option<u32>,
    /// The pane geometry; `None` is the viewport.
    pub initial_size: Option<(u16, u16)>,
}

/// Identifies the exact unknown-delivery fence a presentation can acknowledge.
///
/// Capture this with the authoritative projection being handed to the user;
/// acknowledging an older token cannot clear a newer ambiguity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectionFence {
    /// Connection epoch of the presented projection.
    pub connection_epoch: u64,
    /// Correlation of the latest unknown-delivery receipt for this terminal.
    pub delivery_id: u64,
}

/// What one outstanding `COMMAND` asked for, so its reply resolves to the
/// right event.
#[derive(Debug)]
enum Pending {
    Spawn {
        replay: Option<FrameKind>,
        needs_replay: bool,
    },
    AttachTerminal(ResourceId),
    DetachTerminal {
        terminal_id: ResourceId,
        /// Admission withdrawn eagerly, but restored if the server refuses.
        was_attached: bool,
    },
    Kill(ResourceId),
    Close,
    NativeAgent {
        agent_session_id: ResourceId,
        operation_id: u64,
    },
    /// A host-local native integration catalog read; its reply is surfaced
    /// raw as a lossless `Event::CommandResult`.
    NativeListIntegrations,
    /// A host-local native launch; its JSON reply carries the exact spawned
    /// resources, and a refusal starts nothing.
    NativeLaunchIntegration,
    RefreshTopology,
    /// A binding's own command; the reply is surfaced raw.
    Extension,
    /// One chunk of a runtime-owned durable upload.
    PutFile(u64),
    /// A one-shot transcription request for a completed upload.
    Transcribe(u64),
    /// A checkout method on this Terminal's checkout.
    Checkout(ResourceId),
    /// Dropping the request disconnects its waiter. Cleanup calls have no waiter.
    Call(Option<tokio::sync::oneshot::Sender<CommandResult>>),
    /// The runtime's own subscription to an `AgentSession` stream.
    AgentSubscription(ResourceId),
    /// The runtime's release of an `AgentSession` stream whose pane it
    /// stopped streaming; the answer changes nothing.
    AgentRelease,
    /// One `GET_ORGANIZATION` page of a seed or a session refetch.
    OrgPage(phux_protocol::wire::frame::OrgFilter),
    /// One `ARRANGEMENT_GET` into the replica.
    OrgArrangement(phux_protocol::ids::ArrangementKey),
    /// A pane's current-questions read: a question this connection never
    /// heard asked.
    CurrentQuestion(ResourceId),
}

/// The sans-IO control plane. See the module docs.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-connection lifecycle facts (handshake, first attach, detach asked, attach ended), not one state machine"
)]
#[derive(Debug)]
pub struct ControlPlane {
    options: ControlOptions,
    viewport: geometry::ViewportIntent,
    /// Bumped by every `connection_opened`. A consumer that fences
    /// per-connection state on its own client's identity uses this instead
    /// once the runtime owns the reconnect.
    connection_epoch: u64,
    /// The epoch authorized to deliver inbound frames; absent after loss.
    live_connection_epoch: Option<u64>,
    offered_caps: ClientCapabilities,
    status: Status,
    handshake_ready: bool,
    attached_once: bool,
    detach_requested: bool,
    /// The server sent `DETACHED` on this connection: the attach is over,
    /// whatever the transport does next, so no input is admitted until a new
    /// attach or connection.
    attach_ended: bool,
    error: Option<String>,
    /// The latest measured round trip on this connection.
    round_trip: Option<std::time::Duration>,
    server: Option<ServerInfo>,
    engine: Option<EngineHandle>,
    engine_config: Option<EngineConfig>,
    history_config: Option<HistoryCacheConfig>,
    terminal_theme: Option<crate::engine::TerminalTheme>,
    #[cfg(feature = "engine")]
    publication: Arc<Publication>,
    topology: Option<Topology>,
    /// The Terminals each snapshot view last listed.
    listings: topology::Listings,
    /// Lookup-only target; confirmed numeric ids are incarnation-scoped.
    /// Cross-incarnation recovery waits for the exact durable authority/key.
    attach_target: Option<AttachTarget>,
    active_attach_id: Option<u32>,
    /// Every resource streamed on this control plane: its kind, how it came
    /// to stream (session attach, own attach, own spawn, declared agent),
    /// the `AgentSession` follow intent, and whether its stream ended.
    subscriptions: subscriptions::Subscriptions,
    /// The home session whose pumps the connection-level `ATTACH` opened.
    attached_session: Option<u32>,
    /// A session and its snapshotted terminals whose connection-level `ATTACH`
    /// was queued from a browsing connection and has not yet answered with
    /// `ATTACHED`.
    pending_attach: Option<(u32, HashSet<ResourceId>)>,
    /// The session the consumer is currently viewing. This may differ from
    /// `attached_session` after a live, per-terminal session switch.
    selected_session: Option<u32>,
    /// Foreign sessions viewed lately, newest first, whose streams stay up
    /// so going back to one shows it at once.
    warm_sessions: Vec<u32>,
    /// Streams asked for ahead of a pick ([`ControlPlane::prefetch_terminal`]):
    /// no geometry vote until their session is opened, and never replayed.
    prefetched: HashSet<ResourceId>,
    /// Opt-in subscription intent retained across transport reconnects.
    preserve_terminal_geometry: HashSet<ResourceId>,
    /// Roles declared by manual per-terminal attaches, overriding the session role.
    terminal_roles: HashMap<ResourceId, RolePolicy>,
    /// Resources bootstrapped on this connection, excluding retained old frames.
    geometry_bootstrapped: HashSet<ResourceId>,
    /// The size the next `ATTACH_RESOURCE` of one terminal carries
    /// ([`ControlPlane::set_attach_size`]), and whether it went out.
    attach_size: Option<geometry::AttachSizeHint>,
    /// The `AgentSession` resources the last topology listed, kept for
    /// subscribing one whose parent this connection admits later.
    agent_catalog: Vec<phux_protocol::wire::info::ResourceInfo>,
    /// Undrained committed agent publications and close stamps.
    agent_delivery: agent_delivery::AgentDelivery,
    /// This connection's identity on the server, from `ATTACHED`; what an
    /// input lease's `holder` is compared against.
    own_client_id: Option<ClientId>,
    pending: HashMap<u32, Pending>,
    request_seq: u32,
    input_replay: InputReplayJournal,
    /// Typed frames a dropped connection may have lost.
    typed: typed::TypedInput,
    delivery_fences: HashMap<ResourceId, u64>,
    input_delivery_ids: HashMap<String, (u64, ResourceId)>,
    input_deadlines: HashMap<String, Instant>,
    input_delivery_seq: u64,
    /// The question id each pane is asking per the event stream: set by
    /// `AgentAsked`, cleared by the `asked: false` level and by pane close.
    /// The fallback [`ControlPlane::apply_answer`] guards with when the
    /// pane's title carries no ADR-0035 sentinel (a hook-reported ask).
    live_asks: HashMap<ResourceId, answer::HeldAsk>,
    /// Panes whose occupant record says their own shell has the foreground
    /// and is not reading a line: nothing else reads the pty, so
    /// [`ControlPlane::apply_answer`] refuses.
    pane_shells: HashSet<ResourceId>,
    /// Answers awaiting their receipt: the question each one withdraws once
    /// delivered, so the card clears (as `phux agent answer` does).
    answers: HashMap<u64, (ResourceId, String)>,
    /// Each terminal's command state as this connection's shell events
    /// report it: `true` after a start (OSC 133 C), `false` after a finish
    /// (OSC 133 D) or the shell's exit. Absent means no event yet, so the
    /// replica's marks answer instead; see [`ControlPlane::command_state`].
    command_states: HashMap<ResourceId, bool>,
    clock_origin: Instant,
    outbound: Vec<commands::OutboundFrame>,
    observed_time: Instant,
    events: Vec<Event>,
    clipboard_event_bytes: usize,
    clipboard_focus: Option<ResourceId>,
    /// Terminals whose `CLIPBOARD_PASTE` waits on this connection's answer.
    clipboard_pastes: HashSet<ResourceId>,
    /// How many events the queue cap dropped since the last drain.
    events_dropped: usize,
    damaged: Vec<ResourceId>,
    extensions: extensions::Extensions,
    roster: roster::RosterRecovery,
    /// In-flight `GET` of `phux.session.project/v1`.
    project_tag_pending: Option<u32>,
    /// `Global` keys a binding asked to watch.
    global_watch: global_metadata::GlobalWatch,
    /// The organization replica (`ORGANIZATION` servers only).
    organization: organization::OrganizationReplica,
    /// The organization operation journal and close batches.
    org: org_plane::OrgLane,
    /// The opt-in projection of server-held approvals.
    approvals: approvals::ApprovalWatch,
}

impl Drop for ControlPlane {
    fn drop(&mut self) {
        if let Some(engine) = &self.engine {
            engine.stop();
        }
    }
}

/// Encode one frame as SPEC section 5 bytes.
#[must_use]
pub fn encode(frame: &FrameKind) -> Vec<u8> {
    let mut encoded = BytesMut::new();
    frame.encode(&mut encoded);
    encoded.to_vec()
}

/// The retry-horizon bound a driver may sleep against when nothing is
/// queued, so a wake never waits longer than one horizon.
#[must_use]
pub(crate) const fn max_expiry_wait() -> Duration {
    INPUT_RETRY_HORIZON
}
