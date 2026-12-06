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

impl super::Actions {
    /// The feature owns its admitted catalog, runner/log policy and lifetime
    /// records. Desk supplies only the private caller fence and window wake.
    pub(crate) fn start_legacy(
        &mut self,
        request: phux_plugin::PluginActionRequest,
        fence: crate::features::CallerFence,
        waker: Option<rune::Waker>,
    ) -> Result<(), String> {
        let catalog = self.snapshot.clone().ok_or("No admitted native catalog.")?;
        let generation = catalog.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let retiring = cancel.clone();
        let log = self.log.clone();
        let starting = super::worker(waker, move || {
            if retiring.load(Ordering::Acquire) {
                return Err("Legacy startup retired before handoff.".into());
            }
            let action = phux_plugin::start_catalog_legacy_action_blocking(&catalog, &request, log)
                .map_err(|error| error.to_string())?;
            if retiring.load(Ordering::Acquire) {
                action.cancel();
            }
            Ok(action)
        })?;
        self.running = Some(Job {
            generation,
            fence,
            starting: Some(starting),
            action: None,
            cancel,
        });
        Ok(())
    }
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
