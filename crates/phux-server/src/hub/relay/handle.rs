//! The producer handle a consumer path uses to reach one satellite relay.

use super::{
    PathQueryResult, RELAY_LIST_DEADLINE, RelayHandle, RelayRequest, SatelliteHost, mpsc, oneshot,
    path_refusal,
};

mod catalog;

impl RelayHandle {
    pub(crate) fn link_epoch(&self) -> u64 {
        self.epoch.unwrap_or_else(|| {
            self.resource_kinds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .epoch
        })
    }

    /// Rejected payloads are not retried; callers need only full versus closed
    /// to settle their retained receipt, path, or consumer mailbox.
    fn try_send(&self, request: RelayRequest) -> Result<(), mpsc::error::TrySendError<()>> {
        let queued = super::QueuedRelayRequest {
            epoch: self.link_epoch(),
            owner: self.owner.clone(),
            request,
        };
        self.tx.try_send(queued).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => mpsc::error::TrySendError::Full(()),
            mpsc::error::TrySendError::Closed(_) => mpsc::error::TrySendError::Closed(()),
        })
    }

    /// The satellite host this handle relays to.
    pub(crate) const fn host(&self) -> &SatelliteHost {
        &self.host
    }

    /// Query paths on this satellite, with a bounded typed refusal on failure.
    pub(crate) async fn path_query(
        &self,
        root: String,
        query: String,
        recursive: bool,
    ) -> PathQueryResult {
        let attempted = root.clone();
        let (reply, rx) = oneshot::channel();
        if let Err(err) = self.try_send(RelayRequest::PathQuery {
            root,
            query,
            recursive,
            reply,
        }) {
            let why = match err {
                mpsc::error::TrySendError::Full(()) => "link is saturated; retry",
                mpsc::error::TrySendError::Closed(()) => "link is down",
            };
            return Err(path_refusal(
                &attempted,
                format!("satellite {} {why}", self.host),
            ));
        }
        match tokio::time::timeout(RELAY_LIST_DEADLINE, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(path_refusal(
                &attempted,
                format!(
                    "satellite {} link dropped before the path results",
                    self.host
                ),
            )),
            Err(_) => Err(path_refusal(
                &attempted,
                format!(
                    "satellite {} did not answer the path query within {}s",
                    self.host,
                    RELAY_LIST_DEADLINE.as_secs()
                ),
            )),
        }
    }
}
