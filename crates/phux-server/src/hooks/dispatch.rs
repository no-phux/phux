//! Reloadable existing hook owner. Replacement cancels and joins old commands
//! before admitting future events against the replacement catalog.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use super::{
    HOOK_EVENT_QUEUE, HookCatalog, HookEvent, MAX_CONCURRENT_HOOKS, execute, matched_runs,
};

#[derive(Debug)]
struct Owner {
    catalog: HookCatalog,
    state_dir: PathBuf,
    cancel: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
    generation: u64,
    retiring: bool,
}

#[derive(Debug)]
struct QueuedEvent {
    event: HookEvent,
    generation: u64,
}

#[derive(Debug, Clone)]
enum Sender {
    Live(mpsc::Sender<QueuedEvent>),
    #[cfg(test)]
    Raw(mpsc::Sender<HookEvent>),
}

/// One handle to the live dispatcher, not a second hook registry.
#[derive(Debug, Clone)]
pub(crate) struct HookDispatcher {
    tx: Sender,
    owner: Option<Arc<Mutex<Owner>>>,
}

impl HookDispatcher {
    pub(crate) fn fire(&self, event: HookEvent) {
        match &self.tx {
            Sender::Live(tx) => {
                let Some(owner) = &self.owner else {
                    return;
                };
                let owner = lock_owner(owner);
                if owner.retiring {
                    return;
                }
                if let Err(error) = tx.try_send(QueuedEvent {
                    event,
                    generation: owner.generation,
                }) {
                    warn!(%error, "hook event not queued");
                }
            }
            #[cfg(test)]
            Sender::Raw(tx) => {
                let _ = tx.try_send(event);
            }
        }
    }

    pub(crate) fn catalog(&self) -> Option<HookCatalog> {
        self.owner
            .as_ref()
            .map(|owner| lock_owner(owner).catalog.clone())
    }

    pub(crate) fn is_live(&self) -> bool {
        match &self.tx {
            Sender::Live(tx) => !tx.is_closed(),
            #[cfg(test)]
            Sender::Raw(tx) => !tx.is_closed(),
        }
    }

    #[cfg(test)]
    pub(crate) const fn from_sender(tx: mpsc::Sender<HookEvent>) -> Self {
        Self {
            tx: Sender::Raw(tx),
            owner: None,
        }
    }

    /// Plugins keep their files under `state`, and not beside the run log.
    pub(crate) fn keeping_state_in(self, state: &Path) -> Self {
        if let Some(owner) = &self.owner {
            lock_owner(owner).state_dir = state.to_path_buf();
        }
        self
    }

    pub(crate) fn matches(&self, catalog: &HookCatalog, state_dir: &Path) -> bool {
        self.owner.as_ref().is_some_and(|owner| {
            let owner = lock_owner(owner);
            owner.catalog == *catalog && owner.state_dir == state_dir && !owner.retiring
        })
    }

    /// Retire old processes and queued continuations, then swap the one catalog.
    /// Events arriving during retirement cannot launch against the old source.
    pub(crate) async fn replace(&self, catalog: HookCatalog, state_dir: &Path) {
        let Some(owner) = &self.owner else {
            return;
        };
        let tasks = {
            let mut owner = lock_owner(owner);
            owner.cancel.cancel();
            owner.generation = owner.generation.saturating_add(1);
            owner.retiring = true;
            owner.catalog = HookCatalog::default();
            std::mem::take(&mut owner.tasks)
        };
        for task in tasks {
            let _ = task.await;
        }
        let mut owner = lock_owner(owner);
        owner.catalog = catalog;
        owner.state_dir = state_dir.to_path_buf();
        owner.cancel = CancellationToken::new();
        owner.retiring = false;
    }
}

pub(crate) fn spawn_hook_dispatcher(
    catalog: HookCatalog,
    server_socket: Option<PathBuf>,
    run_log: Option<PathBuf>,
) -> HookDispatcher {
    let (tx, mut rx) = mpsc::channel::<QueuedEvent>(HOOK_EVENT_QUEUE);
    let owner = Arc::new(Mutex::new(Owner {
        catalog,
        state_dir: run_log
            .as_ref()
            .and_then(|path| path.parent())
            .map_or_else(phux_config::instance::state_dir, Path::to_path_buf),
        cancel: CancellationToken::new(),
        tasks: Vec::new(),
        generation: 0,
        retiring: false,
    }));
    let task_owner = owner.clone();
    tokio::task::spawn_local(async move {
        while let Some(event) = rx.recv().await {
            dispatch(
                &task_owner,
                &event,
                server_socket.as_deref(),
                run_log.as_deref(),
            );
        }
        let tasks = {
            let mut owner = lock_owner(&task_owner);
            owner.cancel.cancel();
            std::mem::take(&mut owner.tasks)
        };
        for task in tasks {
            let _ = task.await;
        }
        debug!("hook dispatcher exiting (all handles dropped)");
    });
    HookDispatcher {
        tx: Sender::Live(tx),
        owner: Some(owner),
    }
}

fn lock_owner(owner: &Mutex<Owner>) -> MutexGuard<'_, Owner> {
    owner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn dispatch(
    owner: &Arc<Mutex<Owner>>,
    event: &QueuedEvent,
    socket: Option<&Path>,
    log: Option<&Path>,
) {
    let mut owner = lock_owner(owner);
    owner.tasks.retain(|task| !task.is_finished());
    if owner.retiring || event.generation != owner.generation {
        return;
    }
    for mut run in matched_runs(&owner.catalog, &event.event, socket) {
        if owner.tasks.len() >= MAX_CONCURRENT_HOOKS {
            warn!(hook = %run.label, "hook concurrency cap; dropping run");
            continue;
        }
        if let Some(plugin) = &run.plugin_id {
            let state = phux_plugin::paths::plugin_state_dir(&owner.state_dir, plugin);
            if let Err(error) = phux_plugin::paths::create_state_dir(&state) {
                warn!(%error, hook = %run.label, "hook state unavailable; refusing launch");
                continue;
            }
            run.spec
                .env
                .push(("PHUX_PLUGIN_STATE".into(), state.display().to_string()));
        }
        let cancel = owner.cancel.clone();
        let log = log.map(Path::to_path_buf);
        owner.tasks.push(tokio::task::spawn_local(async move {
            if !cancel.is_cancelled() {
                execute(run, log, cancel).await;
            }
        }));
    }
}
