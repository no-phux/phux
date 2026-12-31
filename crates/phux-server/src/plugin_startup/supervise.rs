//! One supervisor task: reap orphans, start the catalog, restart failures,
//! and stop on shutdown, upgrade, or a config reload.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use phux_plugin::run_log::{self, RunRecord};
use phux_plugin::startup_log;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::backoff::{AfterExit, Policy};
use super::plan::{StartupCatalog, StartupKey, StartupSpec};
use super::rotate::CHECK_INTERVAL;
use super::spawn::{self, GroupChild};
use super::stop::{STOP_GRACE, stop_children};
use super::{PluginStartupConfig, PluginStartupSource};

mod health;

/// Commands the accept loop and the upgrade path send the supervisor.
pub(super) enum Cmd {
    /// Re-read the plugin registry and reconcile.
    Reload,
    /// Stop every sidecar, killing what is left after so long, and reply once
    /// they are gone. Used before upgrade
    /// `exec`. A later [`Cmd::Resume`] starts them again if exec does not
    /// happen.
    Pause(Duration, oneshot::Sender<()>),
    /// Start the current catalog after a [`Cmd::Pause`].
    Resume,
}

/// What the supervisor is doing with one spec.
struct Slot {
    spec: StartupSpec,
    child: Option<GroupChild>,
    phase: Phase,
    policy: Policy,
    started: Option<Instant>,
    reason: String,
}

#[derive(Clone, Copy)]
enum Phase {
    Live,
    Backoff { until: Instant },
    GaveUp,
    CleanExit,
}

struct Supervisor {
    root: CancellationToken,
    socket: PathBuf,
    state_dir: PathBuf,
    profile: PathBuf,
    run_log: PathBuf,
    reload: Option<PluginStartupSource>,
    catalog: StartupCatalog,
    observation: Option<super::observation::SharedObservation>,
    hooks: Option<crate::hooks::HookDispatcher>,
    offer: super::Offer,
    report_at: Instant,
    retired: Vec<phux_plugin::activation::EntryObservation>,
    slots: Vec<Slot>,
    paused: bool,
    logged_skips: BTreeSet<StartupKey>,
    origin: Instant,
    rotate_at: Instant,
    blocked: bool,
    /// One permit when any watched child exits. `drive` then polls them all.
    notify: Arc<Notify>,
}

pub(super) async fn run(
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    cfg: PluginStartupConfig,
    socket: PathBuf,
    root: CancellationToken,
    observation: super::observation::SharedObservation,
    hooks: Option<crate::hooks::HookDispatcher>,
    offer: super::Offer,
) {
    let blocked = phux_config::production::refuse_dev_on_production_state(&cfg.state_dir).is_err();
    if blocked {
        tracing::warn!(
            "startup: not supervising sidecars; development build refused this state dir"
        );
    }
    // The accept loops are already polling. Yield once so a sidecar that
    // dials `PHUX_SOCKET` immediately finds accept in progress.
    tokio::task::yield_now().await;
    if !blocked {
        super::reap::reap_orphans(&cfg.state_dir).await;
    }

    let mut initial = cfg.catalog;
    if initial.hooks.is_none() {
        initial.hooks = hooks
            .as_ref()
            .and_then(crate::hooks::HookDispatcher::catalog);
    }
    let mut supervisor = Supervisor {
        root,
        socket,
        run_log: cfg.profile.join(run_log::RUN_LOG_FILE),
        state_dir: cfg.state_dir,
        profile: cfg.profile,
        reload: cfg.reload,
        catalog: StartupCatalog::default(),
        observation: Some(observation),
        hooks,
        offer,
        report_at: Instant::now(),
        retired: Vec::new(),
        slots: Vec::new(),
        paused: false,
        logged_skips: BTreeSet::new(),
        origin: Instant::now(),
        rotate_at: Instant::now() + CHECK_INTERVAL,
        blocked,
        notify: Arc::new(Notify::new()),
    };
    supervisor.apply(initial).await;
    supervisor.serve(&mut rx).await;
}

