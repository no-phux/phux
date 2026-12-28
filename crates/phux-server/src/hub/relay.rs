//! Hub-to-satellite frame relay (ADR-0007 §4).
//!
//! A frame for `ResourceId::Satellite { host, id }` is rewritten to
//! `Local { id }` and forwarded over `host`'s link; replies and streams coming
//! back are re-tagged `Satellite { host, id }`, and frames a satellite already
//! tagged `Satellite` are dropped, never chained. One `RelaySession` per
//! connected link owns the `request_id` remap and the proxy subscriptions;
//! consumers reach it through a bounded `RelayHandle` mailbox.
//!
//! **Fail fast, never hang**: without a live connection every request gets
//! `SatelliteUnreachable` at once, and a silent satellite is bounded by
//! `RELAY_COMMAND_TIMEOUT` and the link keepalive. **Backpressure**: every
//! producer uses `try_send`; the one exception is the attach snapshot
//!, retained per subscriber until it lands so a delta never
//! overtakes it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::BytesMut;
use phux_protocol::caps::{
    BootstrapLimits, BootstrapProfile, BootstrapStreamProfile, ServerFeature, ServerFeatureExt,
    ServerFeatureExtSet, ServerFeatureSet,
};
use phux_protocol::ids::{BootstrapId, GroupId, ResourceId, SatelliteHost, StreamId};
use phux_protocol::wire::frame::{
    AgentEvent, Command, CommandResult, ControlAction, DirectoryErrorCode, DirectoryListingError,
    DirectoryListingResult, ErrorCode, FrameKind, HistoryTombstoneReason, PathErrorCode,
    PathQueryError, PathQueryResult, RolePolicy, Scope, SpawnError, SpawnResult, StateScope,
    TombstoneReason,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tracing::{debug, trace, warn};

use crate::state::{ClientId, Outbound};

/// Capacity of each per-satellite relay mailbox; the link is one ordered
/// stream, so deeper queues only add latency.
pub(crate) const RELAY_MAILBOX: usize = 64;
/// Relay retention limits: per generation 16 MiB / 128 frames, per slow
/// subscriber 2 MiB / 16 frames, per satellite connection 8 MiB / 64 frames.
/// Independent of the negotiated frame ceiling so one hostile generation
/// cannot commit gigabytes.
const MAX_RELAY_GENERATION_BYTES: u64 = 16 * 1024 * 1024;
const MAX_RELAY_GENERATION_FRAMES: u32 = 128;
const MAX_RELAY_SUBSCRIBER_RETAINED_BYTES: usize = 2 * 1024 * 1024;
const MAX_RELAY_SUBSCRIBER_RETAINED_FRAMES: usize = 16;
const MAX_RELAY_CONNECTION_RETAINED_BYTES: usize = 8 * 1024 * 1024;
const MAX_RELAY_CONNECTION_RETAINED_FRAMES: usize = 64;
const RETAINED_FRAME_OVERHEAD: usize = 256;
const RELAY_RETIREMENT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Upper bound on one relayed command round trip. Equal to the transport
/// idle timeout: a loud link failure resolves sooner through teardown, so
/// this catches quiet partitions and satellites that never answer.
pub(crate) const RELAY_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Fresh bootstraps the hub asks for one consumer in quick succession (each
/// four times later than the last) before it fails the subscription.
const MAX_BOOTSTRAP_ASKS: u32 = 4;

/// Upper bound on one relayed `LIST_DIRECTORY`: the satellite's own 5 s walk
/// bound plus link time. Shorter than [`RELAY_COMMAND_TIMEOUT`] because a
/// person is waiting on the picker.
pub(crate) const RELAY_LIST_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

/// Upper bound on one satellite's part of a hub's inventory. Under the CLI's
/// default 10 s reply deadline, so a satellite that went quiet costs the
/// caller that satellite's row and not the whole answer.
pub(crate) const RELAY_INVENTORY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether a relayed stream of `kind` needs the connection's Terminal
/// bootstrap profile, which the relay forwards without transcoding: its
/// catalog stream contract says so, and so does a kind not yet looked up.
pub(crate) fn stream_needs_terminal_profile(
    kind: Option<phux_protocol::ids::ResourceKind>,
) -> bool {
    kind.is_none_or(phux_protocol::kinds::needs_terminal_profile)
}

/// A `DIRECTORY_LISTING` refusal for `path` (code `Other`, message naming
/// the host).
pub(crate) fn listing_refusal(path: &str, message: impl Into<String>) -> DirectoryListingError {
    DirectoryListingError {
        path: path.to_owned(),
        code: DirectoryErrorCode::Other,
        message: message.into(),
    }
}

/// Relay failures preserve the attempted root and name the satellite.
pub(crate) fn path_refusal(root: &str, message: impl Into<String>) -> PathQueryError {
    PathQueryError {
        root: root.to_owned(),
        code: PathErrorCode::Other,
        message: message.into(),
    }
}

/// Only identity/kind facts and the selected Terminal profile survive between
/// routing calls; they are cleared at every link incarnation boundary. The
/// generation counter is not: it must outlive the link.
#[derive(Debug)]
pub(crate) struct RelayCatalog {
    /// Process-unique negotiated link identity; zero means disconnected.
    epoch: u64,
    kinds: HashMap<u32, phux_protocol::ids::ResourceKind>,
    /// Each enumerated resource's control class, which the hub judges a
    /// watch by (`docs/authority.md`); learned only from inventory.
    controls: HashMap<u32, Option<phux_protocol::wire::frame::ControlClass>>,
    terminal_profile: Option<BootstrapProfile>,
    /// [`RelaySession::generations`], for every session of this link.
    generations: Arc<AtomicU64>,
}

impl Default for RelayCatalog {
    fn default() -> Self {
        Self {
            epoch: 0,
            kinds: HashMap::new(),
            controls: HashMap::new(),
            terminal_profile: None,
            generations: first_generation(),
        }
    }
}

impl RelayCatalog {
    /// Retire every negotiated fact of the link that ended; the generation
    /// counter outlives it.
    fn end_link(&mut self) {
        let generations = Arc::clone(&self.generations);
        *self = Self {
            generations,
            ..Self::default()
        };
    }
}

/// Where a link's outward generations start: microseconds since the epoch,
/// so a restarted hub is past every id its predecessor handed out.
fn first_generation() -> Arc<AtomicU64> {
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |since| u64::try_from(since.as_micros()).unwrap_or(1));
    Arc::new(AtomicU64::new(micros.max(1)))
}

pub(crate) type ResourceKindCatalog = Arc<Mutex<RelayCatalog>>;

/// One hub consumer's registration on a link's return leg.
#[derive(Debug)]
pub(crate) struct ProxySubscription {
    /// Satellite-local terminal id (the `id` of `Satellite { host, id }`).
    pub(crate) terminal: u32,
    /// Hub-side client identity, for teardown on detach.
    pub(crate) client: ClientId,
    /// The client's outbound mailbox.
    pub(crate) out_tx: mpsc::Sender<Outbound>,
    /// Cancels the owning client connection when failure delivery cannot
    /// progress (other writer clones keep the mailbox alive).
    pub(crate) consumer_cancel: CancellationToken,
    /// Issue-order token from [`RelayHandle`]. A registration and its later
    /// withdrawal ride different channels that may drain in either order;
    /// the token keeps a stale detach from tearing down a newer re-attach.
    pub(crate) seq: u64,
    /// Whether this is a content stream (a relayed `ATTACH_RESOURCE`) that
    /// opens with its own snapshot. Such a subscriber starts gated until that
    /// snapshot lands. Event-only subscriptions carry no snapshot
    /// and must flow at once.
    pub(crate) awaits_snapshot: bool,
    /// Known resource kind; `AgentSession` codecs are independent of the
    /// connection's negotiated Terminal profile.
    pub(crate) resource_kind: Option<phux_protocol::ids::ResourceKind>,
    /// The downstream connection's Terminal bootstrap selection. Terminal
    /// subscriptions must match the link exactly; `AgentSession` is kind-fixed.
    pub(crate) bootstrap_profile: Option<BootstrapProfile>,
    /// Exact per-frame bounds selected by the downstream connection.
    pub(crate) bootstrap_limits: Option<BootstrapLimits>,
}

/// A subscription withdrawal, on the relay's unbounded unsubscribe channel:
/// teardown must never be dropped under mailbox pressure, or a dead
/// consumer's entry outlives it.
#[derive(Debug)]
pub(crate) enum Unsubscribe {
    /// Drop every proxy subscription `ClientId` holds on this link.
    Client(ClientId),
    /// Drop one client's subscription to one terminal (relayed `DETACH_RESOURCE`).
    Terminal {
        /// The unsubscribing hub-side client.
        client: ClientId,
        /// The satellite-local terminal id it stops observing.
        terminal: u32,
        /// Issue-order token (see [`ProxySubscription::seq`]); ignored if a
        /// newer registration exists.
        seq: u64,
        /// Resolves after the link removes the proxy; `None` from drains that
        /// have no registry.
        reply: Option<WithdrawalReceipt>,
    },
}

/// Serializes a timeout's cancellation with the link's synchronous mutation;
/// a completed result wins. No lock is held across an await.
#[derive(Debug)]
pub(crate) struct WithdrawalReceipt {
    reply: oneshot::Sender<CommandResult>,
    outcome: Arc<Mutex<Option<CommandResult>>>,
}

impl WithdrawalReceipt {
    fn new(reply: oneshot::Sender<CommandResult>) -> Self {
        Self {
            reply,
            outcome: Arc::new(Mutex::new(None)),
        }
    }

    /// Apply exactly once unless timeout already committed a safe refusal.
    pub(crate) fn apply(
        self,
        withdraw: impl FnOnce() -> (CommandResult, Vec<Vec<u8>>),
    ) -> Vec<Vec<u8>> {
        let mut outcome = lock_withdrawal_outcome(&self.outcome);
        if outcome.is_some() {
            return Vec::new();
        }
        let (result, frames) = withdraw();
        *outcome = Some(result.clone());
        drop(outcome);
        let _ = self.reply.send(result);
        frames
    }
}

#[expect(
    clippy::expect_used,
    reason = "a panic during withdrawal can leave partial mutation; never recover a safe refusal from a poisoned decision"
)]
fn lock_withdrawal_outcome(
    outcome: &Mutex<Option<CommandResult>>,
) -> std::sync::MutexGuard<'_, Option<CommandResult>> {
    outcome.lock().expect("withdrawal outcome poisoned")
}

