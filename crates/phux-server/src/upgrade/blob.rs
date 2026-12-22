//! The versioned state blob handed from the old server image to the new one
//! across a graceful upgrade (ADR-0032), through an inherited descriptor.
//!
//! It carries the live tree, each pane's PTY handoff (child PID, master fd,
//! replayable VT snapshot), carried `AgentSession`s, Group/Global metadata,
//! the organization records, and the id counters. Identity is by **wire** id:
//! core `SlotMap` ids mean nothing in a fresh process.
//!
//! The blob is a compatibility boundary (old writer, newer reader):
//! [`StateBlob::version`] gates incompatible changes, additive fields use
//! `#[serde(default)]`, unknown fields are ignored, and field names are the
//! format (`golden_tests` pins the released shapes). A blob without
//! [`StateBlob::org`] predates the records and is refused. A field of
//! another crate's type is written as the format's own copy (`as_row`).

use std::os::fd::RawFd;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::org_store::v1::as_row;

mod native;
pub(crate) use native::{NativeBinding, NativeOperation, NativePublication};
mod v1;

/// The blob shape version. Bump on any incompatible change; add new fields
/// with `#[serde(default)]` instead when the change is additive.
pub const BLOB_VERSION: u32 = 1;

/// Errors serializing or deserializing a [`StateBlob`].
#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    /// `serde_json` failed to encode the blob.
    #[error("serialize upgrade state blob: {0}")]
    Serialize(serde_json::Error),
    /// `serde_json` failed to decode the blob bytes.
    #[error("deserialize upgrade state blob: {0}")]
    Deserialize(serde_json::Error),
    /// The blob's version is not one this binary knows how to read.
    #[error("unsupported upgrade blob version {found} (this binary speaks {expected})")]
    Version {
        /// The version stamped into the blob.
        found: u32,
        /// The version this binary understands ([`BLOB_VERSION`]).
        expected: u32,
    },
}

/// The complete serialized server state for a graceful upgrade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateBlob {
    /// Blob shape version; see [`BLOB_VERSION`].
    pub version: u32,
    /// Inherited `UnixListener` descriptor, adopted rather than rebound so
    /// the socket path never goes unbound.
    pub listener_fd: RawFd,
    /// Monotonic id allocators carried forward so new ids never collide with
    /// restored ones.
    pub counters: Counters,
    /// Every session, keyed by wire id.
    pub sessions: Vec<SessionBlob>,
    /// Every window, keyed by wire id.
    pub windows: Vec<WindowBlob>,
    /// Every pane, keyed by wire id, with its PTY handoff + snapshot.
    pub panes: Vec<PaneBlob>,
    /// Every `AgentSession` whose parent pane crosses live (ADR-0103), keyed
    /// by wire id in the same space as [`Self::panes`]. Additive: a blob from
    /// an image that predates carried sessions reads as none, and an older
    /// reader ignores the field and drops the sessions as it always did.
    #[serde(default)]
    pub agent_sessions: Vec<AgentSessionBlob>,
    /// Group- and Global-scope L3 metadata: the TUI layout keys
    /// and session tags. Without it every upgrade silently drops each
    /// session's `phux.tui.layout/v1/<id>` (#1207). Additive: an older blob
    /// reads as none.
    #[serde(default)]
    pub metadata: Vec<MetadataBlob>,
    /// The organization records at the cut.
    pub org: OrgBlob,
    /// Every live delegated agent credential and its bound socket
    /// (ADR-0163 §5), so an agent's `PHUX_SOCKET` keeps answering across
    /// the upgrade. Additive: an older blob carries none, and an older
    /// reader ignores the field and leaves the sockets unserved.
    #[serde(default)]
    pub delegations: Vec<DelegationBlob>,
    /// Exclusive native controllers, operation ledger and publication receipts.
    #[serde(default)]
    pub native_agents: Vec<NativeBinding>,
    /// Every document resource (tree, surface, typed document) whose parent
    /// pane crosses live, so a producer that redials re-adopts the same id.
    /// Additive: an older blob carries none.
    #[serde(default)]
    pub documents: Vec<DocumentBlob>,
}

/// A document resource in the blob; its kind and target are its record's
/// launch spec. It crosses with no producer until one publishes to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentBlob {
    /// Stable wire id, in the pane wire-id space.
    pub wire_id: u32,
    /// Wire id of the parent pane, which must be in [`StateBlob::panes`].
    pub parent_wire_id: u32,
    /// The resource record's key in [`StateBlob::org`].
    #[serde(with = "as_row")]
    pub key: phux_core::ResourceKey,
    /// The control class its producer declared, as its wire byte.
    #[serde(default)]
    pub control: Option<u8>,
    /// The newest document, base64, when one was published.
    #[serde(default)]
    pub document: Option<String>,
}

