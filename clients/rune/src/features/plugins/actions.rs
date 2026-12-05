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

    pub(crate) fn diagnostics(&self) -> String {
        let mut text = String::new();
        for (label, snapshot) in [
            ("Current client catalog", self.snapshot.as_ref()),
            ("Rejected replacement", self.rejected.as_ref()),
        ] {
            if let Some(snapshot) = snapshot
                && !catalog_diagnostics(&mut text, label, snapshot)
            {
                return text;
            }
        }
        for note in &self.notes {
            if !append_diagnostic(&mut text, note) {
                break;
            }
        }
        text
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

fn catalog_diagnostics(
    text: &mut String,
    label: &str,
    snapshot: &phux_plugin::catalog::CatalogSnapshot,
) -> bool {
    if !append_diagnostic(
        text,
        &format!(
            "{label} generation {} (actual in-process catalog evidence, not server process health):",
            snapshot.generation
        ),
    ) {
        return false;
    }
    for row in &snapshot.rows {
        if !append_diagnostic(
            text,
            &format!(
                "{}: enabled={}, catalog={:?}, manifest={}",
                row.plugin_id.as_deref().unwrap_or("unparsed plugin"),
                row.enabled,
                row.status,
                row.manifest_path.display()
            ),
        ) {
            return false;
        }
        for reason in &row.diagnostics {
            if !append_diagnostic(text, reason) {
                return false;
            }
        }
    }
    true
}

fn append_diagnostic(text: &mut String, line: &str) -> bool {
    let remaining = (64usize * 1024).saturating_sub(text.len() + 64);
    if line.len() > remaining {
        let mut end = remaining;
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        text.push_str(&line[..end]);
        text.push_str("\nAdditional diagnostics omitted.\n");
        return false;
    }
    text.push_str(line);
    text.push('\n');
    true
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
