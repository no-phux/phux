//! The server's registry of forwards' listeners (`FORWARD_LISTEN`,
//! `FORWARD_ANNOUNCE`, `FORWARD_LIST`, `FORWARD_STOP`, behind
//! `features_ext2.FORWARD_REGISTRY`; `docs/ssh.md#forwarding-a-port`).
//!
//! It lives in `ServerState`, so every connection lists and stops the same
//! listeners in one lock. A server listener (`-R`) is registered with the
//! token that stops its accept tasks and the [`Traffic`] its forwards count
//! into; a client's own listener (`-L`) is only a record. Ids are never
//! reused within a server process.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use phux_protocol::forward::{ForwardDirection, ForwardSpec};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::slots::Traffic;
use crate::state::{ClientId, Outbound};

/// What only a server listener has.
#[derive(Debug)]
pub(super) struct Serving {
    /// Cancelling it ends the listener's accept tasks, and so its sockets.
    pub(super) stop: CancellationToken,
    pub(super) traffic: Arc<Traffic>,
}

#[derive(Debug)]
struct Entry {
    client: ClientId,
    direction: ForwardDirection,
    spec: ForwardSpec,
    since_ms: u64,
    /// The owner's mailbox, for `forward_stopped`.
    out_tx: mpsc::Sender<Outbound>,
    /// The owner's connection: a `forward_stopped` waits for room in its
    /// mailbox until it ends.
    token: CancellationToken,
    /// `Some` exactly for a server listener.
    serving: Option<Serving>,
}

/// Every registered listener on this server.
#[derive(Debug, Default)]
pub(crate) struct Registry {
    listeners: BTreeMap<u64, Entry>,
    last_id: u64,
    /// The `forward_stopped` notices each owner is still owed, oldest
    /// first, while its one delivery task waits for room in its mailbox.
    owed: HashMap<ClientId, VecDeque<u64>>,
}

/// The longest prefix of `text` within `max` bytes, on a character boundary.
pub(crate) fn shorten(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// How many owners are owed a notice now.
#[cfg(test)]
pub(super) fn owed_owners(state: &SharedState) -> usize {
    state.with(|s| s.forward_registry().owed.len())
}

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
