//! Opening, moving through, and running the command palette.

use rune::{Key, KeyEvent, Tx};

use super::{Desk, NoticeKind};
use crate::keys::Shortcut;
use crate::palette::{self, Hit, Mode, Target};

mod effective_keys;
mod extensions;
mod menus;
mod paths;
mod split_hosts;
pub(crate) use menus::with_menus;
pub(super) use paths::PathSearch;

/// What right-clicking a tab offers, in order.
pub(crate) const TAB_MENU: [Shortcut; 3] =
    [Shortcut::LockTab, Shortcut::RenameTab, Shortcut::CloseTab];

/// What right-clicking a pane offers, in order.
pub(crate) const CONTEXT_MENU: [Shortcut; 9] = [
    Shortcut::Copy,
    Shortcut::Paste,
    Shortcut::Screenshot,
    Shortcut::SelectAll,
    Shortcut::Find,
    Shortcut::SplitRight,
    Shortcut::SplitDown,
    Shortcut::SplitOnHost,
    Shortcut::CloseTerminal,
];

impl Desk {
    pub const fn close_menu(&mut self) {
        self.pointer.menu = None;
        self.pointer.tab_menu = false;
    }

    /// The right-click menu of the tab at `index`, which it selects first so
    /// the rows act on the active tab.
    pub fn open_tab_menu(&mut self, index: usize, at: rune::PointerPress) {
        self.select_tab(index);
        self.pointer.menu = Some(at);
        self.pointer.tab_menu = true;
    }

    /// A row of the context menu.
    pub fn context_pick(&mut self, action: Shortcut, tx: &mut Tx) {
        self.close_menu();
        // Over a popup, only what its keys may do.
        match self.modal() {
            Some(modal @ super::input::Modal::Popup) => self.modal_command(modal, action, tx),
            _ => self.shortcut(action, tx),
        }
    }

    /// A menu pick: the same rule as the chord.
    pub(crate) fn menu_command(&mut self, action: Shortcut, tx: &mut Tx) {
        match self.modal() {
            Some(modal) => self.modal_command(modal, action, tx),
            None => self.shortcut(action, tx),
        }
    }

    pub fn toggle_palette(&mut self) {
        if self.palette_open {
            self.close_palette();
            return;
        }
        self.palette_open = true;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if self.phone.is_none() {
            self.refresh_plugin_actions();
        }
        self.palette_picked = 0;
        self.palette_keyed = false;
        self.palette_query.clear();
        // Ask once; the runtime keeps the field's focus from here.
        self.palette_query.focused = true;
    }

    /// The palette listing every chord; picking one runs it.
    pub(super) fn show_shortcuts(&mut self) {
        self.open_palette(Mode::Shortcuts);
    }

