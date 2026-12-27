//! Delegated agent credentials (ADR-0163 §5).
//!
//! A launcher mints a credential an agent acts through: at most
//! `AGENT_VERBS`, on the launcher's session only, `on_behalf_of` the
//! launcher's human, for a bounded lifetime. Delegation only narrows: every
//! verb must be one the launcher holds on that whole session, so `SIGNAL`,
//! `TERMINATE`, `ORGANIZE` and `CREATE` are never delegated. `BIND` is: the
//! agent may attach, take a free input lease (never a human's), and report its
//! own state.
//!
//! The ledger lives only in memory and names its session by wire id: a hot
//! upgrade carries it, a cold restart (which renumbers sessions) revokes every
//! credential, and deleting a session revokes its credentials at once.

use std::collections::HashMap;
use std::os::fd::RawFd;
use std::path::PathBuf;

use jiff::Timestamp;
use phux_core::PrincipalId;
use phux_core::ids::SessionId;
use phux_protocol::kinds::Verbs;

/// One delegated credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DelegatedCredential {
    /// The credential id, `delegated:` then 32 hex digits.
    pub id: String,
    /// The session it is scoped to.
    pub session: SessionId,
    /// That session's wire id: the `group:` selector of its grant.
    pub group: u32,
    /// The delegated verbs.
    pub verbs: Verbs,
    /// The human whose grant it exercises.
    pub on_behalf_of: PrincipalId,
    /// The principal that minted it (the human, or a delegate narrowing its
    /// own grant).
    pub delegator: PrincipalId,
    /// When it stops admitting anything.
    pub expires_at: Timestamp,
}

/// The live delegated credentials, by id. Withdrawn and lapsed ones are
/// dropped, so a lookup that misses refuses.
#[derive(Debug, Default)]
pub(crate) struct DelegationTable {
    live: HashMap<String, DelegatedCredential>,
    /// Each credential's own socket, once opened.
    listeners: HashMap<String, Listener>,
    /// The credential each `DELEGATE_AGENT` operation minted, so a retry
    /// answers it instead of minting another.
    operations: HashMap<[u8; 16], String>,
}

/// A delegated credential's open socket.
#[derive(Debug)]
struct Listener {
    /// Where it is bound.
    path: PathBuf,
    /// The listening descriptor, which a hot upgrade hands on.
    fd: RawFd,
    /// Closes it.
    close: tokio_util::sync::CancellationToken,
}