impl Supervisor {
    async fn serve(&mut self, rx: &mut mpsc::UnboundedReceiver<Cmd>) {
        loop {
            if self.root.is_cancelled() {
                self.stop_all(STOP_GRACE).await;
                break;
            }
            // No deadline and no child: wait for shutdown or a command.
            // An empty catalog must not wake the runtime on a timer.
            let deadline = self.next_deadline();
            let root = self.root.clone();
            let notify = Arc::clone(&self.notify);
            tokio::select! {
                biased;
                () = root.cancelled() => {
                    self.stop_all(STOP_GRACE).await;
                    break;
                }
                cmd = rx.recv() => {
                    match cmd {
                        None => {
                            self.stop_all(STOP_GRACE).await;
                            break;
                        }
                        Some(cmd) => self.command(cmd).await,
                    }
                }
                () = notify.notified() => {}
                () = wait_until(deadline) => {}
            }
            if self.root.is_cancelled() {
                continue;
            }
            self.drive();
            self.publish_observation();
            self.rotate_if_due().await;
        }
    }

    /// Soonest backoff, log rotation, or the one-second fallback for a child
    /// whose exit watch could not be armed. `None` when nothing is running
    /// and nothing is waiting to restart.
    fn next_deadline(&self) -> Option<Instant> {
        let mut deadline: Option<Instant> = None;
        let mut consider = |at: Instant| {
            deadline = Some(match deadline {
                Some(current) if current < at => current,
                _ => at,
            });
        };
        if self.observation.is_some() {
            consider(self.report_at);
        }
        for slot in &self.slots {
            if let Phase::Backoff { until } = slot.phase
                && slot.child.is_none()
            {
                consider(until);
            }
        }
        if self.slots.iter().any(|slot| slot.child.is_some()) {
            consider(self.rotate_at);
            if self.slots.iter().any(|slot| {
                slot.child
                    .as_ref()
                    .is_some_and(|child| !child.has_exit_watch())
            }) {
                consider(Instant::now() + Duration::from_secs(1));
            }
        }
        deadline
    }

