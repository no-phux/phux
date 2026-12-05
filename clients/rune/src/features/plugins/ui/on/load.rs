//! Finding the enabled plugins that declare `[ui]` and reading their
//! scripts, on a thread of its own so no file a plugin names can stall a
//! frame. The thread looks at config.toml, each manifest and each plugin's
//! scripts a few times a second (file stamps, not `notify`, whose licence
//! the client's deny.toml refuses) and sends the whole set when anything
//! changed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::time::{Duration, SystemTime};

use phux_config::plugin::{PluginManifest, PluginManifestUi, platforms_allow};

use super::files::{self, Script, Stamp};

/// How often the thread looks for a save.
pub(crate) const POLL: Duration = Duration::from_millis(250);

/// One action of the plugin's own a press may run (`actions.run`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Action {
    pub(crate) id: String,
    pub(crate) title: String,
}

/// A plugin's scripts as read, and the hash an answer is kept against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bundle {
    pub(crate) scripts: Vec<Script>,
    pub(crate) hash: String,
}

/// One enabled plugin with a `[ui]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) root: PathBuf,
    pub(crate) ui: PluginManifestUi,
    pub(crate) actions: Vec<Action>,
    /// Its scripts, or why they didn't load.
    pub(crate) bundle: Result<Bundle, String>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

/// The enabled manifests with a `[ui]` table this machine may run, in
/// `[[plugins]]` order. A config that doesn't load has none.
#[cfg(test)]
fn manifests(config: &Path) -> Vec<PluginManifest> {
    phux_plugin::catalog::CatalogSnapshot::load(config, 0).map_or_else(
        |_| Vec::new(),
        |snapshot| {
            snapshot
                .manifests
                .into_iter()
                .filter(|manifest| manifest.ui.is_some())
                .collect()
        },
    )
}

fn found(manifest: &PluginManifest) -> Option<Found> {
    let ui = manifest.ui.clone()?;
    let bundle = files::read(&manifest.plugin_root).map(|(scripts, _)| Bundle {
        hash: files::hash(&manifest.id, &ui, &scripts),
        scripts,
    });
    let actions = (manifest.actions.iter())
        .filter(|action| platforms_allow(action.platforms.as_deref()))
        .map(|action| Action {
            id: action.id.clone(),
            title: action.title.clone(),
        })
        .collect();
    Some(Found {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        root: manifest.plugin_root.clone(),
        ui,
        actions,
        bundle,
    })
}

/// Every enabled plugin with `[ui]` under `config`, read now.
#[cfg(test)]
pub(crate) fn scan(config: &Path) -> Vec<Found> {
    manifests(config).iter().filter_map(found).collect()
}

/// What one look saw: config.toml's stamp, then each manifest's and each
/// folder's.
type Look = (
    Option<SystemTime>,
    Vec<(Option<SystemTime>, Result<Stamp, String>)>,
);

fn look(config: &Path, manifests: &[PluginManifest]) -> Look {
    let each = manifests
        .iter()
        .map(|manifest| {
            (
                modified(&manifest.manifest_path),
                files::stamp(&manifest.plugin_root),
            )
        })
        .collect();
    (modified(config), each)
}

/// The thread that sends [`scan`]'s answer whenever a look changes.
#[derive(Debug)]
pub(crate) struct Loader {
    receive: Receiver<Vec<Found>>,
    stop: Arc<AtomicBool>,
}

impl Loader {
    /// Look at `config` and its plugins until dropped, waking the window
    /// with each new answer.
    #[cfg(test)]
    pub(crate) fn start(config: PathBuf, waker: Option<rune::Waker>) -> Result<Self, String> {
        let (send, receive) = sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("phux-rune-plugin-ui".into())
            .spawn(move || watch(&config, &send, waker.as_ref(), &stopped))
            .map_err(|error| format!("Couldn't start the plugin UI loader: {error}"))?;
        Ok(Self { receive, stop })
    }

    /// Production takes the native catalog's admitted generation. Only script
    /// file changes are watched here; package identity/enablement is not reloaded.
    pub(crate) fn from_snapshot(
        snapshot: &phux_plugin::catalog::CatalogSnapshot,
        waker: Option<rune::Waker>,
    ) -> Result<Self, String> {
        let (send, receive) = sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let manifests: Vec<_> = snapshot
            .manifests
            .iter()
            .filter(|m| m.ui.is_some())
            .cloned()
            .collect();
        std::thread::Builder::new()
            .name("phux-rune-plugin-ui".into())
            .spawn(move || watch_snapshot(&manifests, &send, waker.as_ref(), &stopped))
            .map_err(|error| format!("Couldn't start the plugin UI loader: {error}"))?;
        Ok(Self { receive, stop })
    }

    /// The newest answer since the last call, if any.
    pub(crate) fn take(&self) -> Option<Vec<Found>> {
        let mut newest = None;
        loop {
            match self.receive.try_recv() {
                Ok(found) => newest = Some(found),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return newest,
            }
        }
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(super) fn reconcile(
    ui: &mut super::PluginUi,
    snapshot: Option<&phux_plugin::catalog::CatalogSnapshot>,
) -> Result<bool, String> {
    let Some(snapshot) = snapshot else {
        return Ok(false);
    };
    if ui.catalog_generation == snapshot.generation && ui.loader.is_some() {
        return Ok(false);
    }
    let loader = Loader::from_snapshot(snapshot, ui.waker.clone())?;
    ui.loader = Some(loader);
    ui.catalog_generation = snapshot.generation;
    ui.install(Vec::new());
    Ok(true)
}

fn watch_snapshot(
    manifests: &[PluginManifest],
    send: &SyncSender<Vec<Found>>,
    waker: Option<&rune::Waker>,
    stop: &AtomicBool,
) {
    let mut last = None;
    while !stop.load(Ordering::Relaxed) {
        let now = look(Path::new(""), manifests);
        if last.as_ref() != Some(&now) {
            last = Some(now);
            if send
                .send(manifests.iter().filter_map(found).collect())
                .is_err()
            {
                return;
            }
            if let Some(wake) = waker {
                wake();
            }
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
fn watch(
    config: &Path,
    send: &SyncSender<Vec<Found>>,
    waker: Option<&rune::Waker>,
    stop: &AtomicBool,
) {
    let mut known: Vec<PluginManifest> = Vec::new();
    let mut last: Option<Look> = None;
    while !stop.load(Ordering::Relaxed) {
        if last.as_ref() != Some(&look(config, &known)) {
            // config.toml, a manifest or a script changed: read them all.
            known = manifests(config);
            last = Some(look(config, &known));
            let answer = known.iter().filter_map(found).collect();
            if send.send(answer).is_err() {
                return;
            }
            if let Some(wake) = waker {
                wake();
            }
        }
        std::thread::sleep(POLL);
    }
}
