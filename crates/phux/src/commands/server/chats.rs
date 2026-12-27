//! The chats of this server, and how agents get what is said there.

use std::path::Path;
use std::sync::Arc;

use phux_chat::{Chats, Mail, Post};
use phux_resource::creator::Creator;
use phux_work::{Error, OperationId, SendMail, Sent};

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
        brought(coord::open_store()?.send_mail(letter))
    }
}

/// Another letter by the same operation is this one, as the chat wrote it
/// before it had another number or phux another version. They have it.
fn brought(sent: Result<Sent, Error>) -> Result<(), String> {
    match sent {
        Ok(_) | Err(Error::OperationConflict { .. }) => Ok(()),
        Err(why) => Err(why.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_that_they_have_is_not_brought_again() {
        let operation_id = "0123456789abcdef0123456789abcdef".to_owned();
        assert_eq!(
            brought(Err(Error::OperationConflict { operation_id })),
            Ok(())
        );
        assert!(brought(Err(Error::Busy)).is_err());
    }

    /// The longest letter of a chat, in a store of its own.
    #[test]
    fn the_longest_letter_fits_the_store() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut store = phux_work::Store::open(&dir.path().join("work.db"))?;
        let sent = store.send_mail(&SendMail {
            thread: THREAD.to_owned(),
            from: "@7".to_owned(),
            to: vec!["@12".to_owned()],
            body: "x".repeat(phux_chat::MOST_LETTER_BYTES),
            operation_id: OperationId::derive_bytes(b"one"),
        });
        assert_eq!(brought(sent), Ok(()));
        Ok(())
    }
}
