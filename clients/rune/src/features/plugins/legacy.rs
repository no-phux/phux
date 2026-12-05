//! Owned captured legacy lifetime. The shared runner owns argv/env/log/processes;
//! this window owns only its private caller fence and polling/cancellation.
use phux_plugin::{LegacyAction, PluginActionOutput};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Receiver,
};

pub(crate) struct Job {
    pub(crate) generation: u64,
    pub(crate) fence: crate::features::CallerFence,
    pub(crate) starting: Option<Receiver<Result<LegacyAction, String>>>,
    pub(crate) action: Option<LegacyAction>,
    pub(crate) cancel: Arc<AtomicBool>,
}

impl Job {
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(action) = &self.action {
            action.cancel();
        }
    }

    pub(crate) fn poll(&mut self) -> Result<Option<Result<PluginActionOutput, String>>, String> {
        if let Some(result) = super::receive(&mut self.starting) {
            let action = result?;
            if self.cancel.load(Ordering::Acquire) {
                action.cancel();
            }
            self.action = Some(action);
        }
        let Some(action) = self.action.as_mut() else {
            return Ok(None);
        };
        match action.try_finish() {
            Ok(result) => Ok(Some(result.map_err(|error| error.to_string()))),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => Ok(None),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed) => {
                Err("Legacy worker ended without its owned completion record.".into())
            }
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}
