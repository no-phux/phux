//! Normative stdio-v1 JSON-lines wire types. No socket, method name or authority is accepted.
use crate::{ActionContext, ActionTarget};
pub use phux_config::plugin::{Capability, PluginPanePlacement};
use serde::{Deserialize, Serialize};

/// Maximum UTF-8 bytes per JSON line, excluding newline.
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// Maximum number of selectable rows or pane facts.
pub const MAX_ITEMS: usize = 256;
/// Maximum cumulative child stdout per invocation (stderr has a separate frame-size cap).
pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// Maximum effects in one invocation.
pub const MAX_REQUESTS: u64 = 128;
/// Maximum path-search query UTF-8 bytes; empty queries are permitted.
pub const MAX_PATH_QUERY_BYTES: usize = 1024;
/// Maximum number of returned paths.
pub const MAX_PATHS: usize = 128;
/// Maximum UTF-8 bytes in one returned path.
pub const MAX_PATH_BYTES: usize = 1024;
/// Total UTF-8 bytes across paths. Sixfold JSON escaping plus array/host
/// overhead still fits a 64 KiB reply at the maximum count.
pub const MAX_PATH_TOTAL_BYTES: usize = 8 * 1024;
/// Maximum screen UTF-8 bytes. Sixfold JSON escaping leaves room for framing.
pub const MAX_SCREEN_BYTES: usize = 8 * 1024;
/// Recommended maximum atomically published presentation-data file size.
/// Trusted child processes remain responsible for bounding their own files.
pub const MAX_PRESENTATION_BYTES: usize = MAX_FRAME_BYTES;

/// Host's first message. Context contains facts, never private admission tokens.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    /// Exactly one hello before requests are read.
    Hello {
        /// Protocol version.
        protocol: &'static str,
        /// Immutable captured caller facts.
        context: Box<ActionContext>,
        /// Intersection of manifest requests and adapter support.
        capabilities: Vec<Capability>,
        /// Persistent state outside the package.
        state_path: std::path::PathBuf,
        /// Private ephemeral presentation directory, never an authority credential.
        invocation_path: std::path::PathBuf,
    },
    /// Correlated reply to a child request.
    Reply(EffectReply),
}

/// Child stdout contains only these frames, with one request pending at a time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChildMessage {
    /// IDs start at one and increase by exactly one. No pipelining or retries.
    Request {
        /// Sequential request ID.
        id: u64,
        /// One typed effect.
        effect: Effect,
    },
    /// End the dialogue; child must then exit successfully.
    Complete {
        /// Optional bounded diagnostic summary.
        #[serde(default)]
        message: String,
    },
}

/// A bounded picker row. Stable ID, not its displayed label, is returned.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PickItem {
    /// Plugin-owned stable row ID.
    pub id: String,
    /// Searchable label.
    pub label: String,
    /// Optional display detail.
    #[serde(default)]
    pub detail: String,
}

/// Arrangement-local resize direction.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResizeDirection {
    /// Move left boundary.
    Left,
    /// Move right boundary.
    Right,
    /// Move upper boundary.
    Up,
    /// Move lower boundary.
    Down,
}

// Serde ignores extra fields on internally tagged unit variants. Decode their
// payload as an empty struct so the same strict field policy applies to them.
fn empty_effect<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}

    Empty::deserialize(deserializer)?;
    Ok(())
}

/// Client-owned effect execution. The runtime only bounds and transports these.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// Searchable selection on this client.
    Pick {
        /// Dialog title.
        title: String,
        /// Bounded stable rows.
        items: Vec<PickItem>,
    },
    /// Text entry on this client.
    Input {
        /// Dialog title.
        title: String,
        /// Initial text.
        #[serde(default)]
        initial: String,
    },
    /// Facts for the captured session only.
    #[serde(deserialize_with = "empty_effect")]
    ReadPanes,
    /// Observe text from the originally captured pane through ordinary admission.
    #[serde(deserialize_with = "empty_effect")]
    ReadScreen,
    /// Authorized path search against captured HOST/cwd/route, never a remote
    /// pane's cwd on the invoking client's local filesystem.
    ListPaths {
        /// Bounded literal/fuzzy search needle, never a directory/navigation
        /// expression. `/`, `../` and `~/` do not replace captured root/cwd/host.
        query: String,
    },
    /// Exact visible pane; adapter must revalidate captured scope.
    FocusPane {
        /// Connection-relative pane handle within captured session.
        pane: String,
    },
    /// Resize captured pane in this client's arrangement.
    ResizePane {
        /// Direction.
        direction: ResizeDirection,
        /// Positive layout units, at most 100.
        amount: u16,
    },
    /// Manifest-declared pane against the captured anchor.
    OpenPane {
        /// Plugin-local pane template ID.
        pane: String,
        /// Requested placement.
        placement: PluginPanePlacement,
    },
    /// Only an invocation-owned opaque presentation handle.
    ClosePane {
        /// Previously returned owned handle.
        handle: String,
    },
    /// Untrusted text to the originally captured execution, never current focus.
    Paste {
        /// Text admitted through ordinary input policy.
        text: String,
    },
    /// Bounded client-local notice.
    Notify {
        /// Notice text.
        message: String,
        /// Error styling only, not a process outcome.
        #[serde(default)]
        error: bool,
    },
}

