//! Find in a terminal's history: a field over the focused pane, every match
//! the engine registers, and the current one selected and scrolled to.
//!
//! Search starts from the newest output, so ↩ walks back in time and ⇧↩
//! forward, as in iTerm and Ghostty.

use crate::num;
use phux_client_runtime::ViewId;
use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent, TextEdit, Tx};

use super::Desk;
use super::copy_mode::search::{Spot, spot};
use super::input::selection::Selected;

#[derive(Debug)]
pub struct Find {
    pub terminal: ResourceId,
    view: ViewId,
    /// Matches in document order, as start and end anchors.
    matches: Vec<(u64, u64)>,
    /// The current match; `None` with no matches.
    pub index: Option<usize>,
    /// A bound (the match cap or the anchor budget) hid more matches.
    truncated: bool,
}

/// What the bar on a phone says of a search.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Finding {
    pub(crate) status: String,
    /// The query is nowhere.
    pub(crate) is_miss: bool,
}

impl Find {
    /// "3 of 12", "no matches", or nothing before a query.
    pub fn status(&self, query: &str) -> String {
        if query.is_empty() {
            return String::new();
        }
        let Some(index) = self.index else {
            return "no matches".to_owned();
        };
        // Counted from the newest match, the way the user walks them.
        let total = self.matches.len();
        let more = if self.truncated { "+" } else { "" };
        format!("{} of {total}{more}", total - index)
    }
}

