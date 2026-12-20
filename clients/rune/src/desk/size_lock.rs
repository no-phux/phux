//! The view size lock: while this window holds it, other clients viewing
//! the session no longer resize its panes (`phux.view.size-lock/v1`).
//!
//! The server ends the lock with the attachment, so a held lock is claimed
//! again on every `ATTACHED`.

use phux_client_runtime::control::SizedBy;
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::{Scope, VIEW_SIZE_LOCK_KEY};

use super::{Desk, NoticeKind};
use crate::palette::{Item, Target};

#[derive(Debug, Default)]
pub(crate) struct ViewSize {
    /// Reclaim the lock on every attachment while this is set.
    pub(crate) locked: bool,
    /// The current attachment, for filtering our own sizing records.
    pub(crate) own_client: Option<ClientId>,
}

/// The palette row that flips the lock.
pub(super) fn item(locked: bool) -> Item {
    let (title, detail) = if locked {
        ("Unlock view size", "let other clients resize these panes")
    } else {
        (
            "Lock view size",
            "keep these pane sizes whoever else watches",
        )
    };
    Item {
        title: title.to_owned(),
        detail: detail.to_owned(),
        kind: "size-lock",
        target: Target::SizeLock(!locked),
    }
}

impl Desk {
    /// Who sized `terminal`, when another client's view set its grid size.
    pub(crate) fn sized_by(&self, terminal: &ResourceId) -> Option<&SizedBy> {
        let sizer = self
            .connection
            .topology
            .as_ref()?
            .pane(terminal)?
            .sized_by
            .as_ref()?;
        (!sizer.is_own(self.connection.view_size.own_client)).then_some(sizer)
    }

    /// Claim or release the view size lock.
    pub(crate) fn set_size_lock(&mut self, locked: bool) {
        if self.connection.client.is_none() {
            self.say_not_connected();
            return;
        }
        self.connection.view_size.locked = locked;
        self.claim_size_lock(locked);
        let words = if locked {
            "View size locked"
        } else {
            "View size unlocked"
        };
        self.say(NoticeKind::Info, words);
    }

    /// Write the lock for this window's attachment.
    pub(super) fn claim_size_lock(&self, locked: bool) {
        if let Some(client) = &self.connection.client {
            let key = VIEW_SIZE_LOCK_KEY.to_owned();
            let value = if locked { "true" } else { "false" };
            client.with_control(|control| control.set_metadata(Scope::Global, key, value.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_offers_the_other_state() {
        assert!(matches!(item(false).target, Target::SizeLock(true)));
        assert_eq!(item(true).title, "Unlock view size");
    }
}
