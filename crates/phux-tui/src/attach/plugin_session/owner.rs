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
    /// Only constructor `WouldBlock` is retried: the shared starter has not
    /// spawned a child on Err. Never retry a native Open or failed preservation.
    pub(in crate::attach) async fn start(
        catalog: phux_plugin::catalog::CatalogSnapshot,
        request: phux_plugin::PluginActionRequest,
    ) -> Result<Self, String> {
        tokio::task::spawn_blocking(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            loop {
                match phux_plugin::session::start_catalog_action_session(
                    &catalog,
                    &request,
                    super::CAPABILITIES,
                ) {
                    Err(phux_plugin::PluginActionError::Io(error))
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    result => return result.map(Self::from).map_err(|error| error.to_string()),
                }
            }
        })
        .await
        .map_err(|error| error.to_string())?
    }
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
    pub(in crate::attach) fn invocation_lease(&self) -> Option<phux_plugin::InvocationLease> {
        self.0.as_ref().map(ActionSession::invocation_lease)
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
}
