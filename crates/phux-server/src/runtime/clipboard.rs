//! A pane's process reaches the clipboard of the person typing into it
//! (`CLIPBOARD_COPY`, `CLIPBOARD_PASTE`, `CLIPBOARD_REFUSE`, behind
//! `features_ext2.CLIPBOARD`; `phux_protocol::clipboard`).
//!
//! One client hears of a request: the one a link request goes to
//! ([`super::open_url`]), if it offered `CLIPBOARD`. A paste waits in
//! `ServerState`, one per pane, for that client's `CLIPBOARD_REPLY` or
//! `CLIPBOARD_REFUSE`.

use std::collections::HashMap;

use phux_protocol::clipboard::ClipboardRefusal;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_protocol::input::paste::ClipboardData;
use tokio::sync::oneshot;

use crate::state::ClientId;

type Answer = Result<ClipboardData, ClipboardRefusal>;

/// One paste waiting on `client`'s answer.
#[derive(Debug)]
struct Pending {
    client: ClientId,
    answer: oneshot::Sender<Answer>,
}

/// The server's waiting pastes, by the pane they come from.
#[derive(Debug, Default)]
pub(crate) struct Pastes {
    pending: HashMap<WireResourceId, Pending>,
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
