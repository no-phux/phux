//! Moving the palette's pick from its field and running the picked row.

use rune::{Key, KeyEvent, Tx};

use super::{PathSearch, Selection};
use crate::desk::input::list_nav;
use crate::desk::{Desk, NoticeKind};
use crate::palette::{Mode, Target};

impl Desk {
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
        let rows = self.palette_rows();
        let count = self.palette_mode.rendered_rows(rows.len());
        let typed = !self.palette_query.text.is_empty();
        let current = self.selected_row(&rows).unwrap_or(self.palette_picked);
        let moved = list_nav(count, current, event, typed);
        match (&event.key, moved) {
            // The first press on a phone's touch list shows the row Return
            // runs before it moves anything.
            (_, Some(_)) if !self.palette_pick_shown() => self.palette_selection = Selection::Keyed,
            (_, Some(next)) => {
                self.palette_picked = next;
                if self.palette_home() {
                    self.palette_selection = Selection::Suggestion(rows[next].item.target.clone());
                }
            }
            (Key::Escape, None) => {
                self.close_palette();
                tx.blur();
                return true;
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
            || matches!(self.palette_selection, Selection::Keyed)
            || self.palette_mode == Mode::Themes
            || !self.palette_query.text.trim().is_empty()
    }

    /// A live catalog can shrink or move the selection past the rendered list.
    pub(crate) fn palette_pick(&self, count: usize) -> Option<usize> {
        let last = self.palette_mode.rendered_rows(count).checked_sub(1)?;
        self.palette_pick_shown()
            .then_some(self.palette_picked.min(last))
    }

    pub(crate) fn selected_row(&self, rows: &[crate::palette::Hit]) -> Option<usize> {
        if self.palette_home()
            && let Selection::Suggestion(target) = &self.palette_selection
        {
            return rows.iter().position(|hit| hit.item.target == *target);
        }
        self.palette_pick(rows.len())
    }

    pub(in crate::desk) fn palette_target(&self, index: Option<usize>) -> Option<Target> {
        let hits = self.palette_rows();
        let at = index.or_else(|| self.selected_row(&hits))?;
        hits.into_iter().nth(at).map(|hit| hit.item.target)
    }

    /// Run the highlighted row, or the row at `index`. Return never runs a
    /// row nobody can see picked: on a phone's untouched list it shows the
    /// first one instead, and a second Return runs it.
    pub fn palette_run(&mut self, index: Option<usize>, tx: &mut Tx) {
        if index.is_none() && !self.palette_pick_shown() {
            self.palette_selection = Selection::Keyed;
            return;
        }
        // A pending path query's rows are the last query's.
        if index.is_none() && self.hold_return_for_paths() {
            return;
        }
        if let Some(target) = self.palette_target(index) {
            self.commit_palette(target, tx);
        }
    }

    /// Pointer events name the row drawn, never the row at a now-stale index.
    pub fn palette_run_target(&mut self, target: Target, tx: &mut Tx) {
        if !self.palette_open {
            return;
        }
        let rows = self.palette_rows();
        let visible = self.palette_mode.rendered_rows(rows.len());
        if rows[..visible].iter().any(|hit| hit.item.target == target) {
            self.commit_palette(target, tx);
        }
    }

    fn commit_palette(&mut self, target: Target, tx: &mut Tx) {
        if matches!(target, Target::Theme(_)) {
            // Chosen, so closing doesn't put the old one back.
            self.theme_before = None;
        }
        let search = self.connection.paths.take();
        let tab = self.shown_tab();
        self.close_palette();
        tx.blur();
        self.run_palette_target(target, search, tx);
        self.land_tab_change(tab, tx);
    }

    fn run_palette_target(&mut self, target: Target, search: Option<PathSearch>, tx: &mut Tx) {
        #[cfg(feature = "line2")]
        let Some(target) = self.run_on_two(target, tx) else {
            return;
        };
        match target {
            Target::Mirror(source) => self.open_palette(Mode::Mirror(source)),
            Target::StartMirror(source, target) => self.ask_mirror(source, target),
            Target::Screens => self.open_screens(),
            Target::Screen(host, target) => self.start_screen(host, &target),
            Target::SplitHost(host, dir) => self.split_on(dir, host),
            Target::Tab { tab, .. } => {
                if let Some(index) = self.tab_index(tab) {
                    self.select_tab(index);
                }
            }
            Target::Terminal { id, session } => self.show(&id, &session),
            Target::Session(name) => self.show_session(&name),
            Target::Action(action) => self.shortcut(action, tx),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Target::Extension(action, generation) => self.run_plugin_action(action, generation),
            Target::Feature(id) => crate::features::palette_run(self, &id, tx),
            Target::Setting(title) => crate::ui::run_setting(self, title),
            // Only while such a computer is on the screen.
            #[cfg(feature = "line2")]
            Target::OnTwo(..) | Target::Page(_) => {}
            Target::MoveToTab => self.move_to_tab(),
            Target::Theme(id) => self.choose_theme(id.and_then(crate::theme::find)),
            Target::NewSession(name) => self.create_session(name),
            Target::NewWorktree(branch) => self.new_worktree(&branch),
            Target::Popup(line) => self.open_popup(&line),
            Target::RunInTab(line) => self.run_in_new_tab(&line, None),
            Target::KeepAwake(mode) => self.set_keep_awake(mode),
            Target::SidebarView(name) => self.pick_sidebar_view(&name),
            Target::PinSession(owner, key, pinned) => self.set_session_pin(owner, key, pinned),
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
}
