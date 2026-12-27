//! Sidebar views: which `[sidebar.views]` view this window draws, the
//! groups the person folded or opened in it, and config.toml read again
//! when it changes, so reorganizing the list never needs a restart.
//!
//! The view is the file's; the pick and the folds are this app's, kept in
//! its prefs (by view, so each view remembers its own).

use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

use phux_client_runtime::outline::{HostScope, Level, Show, ViewSpec};
use phux_config_core::views::SidebarViews;
use rune::Tx;

use super::Desk;
use crate::machines::LOCAL;

/// The prefs key holding the picked view's name.
const PICKED: &str = "sidebar_view";
/// The prefs key holding fold choices, `view|path` to folded.
const FOLDS: &str = "sidebar_folds";
/// The least time between looks at config.toml's stamp, in seconds. It is
/// looked at only as the window wakes for something else (a key, the
/// pointer, focus, output), so an idle window stays asleep.
const RECHECK: f64 = 1.5;

#[derive(Debug)]
pub struct Views {
    /// `[sidebar]`'s views, as the file last loaded.
    pub config: SidebarViews,
    /// The view drawn, and its name.
    pub name: String,
    pub spec: ViewSpec,
    /// Folds the person chose, by `view|path`.
    folds: HashMap<String, bool>,
    /// config.toml's modification time when last read, and when looked at.
    stamp: Option<SystemTime>,
    checked: f64,
}

impl Views {
    pub(super) fn new(config: SidebarViews, prefs: &rune::prefs::Prefs) -> Self {
        let picked: Option<String> = prefs.get(PICKED);
        let (name, spec) = config.opening(picked.as_deref());
        Self {
            config,
            name,
            spec,
            folds: prefs.get(FOLDS).unwrap_or_default(),
            stamp: stamp(),
            checked: 0.0,
        }
    }

    /// The person's fold choice for `path` in this view.
    pub fn fold(&self, path: &str) -> Option<bool> {
        self.folds.get(&format!("{}|{path}", self.name)).copied()
    }

    /// Take `config` as the file now has it, keeping the drawn view when it
    /// still exists.
    fn adopt(&mut self, config: SidebarViews) {
        let (name, spec) = config.opening(Some(&self.name));
        self.config = config;
        self.name = name;
        self.spec = spec;
    }
}

fn stamp() -> Option<SystemTime> {
    if cfg!(test) {
        return None;
    }
    let path = phux_config_core::loader::config_path();
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Desk {
    /// Fold or open the group at `path`, which is `folded` now.
    pub fn toggle_fold(&mut self, path: &str, folded: bool) {
        let key = format!("{}|{path}", self.views.name);
        match self
            .prefs
            .update(FOLDS, |folds: &mut HashMap<String, bool>| {
                folds.insert(key.clone(), !folded);
            }) {
            Ok(folds) => self.views.folds = folds,
            Err(_) => {
                self.views.folds.insert(key, !folded);
            }
        }
        self.want_glances();
    }

    /// The machines whose sessions the view would show, so they are listed:
    /// each other machine whose group is open, or every one when the view
    /// does not lead with machines. A view that shows only active rows never
    /// shows a listing, which has none.
    pub(crate) fn want_glances(&mut self) {
        let spec = &self.views.spec;
        let mut wanted = HashSet::new();
        let leads_with_hosts = spec.group.first() == Some(&Level::Host);
        if spec.hosts == HostScope::All && spec.show == Show::All {
            let current = self.machines.current.clone();
            let others = current.iter().map(|_| None).chain(
                (self.machines.hosts.iter())
                    .filter(|h| Some(&h.name) != current.as_ref())
                    .map(|h| Some(h.name.clone())),
            );
            for host in others {
                let label = host.as_deref().unwrap_or(LOCAL);
                let open = !leads_with_hosts
                    || !self
                        .views
                        .fold(&format!("host:{label}"))
                        .unwrap_or_else(|| spec.fold.contains(&Level::Host));
                if open {
                    wanted.insert(host);
                }
            }
        }
        self.machines.want(wanted, self.clock);
    }

    /// Read config.toml's views again when the file changed since.
    pub(super) fn tick_views(&mut self, tx: &Tx) -> bool {
        // A hidden window has no list to redraw; it looks once it shows.
        if cfg!(test) || !tx.window_visible() {
            return false;
        }
        if self.clock - self.views.checked < RECHECK {
            return false;
        }
        self.views.checked = self.clock;
        let now = stamp();
        if now == self.views.stamp {
            return false;
        }
        self.views.stamp = now;
        let Ok(config) = phux_config_core::loader::load_client() else {
            // A half-saved file keeps what is drawn; the next save reads.
            return false;
        };
        self.views.adopt(config.sidebar);
        self.want_glances();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_keep_each_others_folds() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("prefs.json");
        let mut first = crate::test_support::window();
        let mut second = crate::test_support::window();
        first.prefs = rune::prefs::Prefs::at(&file).into();
        second.prefs = rune::prefs::Prefs::at(&file).into();
        first.toggle_fold("host:mini", true);
        second.toggle_fold("host:studio", false);
        let views = Views::new(SidebarViews::default(), &rune::prefs::Prefs::at(file));
        assert_eq!(views.fold("host:mini"), Some(false));
        assert_eq!(views.fold("host:studio"), Some(true));
    }
}
