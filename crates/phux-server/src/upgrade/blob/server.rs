//! What the server itself carries beside the tree and its engines.

use std::os::fd::RawFd;

use serde::{Deserialize, Serialize};

use crate::org_store::v1::as_row;

/// One carried delegated agent credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DelegationBlob {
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
pub(crate) struct MetadataBlob {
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

/// One close waiting out its grace (`HOLD_CLOSE`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct HeldCloseBlob {
    /// The session.
    #[serde(with = "as_row")]
    pub session: phux_core::SessionKey,
    /// The resources that close.
    #[serde(with = "as_row")]
    pub resources: Vec<phux_core::ResourceKey>,
    /// Whether the session ends too.
    pub end_session: bool,
    /// How much of the grace is left. Not a time of day: a clock that is set
    /// meanwhile must neither end it early nor keep it.
    pub left_ms: u64,
    /// The session's layout before the close, to put them back from. None for
    /// a close that changed no layout.
    #[serde(default, with = "as_row")]
    pub before: Vec<phux_core::Arrangement>,
    /// Who asked for it.
    #[serde(with = "as_row")]
    pub by: phux_core::Actor,
    /// Who asked for it as a close of panes only, when closing their session
    /// later made it end that too.
    #[serde(default, with = "as_row")]
    pub panes_by: Option<phux_core::Actor>,
    /// The resource that last took input, to make current again.
    #[serde(default, with = "as_row")]
    pub recent: Option<phux_core::ResourceKey>,
}