/// Validated spawn payload for one satellite.
#[derive(Debug)]
pub(crate) struct SatelliteSpawn {
    /// Group under which the satellite spawns (validated there).
    pub(crate) group: GroupId,
    /// Command + argv, or the satellite's default shell.
    pub(crate) command: Option<Vec<String>>,
    /// Working directory on the satellite, or its default policy.
    pub(crate) cwd: Option<String>,
    /// Environment pairs added to the satellite's inherited environment.
    pub(crate) env: Option<Vec<(String, String)>>,
    /// First-class `TERM` override.
    pub(crate) term: Option<String>,
    /// Exact window owner, reduced to a local id after host validation.
    pub(crate) owner_terminal: Option<u32>,
    /// Initial grid and PTY dimensions requested by the consumer.
    pub(crate) initial_size: Option<(u16, u16)>,
    /// Kind, parent, and agent-session provenance, parent already reduced to
    /// the satellite's `Local` space (ADR-0104 §6). `None` for a plain spawn.
    pub(crate) resource: Option<Box<phux_protocol::wire::frame::SpawnResource>>,
}

/// A request from a hub-side consumer path to one satellite's relay.
#[derive(Debug)]
pub(crate) enum RelayRequest {
    /// Relay a `COMMAND` (ids already satellite-local) and resolve `reply`
    /// with the correlated result or a typed error.
    Command {
        /// The command to forward, ids already satellite-local.
        command: Command,
        /// Dropping the receiver is legal (detached relays do).
        reply: oneshot::Sender<CommandResult>,
        /// A proxy subscription registered atomically with the enqueue and
        /// rolled back if the satellite answers with an error.
        subscribe: Option<ProxySubscription>,
    },
    /// Relay a fire-and-forget frame (`INPUT_*`, `FRAME_ACK`,
    /// `RESIZE_TERMINAL`); a dead link drops it.
    Forward {
        /// The frame to forward verbatim.
        frame: FrameKind,
    },
    /// Relay a `SPAWN_RESOURCE`. The wire frame carries
    /// `satellite: None`; the reply's new id is re-tagged to this host.
    Spawn {
        /// Spawn fields, with owner addressing already validated.
        spawn: SatelliteSpawn,
        /// Resolved with the re-tagged spawn result or a typed error.
        reply: oneshot::Sender<SpawnResult>,
    },
    /// Register a proxy subscription and forward `forward` in one step (the
    /// replyless satellite `SUBSCRIBE_EVENTS`). Idempotent per
    /// `(terminal, client)`.
    Subscribe {
        /// The consumer registration.
        subscription: ProxySubscription,
        /// The frame to forward (already satellite-local).
        forward: FrameKind,
    },
    /// Relay a `LIST_DIRECTORY` (`docs/protocol.md#commands-events-resources`); `reply` resolves
    /// with the listing or a refusal naming the host.
    ListDirectory {
        /// The requested path, verbatim.
        path: String,
        /// Resolved with the listing or a typed refusal.
        reply: oneshot::Sender<DirectoryListingResult>,
    },
    /// A satellite-local path query; the session strips the hub host field
    /// and correlates `PATH_RESULTS` through a link-side request id.
    PathQuery {
        root: String,
        query: String,
        recursive: bool,
        reply: oneshot::Sender<PathQueryResult>,
    },
    /// Relay a keyed `COMMAND` (`APPLY_INPUT`, or a kill/signal with an
    /// `operation_id`) from consumer `actor`: forwarded only to a
    /// satellite that evaluates it, never across a restart.
    Keyed {
        /// The command to forward, ids already satellite-local.
        command: Command,
        /// The hub consumer that sent it.
        actor: ClientId,
        /// Resolved with the satellite's result or the hub's refusal.
        reply: oneshot::Sender<CommandResult>,
    },
    /// Subscribe and read the agent-metadata allowlist for one terminal
    /// (ADR-0136), once per connection.
    MirrorTerminal {
        /// Satellite-local terminal id.
        terminal: u32,
    },
}

