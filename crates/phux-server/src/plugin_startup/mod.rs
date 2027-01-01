//! Server-supervised `[[startup]]` sidecars.
//!
//! One task on the server `LocalSet` owns every sidecar. Each child is a
//! process-group leader. The task starts after the accept loop is polling,
//! including on an upgrade resume, and it is stopped before the `LocalSet`
//! drops, before `execve` in an upgrade, and when a plugin is disabled.
//! Sidecars are not part of what an upgrade hands over.

mod backoff;
mod cloexec;
mod exit_watch;
pub(crate) use exit_watch::watch_exit;
mod gate;
mod observation;
mod plan;
mod reap;
mod rotate;
mod spawn;
mod stop;
mod supervise;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::hooks::HookDispatcher;

pub(crate) use plan::StartupCatalog;
pub(crate) use plan::catalog_from_plugins;
pub(crate) use spawn::Owner;
use supervise::Cmd;

/// How the supervisor re-reads `[[plugins]]` on a config-reload doorbell.
#[derive(Clone)]
pub struct PluginStartupSource(Arc<dyn Fn() -> Result<StartupCatalog, String> + Send + Sync>);

impl std::fmt::Debug for PluginStartupSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PluginStartupSource(..)")
    }
}

impl PluginStartupSource {
    /// Wrap the function a reload calls. Errors keep the running sidecars.
    #[must_use]
    pub fn new(read: impl Fn() -> Result<StartupCatalog, String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(read))
    }

    pub(super) fn read(&self) -> Result<StartupCatalog, String> {
        (self.0)()
    }
}

/// What the server was asked to supervise, plus where the files go.
#[derive(Clone, Debug)]
pub struct PluginStartupConfig {
    /// Catalog at process start. A reload replaces it from [`Self::reload`].
    pub catalog: StartupCatalog,
    /// The server's state directory. Logs and pidfiles live under
    /// `plugin-startup/` here, and the bounded activation observation beside it.
    pub state_dir: PathBuf,
    /// The profile's state directory, which is the same one for most servers.
    /// Clients run actions and panes with it too, so here is what a plugin
    /// keeps, and `plugin-runs.jsonl` with every run.
    ///
    /// A plugin has `plugin-state/` (`PHUX_PLUGIN_STATE_ROOT`), and for each
    /// sidecar the legacy `PHUX_PLUGIN_STATE` under `plugin-startup/`.
    pub profile: PathBuf,
    /// Re-read on the config-reload doorbell. `None` keeps the start catalog.
    pub reload: Option<PluginStartupSource>,
}

impl PluginStartupConfig {
    /// The initial hook owner consumes the same normalized source, not another
    /// manifest load. Invalid initial sources cannot install partial plugin hooks.
    pub(crate) fn initial_hooks(
        &self,
        fallback: crate::hooks::HookCatalog,
    ) -> crate::hooks::HookCatalog {
        if self.catalog.snapshot.is_none() {
            return fallback;
        }
        let mut hooks = self.catalog.hooks.clone().unwrap_or(fallback);
        if observation::prepare_catalog(&self.catalog, &self.profile).is_err() {
            hooks.plugin_events.clear();
        }
        hooks
    }
}

/// Build the config the `phux server` process supervises.
///
/// The reload closure re-reads `config_path` the same way startup did.
#[must_use]
pub(crate) fn config_from(
    config_path: &Path,
    plugins: &[phux_config::plugin::PluginConfigEntry],
    state_dir: &Path,
) -> PluginStartupConfig {
    let mut catalog = catalog_from_plugins(config_path, plugins);
    if let (Ok(cfg), Some(snapshot)) = (
        phux_config::loader::load_from(config_path),
        &catalog.snapshot,
    ) {
        catalog.hooks = Some(crate::hooks::HookCatalog::from_snapshot(
            &cfg.hooks, snapshot,
        ));
    }
    let path = config_path.to_path_buf();
    PluginStartupConfig {
        catalog,
        state_dir: state_dir.to_path_buf(),
        profile: state_dir.to_path_buf(),
        reload: Some(PluginStartupSource::new(move || {
            let cfg = phux_config::loader::load_from(&path).map_err(|err| err.to_string())?;
            let mut catalog = plan::prepare_catalog(&path, &cfg.plugins)?;
            if let Some(snapshot) = &catalog.snapshot {
                catalog.hooks = Some(crate::hooks::HookCatalog::from_snapshot(
                    &cfg.hooks, snapshot,
                ));
            }
            Ok(catalog)
        })),
    }
}

/// How an upgrade and a config reload reach the supervisor.
#[derive(Clone, Debug)]
pub(crate) struct StartupHandle {
    tx: mpsc::UnboundedSender<Cmd>,
    observation: observation::SharedObservation,
}

impl StartupHandle {
    /// Ask the supervisor to re-read its source. Does not wait for the
    /// reconcile; the doorbell ack only means the request was queued.
    pub(crate) fn request_reload(&self) {
        let queued = self.observation.lock().queue_reload();
        if queued && self.tx.send(Cmd::Reload).is_err() {
            let mut observation = self.observation.lock();
            observation.begin_reload();
            observation.reject("activation supervisor unavailable");
        }
    }

    /// Stop every sidecar and wait until the grace has finished.
    pub(crate) async fn pause(&self, grace: Duration) {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Pause(grace, tx)).is_err() {
            return;
        }
        let _ = tokio::time::timeout(grace + Duration::from_secs(3), rx).await;
    }

    /// Start the catalog again after [`Self::pause`], if upgrade did not exec.
    pub(crate) fn resume(&self) {
        let _ = self.tx.send(Cmd::Resume);
    }
}

/// Takes the programs of a catalog that counts from now on, which are started
/// when they are wanted.
pub(crate) type Offer = Box<dyn Fn(&StartupCatalog)>;

/// Spawn the supervisor on the current `LocalSet`. It also swaps the catalog of
/// `hooks` on a reload, and gives it to `offer`. `incarnation` names this server
/// process in the report.
/// The caller awaits the join handle before dropping the `LocalSet`, after
/// the root token is cancelled, so the grace period finishes first.
pub(crate) fn install(
    cfg: PluginStartupConfig,
    socket: PathBuf,
    incarnation: Vec<u8>,
    hooks: Option<HookDispatcher>,
    offer: Offer,
    root: CancellationToken,
) -> (StartupHandle, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let observation = observation::ObservationWriter::shared(&cfg.state_dir, &socket, incarnation);

    let handle = StartupHandle {
        tx,
        observation: observation.clone(),
    };
    let task = supervise::run(rx, cfg, socket, root, observation, hooks, offer);
    (handle, tokio::task::spawn_local(task))
}

#[cfg(test)]
mod tests {
    /// `phux config reload` re-reads `[[hooks.*]]` through the same source as
    /// plugins, so an edited hook applies without a server restart.
    #[test]
    fn reload_rereads_config_hooks() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("config.toml");
        let hook = |word: &str| {
            format!(
                "[[hooks.pane-exit]]\naction = {{ kind = \"run\", command = \"echo {word}\" }}\n"
            )
        };
        let commands = |catalog: &super::StartupCatalog| {
            format!("{:?}", catalog.hooks.as_ref().map(|h| &h.config_hooks))
        };
        std::fs::write(&config, hook("old"))?;
        let startup = super::config_from(&config, &[], dir.path());
        assert!(commands(&startup.catalog).contains("echo old"));
        std::fs::write(&config, hook("new"))?;
        let reloaded = startup.reload.ok_or("no reload source")?.read()?;
        assert!(commands(&reloaded).contains("echo new"));
        Ok(())
    }
}