impl Effect {
    /// Capability required for this effect.
    #[must_use]
    pub const fn capability(&self) -> Capability {
        match self {
            Self::Pick { .. } => Capability::ClientPick,
            Self::Input { .. } => Capability::ClientInput,
            Self::ReadPanes | Self::ReadScreen => Capability::PanesRead,
            Self::ListPaths { .. } => Capability::PathsRead,
            Self::FocusPane { .. } => Capability::PanesFocus,
            Self::ResizePane { .. } => Capability::PanesResize,
            Self::OpenPane { .. } => Capability::PanesOpen,
            Self::ClosePane { .. } => Capability::PanesClose,
            Self::Paste { .. } => Capability::PanesPaste,
            Self::Notify { .. } => Capability::ClientNotify,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Pick { items, .. } => validate_items(items),
            Self::ListPaths { query } => validate_path_query(query),
            Self::ResizePane { amount, .. } if !(1..=100).contains(amount) => {
                Err("resize amount must be 1..=100".into())
            }
            _ => Ok(()),
        }
    }
}

fn validate_path_query(query: &str) -> Result<(), String> {
    if query.len() > MAX_PATH_QUERY_BYTES || query.contains('\0') {
        return Err("path query exceeds limit or contains NUL".into());
    }
    Ok(())
}

fn validate_items(items: &[PickItem]) -> Result<(), String> {
    if items.len() > MAX_ITEMS {
        return Err("too many picker items".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        if item.id.is_empty() || !seen.insert(&item.id) {
            return Err("empty or duplicate picker item ID".into());
        }
    }
    Ok(())
}

/// One captured-session pane fact. These facts do not authorize an effect.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PaneFact {
    /// Exact connection-relative pane handle.
    pub pane: String,
    /// Captured identity facts available to the adapter.
    pub target: ActionTarget,
    /// Display title.
    pub title: String,
    /// Observed working directory, if available.
    pub cwd: Option<String>,
    /// Observed agent kind, if available.
    pub agent: Option<String>,
    /// Observed agent state, if available.
    pub state: Option<String>,
}

/// Typed successful effect value.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectValue {
    /// Stable picker ID.
    Pick {
        /// Selected item ID.
        id: String,
    },
    /// Submitted text.
    Input {
        /// Entered text.
        text: String,
    },
    /// Bounded session facts plus the original captured pane, if still present.
    Panes {
        /// Visible session panes.
        panes: Vec<PaneFact>,
        /// Snapshot of captured pane, never later focus.
        captured: Option<Box<PaneFact>>,
    },
    /// Authorized path-search results for the captured scope only.
    Paths {
        /// Bounded nonempty unique paths, never containing NUL.
        paths: Vec<String>,
        /// True when ordinary search or adapter bounds omitted results.
        truncated: bool,
    },
    /// Ordinary observe text from the captured pane, never later focus.
    Screen {
        /// Bounded UTF-8 screen text.
        text: String,
        /// True when ordinary observe or adapter bounds omitted text.
        truncated: bool,
    },
    /// Client-local focus applied.
    Focused,
    /// Client-local resize applied.
    Resized,
    /// Invocation-owned presentation handle.
    Opened {
        /// Opaque handle usable only by this invocation.
        handle: String,
    },
    /// Owned presentation closed.
    Closed,
    /// Input was acknowledged through normal admission.
    Pasted,
    /// Notice presented.
    Notified,
}

/// A correlated, explicit result. Unknown delivery must never be retried blindly.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectResult {
    /// Effect completed with an actual typed result.
    Success {
        /// Effect-specific value.
        value: EffectValue,
    },
    /// User or invocation cancelled.
    Cancelled {
        /// Human-readable reason.
        reason: String,
    },
    /// Adapter cannot provide this presentation capability.
    Unsupported {
        /// Precise reason.
        reason: String,
    },
    /// Scope or input admission refused.
    Refused {
        /// Precise reason.
        reason: String,
    },
    /// Captured connection/catalog/target was replaced.
    Stale {
        /// Precise reason.
        reason: String,
    },
    /// Delivery could not be determined; do not fabricate success or retry.
    UnknownDelivery {
        /// Precise reason.
        reason: String,
    },
    /// Invalid framing or adapter response.
    ProtocolFailure {
        /// Precise reason.
        reason: String,
    },
}

/// Child request forwarded to the invoking adapter; owns no UI references.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EffectRequest {
    /// Sequential correlation ID.
    pub id: u64,
    /// Effect requiring private adapter admission.
    pub effect: Effect,
}

/// Exactly one response to a pending request.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EffectReply {
    /// Echo the pending request ID.
    pub id: u64,
    /// Structured outcome.
    pub result: EffectResult,
}
