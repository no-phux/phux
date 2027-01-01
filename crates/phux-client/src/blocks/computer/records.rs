//! What a computer has, as far as it was read.

use std::collections::BTreeMap;

use phux_client_core::blocks::{HostView, Mirror, SessionView};
use phux_core::SessionKey;

/// The lists of a host, and the sessions that are followed. What was read
/// stays while the computer is away.
#[derive(Debug, Default)]
pub struct Records {
    pub(super) host: Mirror<HostView>,
    pub(super) sessions: BTreeMap<SessionKey, Mirror>,
}

impl Records {
    /// Every session, once they were read.
    #[must_use]
    pub const fn host(&self) -> Option<&HostView> {
        self.host.view()
    }

    /// A session that is followed, once it was read.
    #[must_use]
    pub fn session(&self, session: SessionKey) -> Option<&SessionView> {
        self.sessions.get(&session)?.view()
    }

    /// Whether that session was here and is gone.
    #[must_use]
    pub fn is_gone(&self, session: SessionKey) -> bool {
        self.sessions.get(&session).is_some_and(Mirror::is_gone)
    }

    /// Every session that is followed: the one that is shown, and those that
    /// need somebody.
    pub fn followed(&self) -> impl Iterator<Item = &SessionView> {
        self.sessions.values().filter_map(Mirror::view)
    }
}
