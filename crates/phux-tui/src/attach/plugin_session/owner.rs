//! Retains the private courier until asynchronous presentation cleanup ends.
use phux_plugin::ActionSession;
use std::ops::{Deref, DerefMut};

pub(in crate::attach) struct OwnedSession(Option<ActionSession>);
impl From<ActionSession> for OwnedSession {
    fn from(session: ActionSession) -> Self {
        Self(Some(session))
    }
}
impl Deref for OwnedSession {
    type Target = ActionSession;
    fn deref(&self) -> &ActionSession {
        self.0
            .as_ref()
            .expect("session owner is only taken during Drop")
    }
}
impl DerefMut for OwnedSession {
    fn deref_mut(&mut self) -> &mut ActionSession {
        self.0
            .as_mut()
            .expect("session owner is only taken during Drop")
    }
}
impl OwnedSession {
    pub(super) fn take(&mut self) -> Option<ActionSession> {
        self.0.take()
    }
}