/// One carried delegated agent credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationBlob {
    /// The credential id, `delegated:` then 32 hex digits.
    pub id: String,
    /// Its session's wire id: the `group:` selector of its grant.
    pub group: u32,
    /// The delegated verbs, as grant bits.
    pub verbs: u8,
    /// The human whose grant it exercises.
    #[serde(with = "as_row")]
    pub on_behalf_of: phux_core::PrincipalId,
    /// The principal that minted it.
    #[serde(with = "as_row")]
    pub delegator: phux_core::PrincipalId,
    /// When it stops admitting anything, Unix milliseconds.
    pub expires_at_ms: i64,
    /// The inherited listening descriptor of its socket.
    pub listener_fd: RawFd,
    /// The `DELEGATE_AGENT` operations whose retries answer it.
    #[serde(default)]
    pub operations: Vec<[u8; 16]>,
}

/// One carried L3 metadata entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataBlob {
    /// The Group's wire id, or `None` for Global scope.
    pub group: Option<u32>,
    /// The pane's wire id, for pane metadata (an unseen mark, a tag). Additive: an
    /// older reader stores it at Global scope, where nothing reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pane: Option<u32>,
    /// The metadata key.
    pub key: String,
    /// The stored value.
    pub value: Vec<u8>,
}

/// The organization records an upgrade carries, so a resume whose store
/// does not have them (an in-memory store) still has every record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrgBlob {
    /// The authority and its designated Intake (legacy serialized field retained).
    #[serde(with = "as_row")]
    pub authority: phux_core::Authority,
    /// Every session record.
    #[serde(with = "as_row")]
    pub sessions: Vec<phux_core::Session>,
    /// Every resource record.
    #[serde(with = "as_row")]
    pub resources: Vec<phux_core::Resource>,
    /// Every arrangement record.
    #[serde(with = "as_row")]
    pub arrangements: Vec<phux_core::Arrangement>,
}

impl StateBlob {
    /// Serialize to bytes for the handoff descriptor.
    ///
    /// # Errors
    /// [`BlobError::Serialize`] if `serde_json` encoding fails.
    pub fn to_bytes(&self) -> Result<Vec<u8>, BlobError> {
        serde_json::to_vec(self).map_err(BlobError::Serialize)
    }

    /// Deserialize from the handoff descriptor's bytes, rejecting an
    /// unrecognized [`version`](Self::version) with a clean error.
    ///
    /// # Errors
    /// [`BlobError::Deserialize`] on malformed bytes; [`BlobError::Version`]
    /// when the blob's version is not [`BLOB_VERSION`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BlobError> {
        // Probe the version first so a shape mismatch reports cleanly.
        let probe: VersionProbe = parse_unbounded(bytes)?;
        if probe.version != BLOB_VERSION {
            return Err(BlobError::Version {
                found: probe.version,
                expected: BLOB_VERSION,
            });
        }
        parse_unbounded(bytes)
    }
}

/// Parse `bytes` as JSON with `serde_json`'s recursion limit switched off.
///
/// Each split in [`LayoutBlob`] costs two JSON levels, so the default
/// 128-level limit failed to resume a window of 63+ panes and lost every
/// session. The blob only ever comes from this binary's predecessor over an
/// inherited descriptor, never from a peer, so the limit guards nothing.
fn parse_unbounded<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, BlobError> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    de.disable_recursion_limit();
    let value = T::deserialize(&mut de).map_err(BlobError::Deserialize)?;
    de.end().map_err(BlobError::Deserialize)?;
    Ok(value)
}

#[derive(Deserialize)]
struct VersionProbe {
    version: u32,
}

/// Monotonic id allocators that must survive the restart so post-upgrade
/// allocations never collide with restored wire ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    /// Next session wire id (`IdBridge`'s allocator).
    pub next_session_wire_id: u32,
    /// Next terminal/pane wire id.
    pub next_terminal_wire_id: u32,
    /// Next window wire id.
    pub next_window_wire_id: u32,
    /// Next session-touch timestamp (resolves `AttachTarget::Last`).
    pub next_touch_timestamp: u64,
    /// The instance token naming the terminal id space (ADR-0109); it must
    /// change exactly when the allocators start over. `None` from an older
    /// image, which keeps the fresh token the new image minted.
    #[serde(default)]
    pub server_instance: Option<[u8; 16]>,
}