    async fn command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Reload => self.reload().await,
            Cmd::Pause(grace, reply) => {
                self.pause(grace).await;
                let _ = reply.send(());
            }
            Cmd::Resume => self.resume().await,
        }
    }

    async fn reload(&mut self) {
        if let Some(observation) = &self.observation {
            observation.lock().begin_reload();
        }
        let Some(source) = self.reload.clone() else {
            if let Some(observation) = &self.observation {
                observation
                    .lock()
                    .reject("no live config reload source installed");
            }
            return;
        };
        let catalog = match source.read() {
            Ok(catalog) => catalog,
            Err(err) => {
                tracing::warn!(error = %err, "startup: reload rejected; retaining working activation");
                if let Some(observation) = &self.observation {
                    observation.lock().reject(&err);
                }
                return;
            }
        };
        self.apply(catalog).await;
    }

    async fn pause(&mut self, grace: Duration) {
        self.paused = true;
        self.stop_all(grace).await;
        self.slots.clear();
    }

    async fn resume(&mut self) {
        if self.root.is_cancelled() {
            return;
        }
        self.paused = false;
        self.apply(self.catalog.clone()).await;
    }

    async fn stop_all(&mut self, grace: Duration) {
        self.paused = true;
        let specs: Vec<StartupSpec> = self
            .slots
            .iter()
            .filter(|slot| slot.child.is_some())
            .map(|slot| slot.spec.clone())
            .collect();
        for spec in &specs {
            self.lifecycle(spec, "stopped");
        }
        let mut children = Vec::new();
        for slot in &mut self.slots {
            if let Some(child) = slot.child.take() {
                children.push(child);
            }
        }
        stop_children(&mut children, grace).await;
        for slot in &mut self.slots {
            slot.phase = Phase::CleanExit;
            slot.reason = "server stopped or paused".into();
        }
        if let Some(hooks) = &self.hooks {
            hooks
                .replace(crate::hooks::HookCatalog::default(), &self.profile)
                .await;
        }
        self.publish_observation();
    }

    async fn apply(&mut self, mut catalog: StartupCatalog) {
        if catalog.hooks.is_none() {
            catalog.hooks.clone_from(&self.catalog.hooks);
        }
        if let Err(error) = self.prepare_replacement(&catalog) {
            if let Some(observation) = &self.observation {
                observation.lock().reject(&error);
            }
            return;
        }
        self.note_skips(&catalog.skipped_cap);
        let desired = catalog.admitted.clone();
        self.retire_changed(&desired).await;
        self.replace_hooks(&catalog).await;
        self.catalog = catalog;
        (self.offer)(&self.catalog.creators);
        if let Some(observation) = &self.observation {
            observation.lock().reconciled(&self.catalog);
        }
        self.start_missing(desired);
        self.publish_observation();
    }

    fn prepare_replacement(&self, catalog: &StartupCatalog) -> Result<(), String> {
        if self.blocked {
            return Err("development server refused production state".into());
        }
        // Bounds and state destinations, *before* a working owner retires.
        super::observation::prepare_catalog(catalog, &self.profile)
    }

    async fn replace_hooks(&self, catalog: &StartupCatalog) {
        let (Some(owner), Some(hooks)) = (&self.hooks, &catalog.hooks) else {
            return;
        };
        let replacement = if self.paused || self.root.is_cancelled() {
            crate::hooks::HookCatalog::default()
        } else {
            hooks.clone()
        };
        // Initial seed hooks already use this exact prepared source. Thereafter
        // every accepted generation retires old hook continuations, even if the
        // hook declaration itself is unchanged.
        if self.catalog.hooks.is_none() && owner.matches(&replacement, &self.profile) {
            return;
        }
        owner.replace(replacement, &self.profile).await;
    }

    fn start_missing(&mut self, desired: Vec<StartupSpec>) {
        if self.paused || self.root.is_cancelled() {
            return;
        }
        for spec in desired {
            if self.slots.iter().any(|slot| slot.spec == spec) {
                continue;
            }
            self.start_fresh(spec);
        }
    }

    async fn retire_changed(&mut self, desired: &[StartupSpec]) {
        self.retired = self
            .slots
            .iter()
            .filter(|slot| {
                !desired.iter().any(|spec| {
                    spec.plugin_id == slot.spec.plugin_id && spec.startup_id == slot.spec.startup_id
                })
            })
            .map(|slot| health::stopped(&slot.spec, "removed or disabled by reconciled generation"))
            .collect();
        let mut retiring = Vec::new();
        let mut keep = Vec::new();
        let mut stopped = Vec::new();
        for slot in self.slots.drain(..) {
            if desired.contains(&slot.spec) {
                keep.push(slot);
            } else if let Some(child) = slot.child {
                stopped.push(slot.spec);
                retiring.push(child);
            } else if !matches!(slot.phase, Phase::GaveUp | Phase::CleanExit) {
                stopped.push(slot.spec);
            }
        }
        self.slots = keep;
        for spec in &stopped {
            self.lifecycle(spec, "stopped");
        }
        stop_children(&mut retiring, STOP_GRACE).await;
    }

    fn note_skips(&mut self, skipped: &[StartupSpec]) {
        let keys: BTreeSet<_> = skipped.iter().map(StartupSpec::key).collect();
        self.logged_skips.retain(|key| keys.contains(key));
        for spec in skipped {
            if self.logged_skips.insert(spec.key()) {
                self.lifecycle(spec, "skipped: cap");
            }
        }
    }

    fn start_fresh(&mut self, spec: StartupSpec) {
        let slot = Slot {
            spec,
            child: None,
            phase: Phase::Live,
            policy: Policy::new(),
            started: None,
            reason: String::new(),
        };
        self.slots.push(slot);
        let index = self.slots.len() - 1;
        self.spawn_slot(index, false);
    }

    fn drive(&mut self) {
        if self.blocked {
            return;
        }
        let mut exited = Vec::new();
        for index in 0..self.slots.len() {
            let Some(child) = self.slots[index].child.as_mut() else {
                continue;
            };
            if child.poll_reaped() {
                exited.push((index, child.exit_code()));
            }
        }
        for (index, code) in exited {
            self.slots[index].child.take();
            self.on_exit(index, code);
        }
        if self.paused || self.root.is_cancelled() {
            return;
        }
        let now = Instant::now();
        let due: Vec<usize> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| {
                slot.child.is_none()
                    && matches!(slot.phase, Phase::Backoff { until } if now >= until)
            })
            .map(|(index, _)| index)
            .collect();
        for index in due {
            self.spawn_slot(index, true);
        }
    }

    fn on_exit(&mut self, index: usize, code: Option<i32>) {
        let uptime = self.slots[index]
            .started
            .take()
            .map_or_default(|started| started.elapsed());
        let spec = self.slots[index].spec.clone();
        self.slots[index].reason = format!("child exited with status {code:?}");
        let now = self.origin.elapsed();
        match self.slots[index].policy.on_exit(code, uptime, now) {
            AfterExit::Clean => {
                self.slots[index].phase = Phase::CleanExit;
                self.lifecycle(&spec, "exited 0 (not restarting)");
            }
            AfterExit::Restart { delay } => {
                self.slots[index].phase = Phase::Backoff {
                    until: Instant::now() + delay,
                };
            }
            AfterExit::GiveUp => {
                self.slots[index].phase = Phase::GaveUp;
                self.lifecycle(&spec, "gave up");
            }
        }
    }

    fn spawn_slot(&mut self, index: usize, restart: bool) {
        if self.root.is_cancelled() || self.paused || self.blocked {
            return;
        }
        let spec = self.slots[index].spec.clone();
        let (own, plugins) = (&self.state_dir, &self.profile);
        match spawn::spawn_child(&spec, &self.socket, own, plugins, &self.notify) {
            Ok(child) => {
                self.slots[index].child = Some(child);
                self.slots[index].started = Some(Instant::now());
                self.slots[index].phase = Phase::Live;
                self.slots[index].reason = "child spawned; no application readiness claim".into();
                self.lifecycle(&spec, if restart { "restarting" } else { "started" });
            }
            Err(err) => {
                tracing::warn!(
                    plugin = %spec.plugin_id,
                    startup = %spec.startup_id,
                    error = %err,
                    "startup: spawn failed"
                );
                self.slots[index].reason = super::observation::bounded_reason(&err.to_string());
                self.note_failure(index, Duration::ZERO);
            }
        }
    }

    fn note_failure(&mut self, index: usize, uptime: Duration) {
        let now = self.origin.elapsed();
        let spec = self.slots[index].spec.clone();
        match self.slots[index].policy.on_exit(Some(1), uptime, now) {
            AfterExit::Restart { delay } => {
                self.slots[index].phase = Phase::Backoff {
                    until: Instant::now() + delay,
                };
            }
            AfterExit::GiveUp => {
                self.slots[index].phase = Phase::GaveUp;
                self.lifecycle(&spec, "gave up");
            }
            AfterExit::Clean => self.slots[index].phase = Phase::CleanExit,
        }
    }

    async fn rotate_if_due(&mut self) {
        if Instant::now() < self.rotate_at {
            return;
        }
        if !self.slots.iter().any(|slot| slot.child.is_some()) {
            return;
        }
        self.rotate_at = Instant::now() + CHECK_INTERVAL;
        let paths: Vec<PathBuf> = self
            .slots
            .iter()
            .map(|slot| {
                startup_log::log_path(&self.state_dir, &slot.spec.plugin_id, &slot.spec.startup_id)
            })
            .collect();
        // Copy-then-truncate can be megabytes. Doing it on the `LocalSet`
        // thread stalls every pane until the copy returns.
        let rotated = tokio::task::spawn_blocking(move || {
            for path in &paths {
                if let Err(err) = super::rotate::rotate_log(
                    path,
                    startup_log::LOG_MAX_BYTES,
                    startup_log::LOG_GENERATIONS,
                ) {
                    tracing::debug!(
                        path = %path.display(),
                        error = %err,
                        "startup log rotation failed"
                    );
                }
            }
        })
        .await;
        if let Err(err) = rotated {
            tracing::debug!(error = %err, "startup log rotation task failed");
        }
    }

    fn lifecycle(&self, spec: &StartupSpec, note: &str) {
        let record = RunRecord::startup(&spec.plugin_id, &spec.startup_id, &spec.command, note);
        if let Err(err) = run_log::record_at(&self.run_log, &record) {
            tracing::debug!(error = %err, "startup lifecycle line was not written");
        }
    }
}

async fn wait_until(deadline: Option<Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
