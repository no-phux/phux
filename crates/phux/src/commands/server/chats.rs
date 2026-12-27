//! The chats of this server, and how agents get what is said there.

use std::path::Path;
use std::sync::Arc;

use phux_chat::{Chats, Mail, Post};
use phux_resource::creator::Creator;
use phux_work::{OperationId, SendMail};

use crate::commands::coord;

/// The thread of all letters that come from a chat.
const THREAD: &str = "chat";

/// The creator of chats, whose files are beside the store of the server.
pub(super) fn chats(dir: &Path) -> Arc<dyn Creator> {
    let owner = std::env::var("USER").unwrap_or_default();
    let owner = if owner.is_empty() { "owner" } else { &owner };
    Arc::new(Chats::new(dir.join("chats"), owner, Arc::new(ByMail)))
}

/// As `phux mail send` does it, in the same store.
#[derive(Debug)]
struct ByMail;

impl Post for ByMail {
    fn send(&self, mail: Mail) -> Result<(), String> {
        let letter = SendMail {
            thread: THREAD.to_owned(),
            from: mail.from,
            to: mail.to,
            body: mail.body,
            operation_id: OperationId::derive_bytes(mail.operation.as_bytes()),
        };
        let sent = coord::open_store()?.send_mail(letter);
        sent.map(drop).map_err(|why| why.to_string())
    }
}