/// A session in the blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionBlob {
    /// Stable wire id.
    pub wire_id: u32,
    /// User-facing session name.
    pub name: String,
    /// Member windows, in order, by wire id.
    pub window_wire_ids: Vec<u32>,
    /// Active window wire id, if any.
    pub active_window: Option<u32>,
    /// Creation time as nanoseconds since the Unix epoch (best-effort
    /// fidelity; `0` if unknown).
    #[serde(default)]
    pub created_at_unix_nanos: u128,
    /// Last-touched monotonic timestamp, if the session was ever touched.
    #[serde(default)]
    pub last_touched: Option<u64>,
    /// Frozen session-creation directory (cwd-inheritance = session-root).
    #[serde(default)]
    pub root: Option<PathBuf>,
    /// Whether the session survives its last window (ADR-0105). Additive: a
    /// blob from an image that predates keep-empty sessions reads as `false`.
    #[serde(default)]
    pub keep_empty: bool,
    /// The session record's key in [`StateBlob::org`]. Additive.
    #[serde(default, with = "as_row")]
    pub key: Option<phux_core::SessionKey>,
}

/// A window in the blob.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowBlob {
    /// Stable wire id.
    pub wire_id: u32,
    /// Owning session's wire id.
    pub session_wire_id: u32,
    /// Member panes, in insertion order, by wire id.
    pub pane_wire_ids: Vec<u32>,
    /// Active pane wire id, if any.
    pub active_resource: Option<u32>,
    /// The split-tree layout an older image wrote. Never read: the
    /// arrangement in [`StateBlob::org`] is the layout.
    #[serde(default)]
    pub layout: Option<LayoutBlob>,
    /// Most-recent working directory (cwd-inheritance = last-cwd-per-window).
    #[serde(default)]
    pub last_cwd: Option<PathBuf>,
}

/// A pane in the blob: its metadata plus the PTY handoff and rebuild snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneBlob {
    /// Stable wire id.
    pub wire_id: u32,
    /// Owning window's wire id.
    pub window_wire_id: u32,
    /// Grid width in cells.
    pub cols: u16,
    /// Grid height in cells.
    pub rows: u16,
    /// Per-cell pixel size, if any client ever reported pixel metrics.
    #[serde(default)]
    pub cell_px: Option<(u16, u16)>,
    /// Working directory.
    pub cwd: PathBuf,
    /// User-set title, if any: what `GET_STATE` reports as `title`. Never
    /// the program's OSC title, which rides in [`osc_title`](Self::osc_title).
    #[serde(default)]
    pub title: Option<String>,
    /// The program's live OSC 0/2 title, if it set one. The resumed image
    /// replays it into the rebuilt terminal engine (what `GET_SCREEN`
    /// reports), never into [`title`](Self::title).
    #[serde(default)]
    pub osc_title: Option<String>,
    /// The `TERM` the child was spawned with.
    pub term: String,
    /// PID of the child, re-adopted via `waitpid` after the re-exec
    /// (`execve` preserves parentage). `None` for a no-PTY pane.
    #[serde(default)]
    pub child_pid: Option<i32>,
    /// PTY master descriptor (its `FD_CLOEXEC` is cleared before the re-exec).
    /// `None` for a no-PTY pane.
    #[serde(default)]
    pub master_fd: Option<RawFd>,
    /// Replayable viewport snapshot (`ED 2` + cells + cursor/mode epilogue),
    /// the same bytes the synthesizer hands a freshly-attaching client.
    pub vt_replay_bytes: Vec<u8>,
    /// Replayable scrollback history that precedes the viewport, or empty.
    #[serde(default)]
    pub scrollback_bytes: Vec<u8>,
    /// How the process ended, for a pane retained after its exit (ADR-0124);
    /// the resumed image closes it with `SERVER_SHUTDOWN` carrying this exit.
    #[serde(default)]
    pub retained_exit: Option<RetainedExitBlob>,
    /// Seconds a still-running pane asked to be retained after its process
    /// exits (ADR-0124), so the request survives the upgrade.
    #[serde(default)]
    pub retain_secs: Option<u32>,
    /// The question a person has not answered yet, if any. Additive.
    #[serde(default, with = "as_row")]
    pub asked: Option<phux_agent_session::asked::AskedState>,
    /// The resource record's key in [`StateBlob::org`]. Additive.
    #[serde(default, with = "as_row")]
    pub key: Option<phux_core::ResourceKey>,
    /// The pane's OSC 7577 token. Debug output redacts it. Additive.
    #[serde(default, with = "as_row", skip_serializing_if = "Option::is_none")]
    pub program_resume_token: Option<phux_terminal_api::handoff::RedactedToken>,
    /// The pane's `phux.agent/v1` record and who owns it, so its agent keeps
    /// its kind and name. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_record: Option<AgentRecordBlob>,
}

/// A pane's carried `phux.agent/v1` value and its arbiter marks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRecordBlob {
    /// The stored record bytes.
    pub value: Vec<u8>,
    /// Who owns which of its fields.
    #[serde(default, with = "as_row")]
    pub marks: phux_agent_session::state::Marks,
}