    /// The palette listing the keys worth learning first.
    pub(super) fn show_essentials(&mut self) {
        self.open_palette(Mode::Essentials);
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
    pub fn palette_edited(&mut self) {
        self.palette_picked = 0;
        match self.palette_mode {
            Mode::Paths => self.search_paths(),
            Mode::Themes | Mode::All => self.preview_picked(),
            _ => {}
        }
    }

    /// Show the highlighted theme without keeping it. The general palette
    /// shows the theme it opened with again once the highlight leaves the
    /// themes.
    fn preview_picked(&mut self) {
        let general = self.palette_mode == Mode::All;
        if !general && self.palette_mode != Mode::Themes {
            return;
        }
        let hits = self.palette_hits();
        let theme = match hits.get(self.palette_picked).map(|h| &h.item.target) {
            Some(Target::Theme(id)) => {
                self.theme_before.get_or_insert(self.settings.theme);
                id.and_then(crate::theme::find)
            }
            _ => match self.theme_before {
                Some(before) if general => before,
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
        }
        self.palette_open = false;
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

    /// The tabs of every session that has two or more, for the palette's
    /// headings; a session whose arrangement hasn't arrived has none.
    fn palette_tabs(&self, listed: &[phux_protocol::ids::ResourceId]) -> Vec<palette::TabGroup> {
        let (Some(client), Some(topology)) = (&self.connection.client, &self.connection.topology)
        else {
            return Vec::new();
        };
        let org = client.organization();
        let mut out = Vec::new();
        for session in &topology.sessions {
            let doc = session.key.and_then(|key| org.arrangement_document(&key));
            let tabs = doc.map_or_else(Vec::new, |(_, _, doc, _)| super::tabs::list(&doc, listed));
            if tabs.len() < 2 {
                continue;
            }
            out.extend(tabs.iter().map(|tab| palette::TabGroup {
                title: self.tab_label(tab),
                session: session.name.clone(),
                panes: tab.resources.clone(),
            }));
        }
        out
    }

    /// Current query's rows, best first.
    pub fn palette_hits(&self) -> Vec<Hit> {
        let topology = self.connection.topology.as_ref();
        let query = &self.palette_query.text;
        match self.palette_mode {
            Mode::All if self.phone.is_some() => {
                let native = self.native.is_some();
                let items = palette::phone::items(
                    topology,
                    self.connection.reorder.order(),
                    native,
                    Self::resource_items(),
                );
                self.sectioned(palette::rank(self.effective_key_hints(items), query))
            }
            Mode::All => {
                // Quick-terminal action leads; mirrors follow the native rows.
                let mut items: Vec<palette::Item> = self
                    .quick
                    .is_some()
                    .then(|| palette::Item {
                        title: "Move to a Tab".to_owned(),
                        detail: "into the main window".to_owned(),
                        kind: palette::sections::SUGGESTED_KIND,
                        target: Target::MoveToTab,
                    })
                    .into_iter()
                    .collect();
                let shown = self.addressable();
                items.extend(palette::items(
                    topology,
                    &shown,
                    self.connection.reorder.order(),
                ));
                let server = self.connection.client.as_ref().and_then(|c| c.server());
                items = self.effective_key_hints(items);
                for item in &mut items {
                    if let (Target::Action(action), Some(server)) = (&item.target, &server)
                        && let Some(feature) = super::compat::too_old(server, *action)
                    {
                        item.detail = format!("server too old for {feature}");
                    }
                }
                items.extend(self.extension_items());
                items.extend(super::keep_awake::items(
                    self.connection.keep_awake.as_ref(),
                ));
                items.push(super::size_lock::item(self.connection.size_locked));
                items.extend(super::views::items(&self.views));
                items.extend(self.forward_items());
                items.extend(self.port_offer_items());
                items.extend(Self::resource_items());
                let listed: Vec<_> = shown.iter().map(|r| r.id.clone()).collect();
                let tabs = self.palette_tabs(&listed);
                self.sectioned(palette::rank_grouped(items, &tabs, query))
            }
            Mode::Mirror(source) => Self::mirror_items(source, query),
            Mode::Screens => self.screen_hits(query),
            Mode::SplitHosts => palette::rank(self.split_host_items(), query),
            Mode::Shortcuts => palette::rank(self.shortcut_catalog(), query),
            Mode::Essentials => {
                palette::rank(self.effective_key_hints(palette::essential_items()), query)
            }
            Mode::Themes => palette::rank(palette::theme_items(), query),
            Mode::Sessions => {
                let mut hits = palette::rank(
                    palette::session_items(topology, self.connection.reorder.order()),
                    query,
                );
                let new = palette::new_session_item(topology, query);
                let new = new.into_iter().chain(palette::new_worktree_item(query));
                hits.extend(new.map(|item| Hit {
                    item,
                    score: 0,
                    matched: Vec::new(),
                }));
                hits
            }
            Mode::Popup => {
                let item = super::popup::item(query);
                let hit = item.map(|item| Hit {
                    item,
                    score: 0,
                    matched: Vec::new(),
                });
                hit.into_iter().collect()
            }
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

    /// Whether a palette row is a terminal asking for you.
    fn palette_urgent(&self, item: &palette::Item) -> bool {
        match &item.target {
            Target::Terminal { id, .. } => self.activities.mark(id).needs_you(),
            _ => false,
        }
    }

    /// The general palette's `hits` in sections (`palette::sections`).
    fn sectioned(&self, hits: Vec<Hit>) -> Vec<Hit> {
        let query = &self.palette_query.text;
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

    /// The point under the focused pane's cursor, in window points, where
    /// the path picker opens.
    pub fn cursor_point(&self) -> Option<[f32; 2]> {
        let shown = self.connection.shown.as_ref()?;
        let frame = self.connection.client.as_ref()?.acquire_view(shown.view?)?;
        let [x, y] = *self.connection.origins.get(&shown.resource)?;
        let m = self.metrics();
        let (col, row) = (f32::from(frame.cursor.col), f32::from(frame.cursor.row));
        Some([x + col * m.cell_w, y + (row + 1.0) * m.cell_h])
    }

    /// Put a picked path at its pane's prompt as one shell word.
    fn insert_path(&mut self, path: &str, search: &PathSearch) {
        let still_there = self
            .connection
            .topology
            .as_ref()
            .is_some_and(|t| t.pane(&search.terminal).is_some());
        let word = crate::paths::shell_word(path, &search.origin);
        match word.filter(|_| still_there) {
            Some(word) => self.paste(&search.terminal, &word),
            None => self.say(
                NoticeKind::Error,
                "That pane is gone; nothing was inserted.",
            ),
        }
    }

    /// Arrow keys and Escape inside the palette's field.
    pub fn palette_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        // Only the rendered rows can be highlighted.
        let count = self.palette_hits().len().min(palette::ROWS);
        let moved = super::input::list_nav(count, self.palette_picked, &event.key);
        match (&event.key, moved) {
            // The first press on a phone's touch list shows the row Return
            // runs before it moves anything.
            (_, Some(_)) if !self.palette_pick_shown() => self.palette_keyed = true,
            (_, Some(next)) => self.palette_picked = next,
            (Key::Escape, None) => {
                self.close_palette();
                tx.blur();
            }
            _ => return false,
        }
        tx.scroll_into_view(format!("palette-row-{}", self.palette_picked));
        self.preview_picked();
        true
    }

    /// Whether the picked row is drawn as picked. A phone's touch list
    /// shows none until a query, an arrow or the Themes preview makes one
    /// the row Return runs.
    pub fn palette_pick_shown(&self) -> bool {
        self.phone.is_none()
            || self.palette_keyed
            || self.palette_mode == Mode::Themes
            || !self.palette_query.text.trim().is_empty()
    }

    /// Run the highlighted row, or the row at `index`. Return never runs a
    /// row nobody can see picked: on a phone's untouched list it shows the
    /// first one instead, and a second Return runs it.
    pub fn palette_run(&mut self, index: Option<usize>, tx: &mut Tx) {
        if index.is_none() && !self.palette_pick_shown() {
            self.palette_keyed = true;
            return;
        }
        let hits = self.palette_hits();
        let picked = self.palette_picked.min(hits.len().saturating_sub(1));
        let Some(hit) = hits.get(index.unwrap_or(picked)).cloned() else {
            return;
        };
        self.commit_palette(hit.item.target, tx);
    }

    /// Pointer events name the row drawn, never the row at a now-stale index.
    pub fn palette_run_target(&mut self, target: Target, tx: &mut Tx) {
        if self.palette_open
            && self
                .palette_hits()
                .iter()
                .any(|hit| hit.item.target == target)
        {
            self.commit_palette(target, tx);
        }
    }

    fn commit_palette(&mut self, target: Target, tx: &mut Tx) {
        if matches!(target, Target::Theme(_)) {
            // Chosen, so closing doesn't put the old one back.
            self.theme_before = None;
        }
        let search = self.connection.paths.take();
        self.close_palette();
        tx.blur();
        self.run_palette_target(target, search, tx);
    }

    fn run_palette_target(&mut self, target: Target, search: Option<PathSearch>, tx: &mut Tx) {
        match target {
            Target::Mirror(source) => self.open_palette(Mode::Mirror(source)),
            Target::StartMirror(source, target) => self.ask_mirror(source, target),
            Target::Screens => self.open_screens(),
            Target::Screen(host, target) => self.start_screen(host, &target),
            Target::SplitHost(host, dir) => self.split_on(dir, host),
            Target::Terminal { id, session } => self.show(&id, &session),
            Target::Session(name) => self.show_session(&name),
            Target::Action(action) => self.shortcut(action, tx),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Target::Extension(action, generation) => self.run_plugin_action(action, generation),
            Target::Feature(id) => crate::features::palette_run(self, &id, tx),
            Target::MoveToTab => self.move_to_tab(),
            Target::Theme(id) => self.choose_theme(id.and_then(crate::theme::find)),
            Target::NewSession(name) => self.create_session(name),
            Target::NewWorktree(branch) => self.new_worktree(&branch),
            Target::Popup(line) => self.open_popup(&line),
            Target::KeepAwake(mode) => self.set_keep_awake(mode),
            Target::SidebarView(name) => self.pick_sidebar_view(&name),
            Target::SizeLock(locked) => self.set_size_lock(locked),
            Target::StopForward(local) => self.stop_forward(Some(local)),
            Target::StopForwards => self.stop_forward(None),
            Target::ForwardPort(terminal, port) => self.forward_port(&terminal, port),
            Target::Path(path) => {
                if let Some(search) = search {
                    self.insert_path(&path, &search);
                }
            }
        }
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
        self.link.uncertain_session = None;
        let panes = || topology.panes.iter().filter(|p| p.session_id == session.id);
        let pane = panes()
            .find(|p| p.terminal_id == topology.focused_pane)
            .or_else(|| panes().next());
        let id = pane
            .map(|p| p.terminal_id.clone())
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
}
