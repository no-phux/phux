//! Opening, moving through, and running the command palette.

use super::{Desk, NoticeKind};
use phux_protocol::ids::ResourceId;

use crate::palette::{self, Hit, Mode, Target};

mod context;
mod desktop;
mod effective_keys;
mod paths;
#[cfg(test)]
mod recent_tests;
mod run;
mod split_hosts;
#[cfg(test)]
pub(crate) use context::CONTEXT_MENU;
pub(crate) use context::{MenuEntry, MenuFor, MenuRow};
pub(super) use paths::PathSearch;

pub(super) enum Selection {
    Initial,
    /// The first keyboard press reveals the phone's highlight.
    Keyed,
}

impl Desk {
    pub fn toggle_palette(&mut self) {
        if self.palette_open {
            self.close_palette();
            return;
        }
        self.palette_open = true;
        #[cfg(feature = "line2")]
        self.ask_pages_of_two();
        self.palette_picked = 0;
        self.palette_selection = Selection::Initial;
        self.palette_query.clear();
        // Ask once; the runtime keeps the field's focus from here.
        self.palette_query.focused = true;
    }

    /// The palette over everything else, listing `mode`.
    pub(super) fn open_palette(&mut self, mode: Mode) {
        self.close_inbox();
        self.close_palette();
        self.close_settings();
        self.toggle_palette();
        self.palette_mode = mode;
    }

    /// The themes, the current one highlighted; moving the highlight shows
    /// each one until Return keeps it or Escape puts the old one back.
    pub(super) fn open_themes(&mut self) {
        self.open_palette(Mode::Themes);
        let current = self.settings.theme;
        self.theme_before = Some(current);
        let at = crate::theme::all().position(|t| Some(t) == current);
        self.palette_picked = at.map_or(0, |i| i + 1);
    }

    /// The query changed: back to the first row, and a new search or preview.
    /// Typing in the general list never re-themes the window mid-word: it
    /// puts back the theme a preview replaced, and only a move onto a theme
    /// row (an arrow, ⌃N) previews one there.
    pub fn palette_edited(&mut self) {
        // Paths keep the rows they had, and so the pick, until the host
        // answers the new query (`install_path_answer`).
        if self.palette_mode != Mode::Paths {
            self.palette_picked = 0;
        }
        match self.palette_mode {
            Mode::Paths => self.search_paths(),
            Mode::Themes => self.preview_picked(),
            Mode::All => self.restore_previewed_theme(),
            _ => {}
        }
    }

    /// Put back the theme the general palette opened with, if a preview
    /// showed another.
    fn restore_previewed_theme(&mut self) {
        let Some(before) = self.theme_before.take() else {
            return;
        };
        if before != self.settings.theme {
            self.settings.theme = before;
            self.apply_theme();
        }
    }

    /// Show the highlighted theme without keeping it. The general palette
    /// shows the theme it opened with again once the highlight leaves the
    /// themes.
    pub(super) fn preview_picked(&mut self) {
        if !matches!(self.palette_mode, Mode::All | Mode::Sessions | Mode::Themes) {
            return;
        }
        let picked = self.palette_target(None);
        if let Some(Target::Session(name)) = &picked {
            self.prefetch_session(name);
        }
        let theme = match picked {
            Some(Target::Theme(id)) => {
                self.theme_before.get_or_insert(self.settings.theme);
                id.and_then(crate::theme::find)
            }
            _ => match self.theme_before {
                Some(before) if self.palette_mode == Mode::All => before,
                _ => return,
            },
        };
        if theme != self.settings.theme {
            self.settings.theme = theme;
            self.apply_theme();
        }
    }

    pub fn close_palette(&mut self) {
        if self.palette_open {
            self.retire_phone_dismissal();
            self.let_prefetch_go();
        }
        self.palette_open = false;
        self.palette_selection = Selection::Initial;
        self.palette_mode = Mode::All;
        self.palette_query.clear();
        self.palette_query.focused = false;
        self.connection.paths = None;
        self.connection.split_picker = None;
        if let Some(before) = self.theme_before.take() {
            self.settings.theme = before;
            self.apply_theme();
        }
        if std::mem::take(&mut self.settings_ui.return_from_themes) {
            self.settings_open = true;
            self.settings_ui.back_from_themes = true;
        }
    }

