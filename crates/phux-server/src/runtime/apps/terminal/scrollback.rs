//! `[restore] scrollback` on a 1.x server: the files sit beside the
//! organization store and are named by resource key, so each server owns
//! exactly its own ([`Files`]).

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use phux_core::ids::ResourceId;
use phux_core::{LaunchSpec, Resource, ResourceKey};
use phux_terminal_api::KeepScrollback;
use tokio_util::sync::CancellationToken;

use crate::kept_lines::{Files, SWEEP};
use crate::state::{AppSlot, ServerState, SharedState};

/// The keeper, once [`start`] armed it.
#[derive(Debug, Default)]
struct KeepSlot(Option<Arc<Keeper>>);

impl AppSlot for KeepSlot {
    fn forget_resource(
        &mut self,
        _resource: ResourceId,
        _wire: Option<&phux_protocol::ids::ResourceId>,
    ) {
    }
}

/// The kept lines, and whose are not kept.
#[derive(Debug)]
pub(crate) struct Keeper {
    files: Arc<Files<ResourceKey>>,
    exclude: Vec<String>,
}

/// Arm the keeper for the organization store at `store`, before any engine
/// is built. With the setting off, delete what an earlier run kept instead.
pub(crate) fn start(state: &SharedState, store: Option<&Path>, root_token: &CancellationToken) {
    let restore = state.with(|s| s.config().restore.clone());
    // Panes of a store kept in memory have no key to come back to.
    let Some(dir) = store.map(|store| store.with_extension("scrollback")) else {
        return;
    };
    let Some(files) = Files::open(dir, restore.scrollback) else {
        return;
    };
    let keeper = Arc::new(Keeper {
        files,
        exclude: restore.scrollback_exclude,
    });
    state.with_mut(|s| {
        s.app_slot_mut::<KeepSlot>().0 = Some(Arc::clone(&keeper));
    });
    tokio::task::spawn_local(sweep(state.clone(), keeper, root_token.clone()));
}

/// Write what is still owed, once every engine has stopped.
pub(crate) async fn finish(state: &SharedState) {
    let Some(keeper) = state.with_mut(|s| s.app_slot_mut::<KeepSlot>().0.take()) else {
        return;
    };
    // A stopping server removes no records, so only what was deleted goes.
    keeper.sweep(state);
    keeper.files.finish().await;
}

/// The armed keeper, if any.
pub(crate) fn keeper(state: &SharedState) -> Option<Arc<Keeper>> {
    state.with(|s| s.app_slot::<KeepSlot>()?.0.clone())
}

/// What a new engine for `resource` shows before its program's first output.
pub(crate) fn seed(state: &SharedState, resource: ResourceId, rows: u16) -> Vec<u8> {
    keeper(state).map_or_else(Vec::new, |keeper| {
        let key = state.with(|s| keeper.kept_key(s, resource));
        key.map_or_else(Vec::new, |key| keeper.files.seed(key, rows))
    })
}

/// Delete the files of panes that are gone or excluded, now and as they
/// become so. The first pass catches what a crash left behind.
async fn sweep(state: SharedState, keeper: Arc<Keeper>, token: CancellationToken) {
    let mut tick = tokio::time::interval(SWEEP);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = token.cancelled() => return,
            _ = tick.tick() => keeper.sweep(&state),
        }
    }
}

impl Keeper {
    /// What the engine of `resource` is asked to keep.
    pub(crate) fn ask(
        self: &Arc<Self>,
        state: &SharedState,
        resource: ResourceId,
    ) -> KeepScrollback {
        let keeper = Arc::clone(self);
        let state = state.clone();
        KeepScrollback {
            lines: self.files.lines,
            save: Rc::new(move |text| {
                // A killed pane's engine still hands over its last screen.
                if let Some(key) = state.with(|s| keeper.kept_key(s, resource)) {
                    keeper.files.save(key, text);
                }
            }),
        }
    }

    /// The key `resource` is kept under, unless it is gone or excluded.
    fn kept_key(&self, s: &ServerState, resource: ResourceId) -> Option<ResourceKey> {
        let record = s.registry().record(resource)?;
        (!self.excludes(s, record)).then_some(record.key)
    }

    fn sweep(&self, state: &SharedState) {
        state.with(|s| {
            let keeps = |key| s.org().resource(&key).is_some_and(|r| !self.excludes(s, r));
            self.files.only(keeps);
        });
    }

    /// `restore.scrollback-exclude` names `record`'s session, the pane, or
    /// the program it was started with.
    fn excludes(&self, s: &ServerState, record: &Resource) -> bool {
        let session = s.org().session(&record.session).map(|s| s.name.as_str());
        let program = match &record.launch {
            Some(LaunchSpec::Terminal(launch)) => launch
                .argv
                .first()
                .and_then(|program| program.rsplit('/').next()),
            _ => None,
        };
        self.exclude
            .iter()
            .any(|name| [session, record.name.as_deref(), program].contains(&Some(name.as_str())))
    }
}

#[cfg(test)]
mod tests;