/// An `AgentSession` in the blob (ADR-0103): its identity, derived state,
/// and the record stream a resumed engine continues from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionBlob {
    /// Stable wire id, from the same allocator as pane wire ids, so an
    /// integration's `@N` handle keeps naming the session.
    pub wire_id: u32,
    /// Wire id of the parent pane, which must be in [`StateBlob::panes`].
    pub parent_wire_id: u32,
    /// Harness that produces the session's records, e.g. `claude`.
    pub provider: String,
    /// The provider's own opaque session id, when it supplied one.
    #[serde(default)]
    pub native_id: Option<String>,
    /// The state the stream last derived (`working`, `blocked`, `done`).
    #[serde(default)]
    pub state: Option<String>,
    /// The record counter at the cut; the resumed engine stamps
    /// `base_seq + 1` next.
    pub base_seq: u64,
    /// Records retention had evicted before the cut.
    #[serde(default)]
    pub dropped: u64,
    /// Whether the session already recorded `session_end`.
    #[serde(default)]
    pub ended: bool,
    /// The retained records, oldest first, each a stamped JSONL line. Bounded
    /// by the old image's `defaults.agent-log-bytes` ring; the resumed ring
    /// re-prunes to its own ceiling.
    #[serde(default)]
    pub records: Vec<String>,
    /// Atomic native append receipts independent of record retention.
    #[serde(default, with = "as_row")]
    pub native_publications: Vec<phux_agent_session::session::NativeAppendAccepted>,
    /// Monotonic native publication cursor, including evicted receipts.
    #[serde(default)]
    pub native_publication_high_water: u64,
    /// The resource record's key in [`StateBlob::org`]. Additive.
    #[serde(default, with = "as_row")]
    pub key: Option<phux_core::ResourceKey>,
}

/// One agent session's record stream at its upgrade cut: the part of an
/// [`AgentSessionBlob`] only the engine knows. Not serialized.
#[derive(Debug, Clone, Default)]
pub(crate) struct AgentStreamCut {
    /// See [`AgentSessionBlob::base_seq`].
    pub(crate) base_seq: u64,
    /// See [`AgentSessionBlob::dropped`].
    pub(crate) dropped: u64,
    /// See [`AgentSessionBlob::ended`].
    pub(crate) ended: bool,
    /// See [`AgentSessionBlob::records`].
    pub(crate) records: Vec<String>,
    /// See [`AgentSessionBlob::native_publications`].
    pub(crate) native_publications: Vec<phux_agent_session::session::NativeAppendAccepted>,
    /// See [`AgentSessionBlob::native_publication_high_water`].
    pub(crate) native_publication_high_water: u64,
}

/// A retained pane's exit record (ADR-0124), as the upgrade blob carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetainedExitBlob {
    /// `_exit(n)` status, when known.
    #[serde(default)]
    pub exit_status: Option<i32>,
    /// The terminating signal, when known.
    #[serde(default)]
    pub signal: Option<i32>,
    /// When the process exited, Unix milliseconds.
    pub exited_at_ms: u64,
    /// When the old image would have purged it, Unix milliseconds.
    pub retained_until_ms: u64,
}

/// A serializable mirror of [`LayoutNode`](phux_core::LayoutNode),
/// with panes referenced by wire id instead of core `ResourceId`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LayoutBlob {
    /// A single pane, by wire id.
    Leaf(u32),
    /// An interior split between two children.
    Split {
        /// Split axis.
        dir: SplitDirBlob,
        /// Fraction of the parent given to `left`/`top`, in `(0.0, 1.0)` as
        /// `phux_core` enforces (ADR-0012); the blob validates nothing.
        ratio: f32,
        /// Left (horizontal) / top (vertical) child.
        left: Box<Self>,
        /// Right (horizontal) / bottom (vertical) child.
        right: Box<Self>,
    },
}

/// Serializable mirror of
/// [`SplitDir`](phux_core::SplitDir).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirBlob {
    /// Side-by-side.
    Horizontal,
    /// Stacked.
    Vertical,
}

/// Printed by a binary that ran [`preflight`]. Without it the candidate
/// predates the check and ignored the request.
pub const PREFLIGHT_PASSED: &str = "upgrade-blob-readable";

/// Whether this image could rebuild its records from `bytes`.
///
/// A candidate binary answers this before the running image commits to the
/// re-exec, the last moment a refusal costs nothing. It proves the blob, not
/// the machine: opening the store and adopting descriptors can still fail in
/// the resume.
///
/// # Errors
/// Why the blob would not resume, for the operator.
pub fn preflight(bytes: &[u8]) -> Result<(), String> {
    let blob = StateBlob::from_bytes(bytes).map_err(|error| error.to_string())?;
    crate::state::upgrade_blob::dry_run_records(&blob).map_err(|error| error.to_string())
}

#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod tests;