    /// Full catalog for the current query, including targets available to
    /// direct callers. The field and its keyboard cursor use `palette_rows`.
    pub fn palette_hits(&self) -> Vec<Hit> {
        let topology = self.connection.topology.as_ref();
        let query = &self.palette_query.text;
        match self.palette_mode {
            Mode::All => {
                #[cfg(feature = "line2")]
                if let Some(items) = self.items_on_two() {
                    let items = self.effective_key_hints(items);
                    return self.sectioned(palette::rank(items, query), &[]);
                }
                let native = self.native.is_some();
                let shown = self.addressable();
                let mut items = palette::phone::items(
                    topology,
                    &shown,
                    self.connection.reorder.order(),
                    native,
                    Self::resource_items(),
                );
                items.extend(crate::features::launch_items(self));
                self.sectioned(
                    palette::rank(self.effective_key_hints(items), query),
                    &shown,
                )
            }
            Mode::Mirror(source) => Self::mirror_items(source, query),
            Mode::Screens => self.screen_hits(query),
            Mode::SplitHosts => palette::rank(self.split_host_items(), query),
            Mode::Themes => palette::rank(palette::theme_items(), query),
            Mode::Tabs => crate::ui::tab_hits(self, query),
            Mode::Sessions => self.session_hits(query),
            // The host already matched them, best first.
            Mode::Paths => {
                let Some(search) = &self.connection.paths else {
                    return Vec::new();
                };
                let rows = search.rows.iter();
                let items =
                    rows.map(|(path, folder)| palette::path_item(path, *folder, &search.origin));
                palette::rank(items.collect(), "")
            }
        }
    }

    /// Return goes back to the last session. Typing also finds conversations
    /// and offers creation, without changing the order of the empty switcher.
    fn session_hits(&self, query: &str) -> Vec<Hit> {
        let topology = self.connection.topology.as_ref();
        let mut items = palette::session_items(topology, self.connection.reorder.order());
        if query.trim().is_empty() {
            let touched = |name: &str| {
                let sessions = topology.into_iter().flat_map(|t| &t.sessions);
                sessions.filter(|s| s.name == name).find_map(|s| s.touched)
            };
            let current = self.selected_session_name();
            let server = self.connection.view_server.as_deref().unwrap_or_default();
            let visited = |name: &str| self.machines.visited.rank(server, name);
            let hits = palette::rank(items, query);
            return palette::sections::recent_first(hits, current.as_deref(), visited, touched);
        }
        let shown = self.addressable();
        let conversations = shown.iter().filter(|r| r.agent.is_some());
        items.extend(palette::destinations(conversations, |r| r.session.clone()));
        items.extend(crate::features::launch_items(self));
        let mut hits = palette::rank(items, query);
        let new = palette::new_session_item(topology, query);
        let new = new.into_iter().chain(palette::new_worktree_item(query));
        hits.extend(new.map(Hit::unranked));
        if hits.is_empty() {
            return hits; // The general palette's shell fallback doesn't belong here.
        }
        self.sectioned(hits, &shown)
    }

    /// Remember the session the window is in now, however it got there (a
    /// sidebar click, a chord, the palette), so the switcher leads with the
    /// one it was in before.
    pub(super) fn note_visit(&mut self, client: &phux_client_runtime::Client) {
        let Some(server) = self.connection.view_server.as_deref() else {
            return;
        };
        let Some(session) = self.selected_entry(client) else {
            return;
        };
        if self.machines.visited.rank(server, &session.name) == Some(0) {
            return;
        }
        let (server, name) = (server.to_vec(), session.name.clone());
        self.machines.visited.note(&server, &name);
    }

    /// Remember the window was in `session` on the machine it shows.
    #[cfg(test)]
    pub(crate) fn was_in(&mut self, session: &str) {
        let server = self.connection.view_server.clone().unwrap_or_default();
        self.machines.visited.note(&server, session);
    }