/// A queued operation belongs to exactly the connection its producer observed.
#[derive(Debug)]
pub(crate) struct QueuedRelayRequest {
    pub(crate) epoch: u64,
    pub(crate) owner: Option<CancellationToken>,
    pub(crate) request: RelayRequest,
}

#[derive(Debug)]
pub(crate) struct QueuedUnsubscribe {
    pub(crate) epoch: u64,
    pub(crate) unsubscribe: Unsubscribe,
}

/// Receiving half of one satellite's relay, drained by
/// [`super::link::run_link`].
#[derive(Debug)]
pub(crate) struct RelayMailbox {
    /// Bounded consumer-request mailbox ([`RELAY_MAILBOX`]).
    pub(crate) requests: mpsc::Receiver<QueuedRelayRequest>,
    /// Unbounded, undroppable subscription teardown (phux-v45.11).
    pub(crate) unsubscribes: mpsc::UnboundedReceiver<QueuedUnsubscribe>,
    /// The hub state whose journal re-stamps relayed events (ADR-0123);
    /// `None` forwards the satellite's stamp.
    pub(crate) journal: Option<crate::state::SharedState>,
    /// This satellite's incarnation fence; survives reconnects.
    pub(crate) operations: super::operation_fence::OperationFence,
    /// Kinds learned on this link, shared with its routing handle.
    pub(crate) resource_kinds: ResourceKindCatalog,
}

