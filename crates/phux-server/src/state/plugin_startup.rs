use super::ServerState;
use crate::runtime::standing::StandingHandle;

impl ServerState {
    /// Install the `[[startup]]` supervisor handle. Called once, when the
    /// supervisor task is spawned.
    pub(crate) fn set_plugin_startup(&mut self, handle: crate::plugin_startup::StartupHandle) {
        self.plugin_startup = Some(handle);
    }

    /// The supervisor handle, once serving has installed it.
    #[must_use]
    pub(crate) const fn plugin_startup(&self) -> Option<&crate::plugin_startup::StartupHandle> {
        self.plugin_startup.as_ref()
    }

    /// Install the supervisor of standing mirrors and producers.
    pub(crate) fn set_standing(&mut self, standing: StandingHandle) {
        self.standing = Some(standing);
    }

    /// The config a reload diffs against, by top-level section.
    pub(crate) const fn config_sections_mut(&mut self) -> &mut crate::runtime::ConfigSections {
        &mut self.config_sections
    }
}

impl super::SharedState {
    fn sidecars(&self) -> Option<crate::plugin_startup::StartupHandle> {
        self.with(|server| server.plugin_startup().cloned())
    }

    /// Stop the sidecars before an upgrade replaces the process.
    pub(crate) async fn pause_sidecars(&self) {
        if let Some(sidecars) = self.sidecars() {
            sidecars.pause(crate::plugin_startup::STOP_GRACE).await;
        }
    }

    /// Start them again when it did not.
    pub(crate) fn resume_sidecars(&self) {
        if let Some(sidecars) = self.sidecars() {
            sidecars.resume();
        }
    }

    /// Have the supervisor read the plugins again.
    pub(crate) fn reload_sidecars(&self) {
        if let Some(sidecars) = self.sidecars() {
            sidecars.request_reload();
        }
    }

    /// Have the standing supervisor, once installed, look at once.
    pub(crate) fn wake_standing(&self) {
        if let Some(standing) = self.with(|s| s.standing.clone()) {
            standing.wake();
        }
    }

    /// Apply the standing entries again; every one left unapplied, with why.
    pub(crate) fn reload_standing(&self) -> Vec<String> {
        // Called outside the lock, which starting a pane takes.
        self.with(|s| s.standing.clone())
            .map_or_else(Vec::new, |standing| standing.reload(self))
    }
}
