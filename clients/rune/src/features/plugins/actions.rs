//! The palette's plugin actions and the ⌘-click link handlers, and the one
//! worker shape every plugin job uses: a thread that runs a configured
//! program and wakes the window with its answer. Workers never hold a
//! connection or a view.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use phux_plugin::{ConfiguredAction, ConfiguredLink};

use crate::palette::{Item, Target};

/// The catalog a load answers with: actions and link handlers.
pub(crate) type Catalog = Result<super::catalog::Loaded, String>;

pub(crate) struct Actions {
    pub(crate) config: PathBuf,
    pub(crate) log: PathBuf,
    pub(crate) catalog: Vec<ConfiguredAction>,
    /// The `[[links]]` handlers a ⌘-click consults first.
    pub(crate) links: Vec<ConfiguredLink>,
    pub(crate) loading: Option<Receiver<Catalog>>,
    pub(crate) running: Option<super::legacy::Job>,
    pub(crate) retired: Vec<super::legacy::Job>,
    pub(crate) snapshot: Option<phux_plugin::catalog::CatalogSnapshot>,
    pub(crate) checked: f64,
    pub(crate) rejected: Option<phux_plugin::catalog::CatalogSnapshot>,
    pub(crate) rejected_reason: Option<String>,
    pub(crate) notes: std::collections::VecDeque<String>,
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
            retired: Vec::new(),
            snapshot: None,
            checked: -10.0,
            rejected: None,
            rejected_reason: None,
            notes: std::collections::VecDeque::new(),
        }
    }
}

impl Actions {
    pub(crate) fn note(&mut self, mut text: String) {
        while self.notes.len() >= 16 {
            self.notes.pop_front();
        }
        if text.len() > 4096 {
            let mut end = 4093;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push('…');
        }
        self.notes.push_back(text);
    }

    pub(crate) fn items<'a>(
        &'a self,
        keys: &'a crate::keys::Keymap,
    ) -> impl Iterator<Item = Item> + 'a {
        self.catalog.iter().map(|action| Item {
            title: action.title.clone(),
            detail: format!(
                "{} {}",
                action.plugin,
                keys.plugin_hint(&action.plugin, &action.id)
            )
            .trim_end()
            .to_owned(),
            kind: "action",
            target: Target::Extension(
                action.clone(),
                self.snapshot.as_ref().map_or(0, |s| s.generation),
            ),
        })
    }
}

impl Actions {
    /// One row per enabled plugin's `[[panes]]` declaration.
    pub(crate) fn pane_items(&self) -> impl Iterator<Item = Item> + '_ {
        let generation = self.snapshot.as_ref().map_or(0, |s| s.generation);
        self.snapshot
            .iter()
            .flat_map(|s| s.entries.iter())
            .filter_map(move |entry| {
                let phux_plugin::catalog::Contribution::Pane(pane) = &entry.contribution else {
                    return None;
                };
                Some(Item {
                    title: pane.title.clone(),
                    detail: entry.id.plugin.clone(),
                    kind: "pane",
                    target: Target::PluginPane {
                        plugin: entry.id.plugin.clone(),
                        pane: entry.id.local.clone(),
                        generation,
                    },
                })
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
