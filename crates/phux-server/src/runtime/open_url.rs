//! Opening a pane's link on the machine of the person typing into it
//! (`OPEN_URL`, `OPEN_URL_REPLY`, behind `features_ext.OPEN_URL`;
//! `docs/ssh.md#opening-links`).
//!
//! One client hears of a request: the attached one that last typed into the
//! pane, if it can write there and offered `OPEN_URL` at `HELLO`. The table
//! lives in `ServerState`, so each step is one lock.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId as WireResourceId;
use tokio::sync::oneshot;

use crate::state::ClientId;

/// One request waiting on `client`'s answer.
#[derive(Debug)]
struct Pending {
    terminal: WireResourceId,
    client: ClientId,
    answer: oneshot::Sender<bool>,
}

/// The server's waiting requests, by id.
#[derive(Debug, Default)]
pub(crate) struct OpenUrls {
    pending: HashMap<u64, Pending>,
    /// Never reused within a server process.
    last_id: u64,
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod tests;
