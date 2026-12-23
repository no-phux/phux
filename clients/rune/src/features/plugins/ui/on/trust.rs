//! Which plugins the person let draw in the window, and the words the
//! prompt asks with.
//!
//! An answer is kept per plugin id in Rune's own preferences file (not
//! config.toml, which a plugin's build steps could write): the plugin's
//! folder, the capabilities allowed and the SHA-256 of its `[ui]` table and
//! scripts. A plugin runs only while all three still match, so an update
//! that changes one script, or asks for one more capability, asks again.
//! A linked plugin (a folder outside phux's installed plugins, which you
//! develop in) is allowed for its folder and capabilities: saving a script
//! reloads it without asking, and a new capability still asks.
//!
//! "Not now" holds for this run only; the next launch asks again. Turning a
//! plugin off forgets its answer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rune::prefs::Prefs;
use serde::{Deserialize, Serialize};

use crate::prefs_value;

/// The preferences file the answers live in, apart from the window's own.
pub(crate) const PREFS_ID: &str = "sh.phux.rune.plugin-ui";
const KEY: &str = "allowed";

/// One plugin's answer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Allowed {
    pub(crate) root: String,
    pub(crate) capabilities: Vec<String>,
    pub(crate) hash: String,
}

/// What a plugin asks to be allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) id: String,
    pub(crate) root: PathBuf,
    pub(crate) capabilities: Vec<String>,
    pub(crate) hash: String,
}

impl Ask {
    fn record(&self) -> Allowed {
        Allowed {
            root: self.root.to_string_lossy().into_owned(),
            capabilities: self.capabilities.clone(),
            hash: self.hash.clone(),
        }
    }
}

/// Whether `root` is a linked plugin's folder: not under `installed`.
pub(crate) fn linked(root: &Path, installed: Option<&Path>) -> bool {
    let Some(installed) = installed else {
        return true;
    };
    let installed = installed
        .canonicalize()
        .unwrap_or_else(|_| installed.to_path_buf());
    !root.starts_with(installed)
}

#[derive(Debug)]
pub(crate) struct Trust {
    prefs: Prefs,
    allowed: BTreeMap<String, Allowed>,
    /// "Not now" this run.
    declined: BTreeSet<String>,
    /// phux's installed plugins folder, which a linked plugin is outside.
    installed: Option<PathBuf>,
}

impl Trust {
    /// The answers kept in the app's preferences.
    pub(crate) fn open() -> Self {
        Self::with(Prefs::open(PREFS_ID), phux_config::plugin::installed_dir())
    }

    /// The answers kept in `prefs`, with plugins under `installed` the
    /// installed ones.
    pub(crate) fn with(prefs: Prefs, installed: Option<PathBuf>) -> Self {
        let allowed =
            prefs_value::get::<BTreeMap<String, Allowed>>(&prefs, KEY).unwrap_or_default();
        Self {
            prefs,
            allowed,
            declined: BTreeSet::new(),
            installed,
        }
    }

    fn save(&mut self) {
        // A file that can't be written keeps the answer for this run.
        let _ = prefs_value::set(&mut self.prefs, KEY, &self.allowed);
    }

    /// Whether `ask` may run without asking.
    pub(crate) fn allows(&self, ask: &Ask) -> bool {
        let Some(kept) = self.allowed.get(&ask.id) else {
            return false;
        };
        let wanted = ask.record();
        let same_place = kept.root == wanted.root && kept.capabilities == wanted.capabilities;
        same_place && (kept.hash == wanted.hash || linked(&ask.root, self.installed.as_deref()))
    }

    /// Whether the person said "Not now" to `id` this run.
    pub(crate) fn declined(&self, id: &str) -> bool {
        self.declined.contains(id)
    }

    pub(crate) fn allow(&mut self, ask: &Ask) {
        self.declined.remove(&ask.id);
        self.allowed.insert(ask.id.clone(), ask.record());
        self.save();
    }

    pub(crate) fn not_now(&mut self, id: &str) {
        self.declined.insert(id.to_owned());
    }

    /// Forget `id`'s answer: it asks again next time it loads.
    pub(crate) fn forget(&mut self, id: &str) {
        if self.allowed.remove(id).is_some() {
            self.save();
        }
    }
}

/// What a capability lets a plugin do, as the prompt lists it.
pub(crate) fn capability_words(capability: &str) -> &'static str {
    match capability {
        "panes.read" => "See this session's pane titles, folders and agent states",
        "panes.focus" => "Show a pane when you press something it drew",
        "actions.run" => {
            "Run its own actions, which are programs, when you press something it drew"
        }
        "storage" => "Keep up to 64 KB of its own data in the app's preferences",
        _ => "Something this version of phux doesn't know",
    }
}

/// What every plugin may do once on, whatever it asks for.
pub(crate) const BASELINE: &str = "It can draw in the sidebar, the title bar and the \
    palette. Its script can't read your files, reach the network or start programs.";

/// The line before the capabilities, or the one that says there are none.
pub(crate) const fn asks(capabilities: &[String]) -> &'static str {
    if capabilities.is_empty() {
        "It asks for nothing more."
    } else {
        "It also asks to:"
    }
}