/// The `dropped` count of a satellite's link-level `journal_gap`.
const fn link_journal_gap(frame: &FrameKind) -> Option<u64> {
    match frame {
        FrameKind::Event {
            terminal: None,
            event:
                AgentEvent::JournalGap {
                    first_missing,
                    last_missing,
                },
            ..
        } => Some(
            last_missing
                .saturating_sub(*first_missing)
                .saturating_add(1),
        ),
        _ => None,
    }
}

/// Rewrite a satellite's `journal_gap` as the hub's `source_gap`: events for
/// that terminal were lost before the hub could journal them (ADR-0123).
fn satellite_gap_as_source_gap(event: &mut AgentEvent) {
    if let AgentEvent::JournalGap {
        first_missing,
        last_missing,
    } = *event
    {
        let dropped = last_missing.saturating_sub(first_missing).saturating_add(1);
        *event = AgentEvent::SourceGap { dropped };
    }
}

/// Cheaply-cloneable producer handle to one satellite's relay mailbox.
#[derive(Debug, Clone)]
pub(crate) struct RelayHandle {
    host: SatelliteHost,
    tx: mpsc::Sender<QueuedRelayRequest>,
    unsub_tx: mpsc::UnboundedSender<QueuedUnsubscribe>,
    /// Issue-order token source shared by every handle for this host, so
    /// all of its subscribe/detach operations are totally ordered.
    seq: Arc<AtomicU64>,
    resource_kinds: ResourceKindCatalog,
    /// Registry lookups pin the observed link, including disconnected zero.
    epoch: Option<u64>,
    owner: Option<CancellationToken>,
}

mod admission;
mod bootstrap;
mod construct;
mod fanout;
mod handle;
mod inbound;
mod lifecycle;
mod mirror;
pub mod relays;
mod replies;
mod requests;
pub mod resume;
mod retention;
pub mod routing;
pub mod state;
mod stream;
mod withdrawal;

pub(crate) use relays::*;
pub(crate) use resume::RelayResume;
pub(crate) use routing::*;
pub(crate) use state::*;

use resume::ContentAttach;

#[cfg(test)]
mod tests;