    /// Whether a palette row is a terminal asking for you.
    fn palette_urgent(&self, item: &palette::Item) -> bool {
        match &item.target {
            Target::Terminal { id, .. } => self.activities.mark(id).needs_you(),
            #[cfg(feature = "line2")]
            Target::OnTwo(session, Some(block)) => self.waits_on_two(*session, *block),
            _ => false,
        }
    }

    /// The general palette's `hits` in sections (`palette::sections`).
    fn sectioned(&self, mut hits: Vec<Hit>, shown: &[crate::addressable::Addressable]) -> Vec<Hit> {
        let query = &self.palette_query.text;
        palette::sections::prefer_resume(&mut hits, shown, query.trim());
        palette::sections::arrange(hits, query, |item| self.palette_urgent(item))
    }

    /// Where the palette's section headings sit in `hits`, as
    /// `palette_hits` arranged them: the general list's and the session
    /// picker's (its sessions, then what typing would create).
    pub fn palette_headings(&self, hits: &[Hit]) -> Vec<(usize, &'static str)> {
        if !matches!(self.palette_mode, Mode::All | Mode::Sessions) {
            return Vec::new();
        }
        let query = &self.palette_query.text;
        palette::sections::headings(hits, query, |item| self.palette_urgent(item))
    }

    /// The theme the palette keeps on Escape: the one it opened over while
    /// the highlight previews others.
    pub fn kept_theme(&self) -> Option<&'static crate::theme::Theme> {
        self.theme_before.unwrap_or(self.settings.theme)
    }

    /// Select a session and show its focused terminal.
    pub fn show_session(&mut self, name: &str) {
        let Some(topology) = &self.connection.topology else {
            return;
        };
        let Some(session) = topology.sessions.iter().find(|s| s.name == name) else {
            return;
        };
        // A newer local selection retires only the old selection callback,
        // not the already journaled creation or its durable execution.
        self.link.creating = None;
        self.link.created = None;
        self.link.created_target = None;
        self.link.uncertain_session = None;
        let id = self
            .session_pane(session.id)
            .or_else(|| self.default_document(session.id));
        let Some(id) = id else {
            if let Some(client) = self.connection.client.clone() {
                let accepted = client.with_control(|control| {
                    if control.status() != phux_client_runtime::control::Status::Attached
                        || control.connection_epoch() != self.connection.view_epoch
                        || control.server().map(|server| server.id.as_slice())
                            != self.connection.view_server.as_deref()
                    {
                        return false;
                    }
                    control.attach_session(phux_protocol::wire::frame::AttachTarget::ByName(
                        name.to_owned(),
                    ));
                    true
                });
                if accepted {
                    self.wait_for_session(name.to_owned());
                }
            }
            return;
        };
        self.show(&id, name);
    }

    /// The pane a session opens on: the one it was left on, else its
    /// active tab's, else the server's focus, else its first. Skips panes
    /// whose stream was refused when another pane in the session can open.
    pub(super) fn session_pane(&self, session: u32) -> Option<ResourceId> {
        let topology = self.connection.topology.as_ref()?;
        let pick = |skip_refused: bool| {
            let panes = || {
                topology.panes.iter().filter(move |p| {
                    p.session_id == session
                        && !self.recently_closed(&p.terminal_id)
                        && (!skip_refused || !self.current_view_refused(&p.terminal_id))
                })
            };
            let listed = |id: &ResourceId| panes().any(|p| &p.terminal_id == id);
            let tab = (self.connection.tabs.by_session.get(&session))
                .and_then(|tabs| tabs.iter().find(|tab| tab.active))
                .and_then(|tab| self.tab_focus(tab));
            // Prefetch needs the terminal slot. Only an actual selection restores
            // the native view, after validating its parent and conversation ID.
            self.left_in(session)
                .filter(|id| listed(id))
                .or_else(|| tab.filter(|id| listed(id)))
                .cloned()
                .or_else(|| {
                    panes()
                        .find(|p| p.terminal_id == topology.focused_pane)
                        .or_else(|| panes().next())
                        .map(|p| p.terminal_id.clone())
                })
        };
        pick(true).or_else(|| pick(false))
    }
}
