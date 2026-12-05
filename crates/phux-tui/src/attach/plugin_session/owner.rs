//! Retains the native endpoint/courier during async cleanup. Once moved into
//! teardown, every access is closed-safe rather than panicking on an empty slot.
use phux_plugin::{
    ActionSession,
    session::SessionOutput,
    wire::{EffectReply, EffectRequest},
};
use tokio::sync::{mpsc, oneshot};

pub(in crate::attach) struct OwnedSession(Option<ActionSession>);
impl From<ActionSession> for OwnedSession {
    fn from(session: ActionSession) -> Self {
        Self(Some(session))
    }
}
impl OwnedSession {
    pub(super) const fn take(&mut self) -> Option<ActionSession> {
        self.0.take()
    }
    pub(in crate::attach) fn is_retired(&self) -> bool {
        self.0.as_ref().is_none_or(ActionSession::is_retired)
    }
    pub(in crate::attach) fn cancel(&self) {
        if let Some(session) = &self.0 {
            session.cancel();
        }
    }
    pub(in crate::attach) fn invocation_path(&self) -> Option<&std::path::Path> {
        self.0.as_ref().map(ActionSession::invocation_path)
    }
    pub(in crate::attach) fn try_finish(
        &mut self,
    ) -> Result<SessionOutput, oneshot::error::TryRecvError> {
        self.0
            .as_mut()
            .ok_or(oneshot::error::TryRecvError::Closed)?
            .try_finish()
    }
    pub(in crate::attach) fn try_next_request(
        &mut self,
    ) -> Result<EffectRequest, mpsc::error::TryRecvError> {
        self.0
            .as_mut()
            .ok_or(mpsc::error::TryRecvError::Disconnected)?
            .try_next_request()
    }
    pub(in crate::attach) fn try_reply(
        &self,
        reply: EffectReply,
    ) -> Result<(), mpsc::error::TrySendError<EffectReply>> {
        match &self.0 {
            Some(session) => session.try_reply(reply),
            None => Err(mpsc::error::TrySendError::Closed(reply)),
        }
    }
    pub(super) async fn finish(
        &mut self,
    ) -> Option<Result<SessionOutput, oneshot::error::RecvError>> {
        Some(self.0.as_mut()?.finish().await)
    }
}
