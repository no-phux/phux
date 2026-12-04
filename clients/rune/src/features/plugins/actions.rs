//! The palette's plugin actions and the ⌘-click link handlers, and the one
//! worker shape every plugin job uses: a thread that runs a configured
//! program and wakes the window with its answer. Workers never hold a
//! connection or a view.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use phux_plugin::{ConfiguredAction, ConfiguredLink};

use crate::palette::{Item, Target};

/// The catalog a load answers with: actions and link handlers.
pub(crate) type Catalog = Result<(Vec<ConfiguredAction>, Vec<ConfiguredLink>), String>;
/// How an action run ended.
pub(crate) type Finished = Result<(), String>;

pub(crate) struct Actions {
    pub(crate) config: PathBuf,
    pub(crate) log: PathBuf,
    pub(crate) catalog: Vec<ConfiguredAction>,
    /// The `[[links]]` handlers a ⌘-click consults first.
    pub(crate) links: Vec<ConfiguredLink>,
    pub(crate) loading: Option<Receiver<Catalog>>,
    pub(crate) running: Option<Receiver<Finished>>,
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            config: phux_config_core::loader::config_path(),
            log: phux_plugin::run_log::default_path(),
            catalog: Vec::new(),
            links: Vec::new(),
            loading: None,
            running: None,
        }
    }
}

impl Actions {
    pub(crate) fn items(&self) -> impl Iterator<Item = Item> + '_ {
        self.catalog.iter().map(|action| Item {
            title: action.title.clone(),
            detail: action.plugin.clone(),
            kind: "action",
            target: Target::Extension(action.clone()),
        })
    }
}

/// Run `job` on a thread of its own, waking the window with its answer.
pub(crate) fn worker<T: Send + 'static>(
    waker: Option<rune::Waker>,
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<Receiver<Result<T, String>>, String> {
    let (send, receive) = channel();
    std::thread::Builder::new()
        .name("phux-rune-action".into())
        .spawn(move || {
            let _ = send.send(job());
            if let Some(wake) = waker {
                wake();
            }
        })
        .map_err(|error| format!("Couldn't start the plugin action worker: {error}"))?;
    Ok(receive)
}

/// A worker's answer, once it has one; the slot empties when it does.
pub(crate) fn receive<T>(
    slot: &mut Option<Receiver<Result<T, String>>>,
) -> Option<Result<T, String>> {
    let result = match slot.as_ref()?.try_recv() {
        Ok(value) => value,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("The plugin action worker stopped.".into()),
    };
    *slot = None;
    Some(result)
}