impl Desk {
    /// The search in what is on the screen.
    pub(crate) fn finding(&self) -> Option<Finding> {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            let (status, is_miss) = self.find_on_server()?.status();
            return Some(Finding { status, is_miss });
        }
        let shown = self.connection.shown.as_ref()?;
        let find = self.connection.find.as_ref();
        let find = find.filter(|find| find.terminal == shown.resource)?;
        let query = &self.connection.find_query.text;
        Some(Finding {
            status: find.status(query),
            is_miss: find.index.is_none() && !query.is_empty(),
        })
    }

    #[cfg_attr(
        not(feature = "line2"),
        expect(
            clippy::missing_const_for_fn,
            reason = "with 2.0 it asks what a block shows"
        )
    )]
    pub(crate) fn is_finding(&self) -> bool {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            return self.find_on_server().is_some();
        }
        self.connection.find.is_some()
    }

    /// Focus the field. It keeps its query, selected so that typing
    /// replaces it.
    fn focus_find(&mut self) {
        let query = &mut self.connection.find_query;
        query.focused = true;
        query.set_selection(0, query.text.len());
    }

    /// Open find on the focused pane, or focus its field again.
    pub fn open_find(&mut self) {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            self.open_find_on_server();
            if self.is_finding() {
                self.focus_find();
                self.search_on_server();
            }
            return;
        }
        let Some((terminal, view)) = self
            .connection
            .shown
            .as_ref()
            .and_then(|s| Some((s.resource.clone(), s.view?)))
        else {
            return;
        };
        self.focus_find();
        if self
            .connection
            .find
            .as_ref()
            .is_some_and(|f| f.terminal == terminal)
        {
            return;
        }
        self.close_find();
        self.connection.find = Some(Find {
            terminal,
            view,
            matches: Vec::new(),
            index: None,
            truncated: false,
        });
    }

    /// Search for the selected text, as macOS's ⌘E does.
    pub fn find_selection(&mut self) {
        let selected = match self.selected() {
            Selected::Text(text) => text,
            Selected::Nothing | Selected::TooLarge => String::new(),
        };
        let Some(line) = selected.lines().find(|l| !l.trim().is_empty()) else {
            return self.open_find();
        };
        let line: String = line.chars().take(512).collect();
        self.open_find();
        self.connection.find_query = TextEdit::new(line);
        self.connection.find_query.focused = true;
        self.run_search();
    }

    /// Search again for the field's text, landing on the newest match.
    pub fn run_search(&mut self) {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            return self.search_on_server();
        }
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(find) = &mut self.connection.find else {
            return;
        };
        let query = self.connection.find_query.text.clone();
        let Some(engine) = client.engine() else {
            return;
        };
        // An empty query frees the last search's anchors, which history
        // scrolling draws on too.
        let found = if query.is_empty() {
            let _ = engine.clear_view_search(find.view);
            None
        } else {
            engine.search_view_bounded(find.view, query, false).ok()
        };
        find.truncated = found.as_ref().is_some_and(|f| f.truncated);
        find.matches =
            found.map_or_default(|f| f.matches.into_iter().map(|m| (m.start, m.end)).collect());
        find.index = find.matches.len().checked_sub(1);
        self.show_match();
    }

    /// Older (`-1`) or newer (`1`) match, wrapping. With none, searches again.
    pub fn step_find(&mut self, delta: isize) {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            return self.step_find_on_server(delta);
        }
        let Some(find) = &mut self.connection.find else {
            return self.open_find();
        };
        let Some(index) = find.index else {
            return self.run_search();
        };
        find.index = Some(num::stepped(index, delta, find.matches.len()));
        self.show_match();
    }

    /// Recover an empty result in place, ready to type a replacement query.
    pub fn clear_find_search(&mut self, tx: &mut Tx) {
        if !self.is_finding()
            || self
                .modal()
                .is_some_and(|owner| owner != super::input::Modal::FindField)
        {
            return;
        }
        self.connection.find_query.clear();
        self.connection.find_query.focused = true;
        self.run_search();
        tx.focus("find-query", false);
    }

    fn show_match(&mut self) {
        let (Some(client), Some(find)) = (&self.connection.client, &self.connection.find) else {
            return;
        };
        let Some(engine) = client.engine() else {
            return;
        };
        match find.index.and_then(|i| find.matches.get(i)) {
            Some(&(start, end)) => {
                let _ = engine.set_view_selection(find.view, start, end, false);
                let _ = client.pin_viewport_view(find.view, start);
            }
            None => {
                let _ = engine.clear_view_selection(find.view);
            }
        }
        self.generation += 1;
    }

    /// The current match's ends, when find is open on `terminal`.
    pub(super) fn find_match(&self, terminal: &ResourceId) -> Option<(Spot, Spot)> {
        let find = self
            .connection
            .find
            .as_ref()
            .filter(|f| &f.terminal == terminal)?;
        let &(start, end) = find.matches.get(find.index?)?;
        let engine = self.connection.client.as_ref()?.engine()?;
        Some((
            spot(&engine, find.view, start)?,
            spot(&engine, find.view, end)?,
        ))
    }

    /// Close find, leaving the history where the last match put it.
    pub fn close_find(&mut self) {
        #[cfg(feature = "line2")]
        if self.shows_server() {
            self.connection.find_query.focused = false;
            return self.close_find_on_server();
        }
        let Some(find) = self.connection.find.take() else {
            return;
        };
        self.connection.find_query.focused = false;
        if let Some(engine) = self.connection.client.as_ref().and_then(|c| c.engine()) {
            let _ = engine.clear_view_selection(find.view);
            let _ = engine.clear_view_search(find.view);
        }
        self.generation += 1;
    }

    /// Keys inside the find field.
    pub fn find_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        // This field holds the keyboard, so the confirm bar answers here.
        if self.pending.is_some() {
            self.confirm_bar_key(event, tx);
            return true;
        }
        match event.key {
            // Over copy mode the field reads its search (`/`, `?`).
            Key::Enter if self.copy_search_commit() => tx.blur(),
            Key::Enter if event.mods.shift => self.step_find(1),
            Key::Enter | Key::Up => self.step_find(-1),
            Key::Down => self.step_find(1),
            Key::Escape => {
                self.close_find();
                self.copy_cursor_again();
                tx.blur();
            }
            _ => return false,
        }
        true
    }

    /// Release focus on the find bar's controls once find has closed.
    pub(in crate::desk) fn blur_closed_find(&self, tx: &mut Tx) {
        if !self.is_finding() && tx.focused().is_some_and(|key| key.starts_with("find-")) {
            tx.blur();
        }
    }

    /// Find belongs to one view; it closes when that pane loses its view.
    pub(super) fn keep_find(&mut self, tx: &mut Tx) {
        let alive = self.connection.find.as_ref().is_none_or(|find| {
            self.view_of(&find.terminal) == Some(find.view)
                && self
                    .connection
                    .shown
                    .as_ref()
                    .is_some_and(|s| s.resource == find.terminal)
        });
        if !alive {
            self.close_find();
            self.blur_closed_find(tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_confirm_bars_keys_win_over_the_find_field() {
        use crate::desk::Pending;
        use crate::desk::input::Modal;

        let mut desk = crate::test_support::window();
        desk.connection.find_query.focused = true;
        assert_eq!(desk.modal(), Some(Modal::FindField));
        desk.pending = Some(Pending::Close(phux_protocol::ids::ResourceId::local(1)));
        assert_eq!(desk.modal(), Some(Modal::Confirm));
        let key = |key| crate::keys::plain(key);
        assert!(!desk.confirm_key(&key(Key::Text("x".into()))));
        assert!(desk.confirm_key(&key(Key::Escape)));
        assert_eq!(desk.pending, None);
    }
    #[test]
    fn a_shortcut_that_leaves_the_pane_closes_find_and_gives_the_keyboard_back() {
        use crate::keys::Shortcut;
        use crate::test_support::drive::settle_frames;

        for (action, stays) in [(Shortcut::NewTerminal, false), (Shortcut::FindNext, true)] {
            let (_client, mut rt) = crate::test_support::input_fixture();
            rt.update(|desk, _| desk.open_find());
            settle_frames(&mut rt, 4, 1.0);
            let focused = |rt: &mut rune::Runtime<Desk>| {
                let mut key = None;
                rt.update(|_, tx| key = tx.focused().map(str::to_owned));
                key
            };
            assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));
            rt.update(|desk, tx| desk.shortcut(action, tx));
            rt.frame(0.0);
            assert_eq!(rt.state.connection.find.is_some(), stays, "{action:?}");
            assert_eq!(rt.state.connection.find_query.focused, stays, "{action:?}");
            assert_eq!(focused(&mut rt).is_some(), stays, "{action:?}");
        }
    }
}
