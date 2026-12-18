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
    /// Desktop layout override, separate from the chosen outline and folds.
    pub(super) classic_tabs: bool,
    /// Folds the person chose, by `view|path`.
    folds: HashMap<String, bool>,
    /// config.toml's modification time when last read, and when looked at.
    stamp: Option<SystemTime>,
    checked: f64,
    /// When (app clock) the sidebar last docked beside the panes or left.
    pub(super) moved: f64,
    /// The sidebar's edge held: the width it took hold at and the width
    /// the pointer has it at now (`settings/sidebar_edge.rs`).
    pub(super) edge: Option<[f32; 2]>,
}

impl Views {
    pub(super) fn new(config: SidebarViews, prefs: &rune::prefs::Prefs) -> Self {
        let picked: Option<String> = prefs.get(PICKED);
        let (name, spec) = config.opening(picked.as_deref());
        Self {
            config,
            name,
            spec,
            classic_tabs: prefs.get("classic_tabs").unwrap_or(false),
            folds: prefs.get(FOLDS).unwrap_or_default(),
            stamp: stamp(),
            checked: 0.0,
            moved: f64::NEG_INFINITY,
            edge: None,
        }
    }

    /// The person's fold choice for `path` in this view.
    pub fn fold(&self, path: &str) -> Option<bool> {
        self.folds.get(&format!("{}|{path}", self.name)).copied()
    }

    /// Every view, with the name to show for it.
    pub fn listed(&self) -> Vec<(String, String)> {
        (self.config.all().into_iter())
            .map(|(name, spec)| {
                let title = spec.title_or(&name).to_owned();
                (name, title)
            })
            .collect()
    }

    /// The drawn view's title.
    pub fn title(&self) -> &str {
        self.spec.title_or(&self.name)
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

/// One palette row per view, the drawn one marked.
pub(crate) fn items(views: &Views) -> Vec<crate::palette::Item> {
    views
        .listed()
        .into_iter()
        .map(|(name, title)| crate::palette::Item {
            title: format!("Sidebar view: {title}"),
            detail: if name == views.name {
                "current".to_owned()
            } else {
                "organize the sidebar this way".to_owned()
            },
            kind: "sidebar-view",
            target: crate::palette::Target::SidebarView(name),
        })
        .collect()
}

impl Desk {
    /// Draw the view `name` names, and remember it.
    pub fn pick_sidebar_view(&mut self, name: &str) {
        let Some(spec) = self.views.config.get(name) else {
            return;
        };
        name.clone_into(&mut self.views.name);
        self.views.spec = spec;
        let _ = self.prefs.set(PICKED, name);
        self.want_glances();
    }

    /// The next view, wrapping: the palette's quick switch.
    pub fn next_sidebar_view(&mut self) {
        let listed = self.views.listed();
        let at = listed.iter().position(|(n, _)| *n == self.views.name);
        let next = at.map_or(0, |at| (at + 1) % listed.len().max(1));
        if let Some((name, _)) = listed.get(next) {
            let name = name.clone();
            self.pick_sidebar_view(&name);
        }
    }

    /// Fold or open the group at `path`, which is `folded` now.
    pub fn toggle_fold(&mut self, path: &str, folded: bool) {
        let key = format!("{}|{path}", self.views.name);
        self.views.folds.insert(key, !folded);
        let _ = self.prefs.set(FOLDS, &self.views.folds);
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
    fn a_fold_is_kept_per_view_and_a_pick_survives_a_reload() {
        let mut desk = crate::test_support::window();
        desk.toggle_fold("host:mini", true);
        assert_eq!(desk.views.fold("host:mini"), Some(false));
        desk.pick_sidebar_view("projects");
        assert_eq!(
            desk.views.fold("host:mini"),
            None,
            "each view folds its own"
        );
        assert_eq!(desk.views.title(), "Projects");
        desk.views.adopt(SidebarViews::default());
        assert_eq!(desk.views.name, "projects");
        let gone = SidebarViews {
            view: None,
            views: [("mine".to_owned(), ViewSpec::default())].into(),
        };
        desk.views.name = "mine".to_owned();
        desk.views.adopt(SidebarViews::default());
        assert_eq!(desk.views.name, phux_config_core::views::DEFAULT_VIEW);
        desk.views.adopt(gone);
        assert_eq!(desk.views.name, phux_config_core::views::DEFAULT_VIEW);
    }

    #[test]
    fn next_view_wraps() {
        let mut desk = crate::test_support::window();
        let count = desk.views.listed().len();
        for _ in 0..count {
            desk.next_sidebar_view();
        }
        assert_eq!(desk.views.name, phux_config_core::views::DEFAULT_VIEW);
    }
}
