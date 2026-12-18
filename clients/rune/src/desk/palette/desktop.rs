//! The desktop palette opens on a short list. Typing searches the full
//! catalog, independent of which rows happened to be suggested.

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::palette::{self, Hit, Mode, Target};

const ACTIONS: [Shortcut; 6] = [
    Shortcut::NewTerminal,
    Shortcut::SplitRight,
    Shortcut::NewSession,
    Shortcut::SwitchSession,
    Shortcut::Settings,
    Shortcut::KeyboardShortcuts,
];

impl Desk {
    pub(super) fn palette_home(&self) -> bool {
        self.palette_open
            && self.phone.is_none()
            && self.palette_mode == Mode::All
            && self.palette_query.text.trim().is_empty()
    }

    /// Every input path uses the same row order as the view. Keep the
    /// complete result count for typed searches and the other pickers.
    pub(crate) fn palette_rows(&self) -> Vec<Hit> {
        if !self.palette_home() {
            return self.palette_hits();
        }
        let mut rows = Vec::new();
        if self.quick.is_some() {
            rows.push(Hit::unranked(Self::move_to_tab_item()));
        }
        rows.extend(self.active_panes());
        rows.extend(self.recent_sessions());
        let commands = ACTIONS
            .into_iter()
            .filter_map(crate::keys::command)
            .map(|command| palette::action_item(command, command.hint()));
        rows.extend(
            self.effective_key_hints(commands.collect())
                .into_iter()
                .map(Hit::unranked),
        );
        rows
    }

    pub(super) fn move_to_tab_item() -> palette::Item {
        palette::Item {
            title: "Move to a Tab".to_owned(),
            detail: "into the main window".to_owned(),
            kind: palette::sections::SUGGESTED_KIND,
            target: Target::MoveToTab,
        }
    }

    /// Surface requests for attention first, then work in progress. A
    /// large workspace should still leave the everyday actions in reach.
    fn active_panes(&self) -> Vec<Hit> {
        let shown = self.addressable();
        let panes = shown
            .iter()
            .filter(|r| matches!(r.work_kind(), "terminal" | "conversation"));
        let urgent = panes
            .clone()
            .filter(|r| self.activities.mark(&r.id).needs_you());
        let live = panes.filter(|r| self.activities.mark(&r.id).live());
        palette::destinations(urgent.take(2).chain(live.take(1)), |r| r.session.clone())
            .map(Hit::unranked)
            .collect()
    }

    /// Only visits on this machine count. Skip the current session and
    /// sessions that have since disappeared from the switcher.
    fn recent_sessions(&self) -> Vec<Hit> {
        let Some(topology) = &self.connection.topology else {
            return Vec::new();
        };
        let server = self.connection.view_server.as_deref().unwrap_or_default();
        let current = self.selected_session_name();
        self.machines
            .visited
            .recent(server)
            .filter(|&name| Some(name) != current.as_deref() && !crate::desk::quick::hidden(name))
            .filter(|&name| topology.sessions.iter().any(|s| s.name == name))
            .take(2)
            .map(|name| {
                Hit::unranked(palette::Item {
                    title: name.to_owned(),
                    detail: String::new(),
                    kind: "recent-session",
                    target: Target::Session(name.to_owned()),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, Tx};

    #[test]
    fn urgent_and_live_panes_leave_room_for_commands() {
        use crate::test_support::server;
        let mut desk = crate::test_support::window();
        let sessions = vec![server::session(1, "work", 1)];
        let panes = (1..=5).map(|id| server::bare_pane(id, 1, "work")).collect();
        let mut topology = crate::desk::topology(sessions, panes);
        server::terminal_resources(&mut topology);
        desk.connection.topology = Some(topology);
        for id in 1..=5 {
            let state = if id <= 2 { "working" } else { "blocked" };
            desk.activities
                .apply(&server::agent(id, "claude", state), &[]);
        }
        desk.toggle_palette();
        let rows = desk.palette_rows();
        assert_eq!(rows.len(), ACTIONS.len() + 3);
        assert_eq!(
            desk.palette_headings(&rows),
            [(0, "Needs you"), (2, "Panes"), (3, "Commands")]
        );
    }

    #[test]
    fn typing_searches_beyond_the_suggestions_and_clearing_restores_them() {
        let mut desk = crate::test_support::window();
        desk.toggle_palette();
        let home = desk.palette_rows();
        let actions: Vec<_> = home.iter().map(|h| h.item.target.clone()).collect();
        assert_eq!(actions, ACTIONS.map(Target::Action));
        assert!(desk.palette_headings(&home).is_empty());
        let catalog = desk.palette_hits();
        assert!(
            home.iter()
                .all(|row| catalog.iter().any(|h| h.item == row.item))
        );

        for (query, expected) in [
            ("rename tab", Target::Action(Shortcut::RenameTab)),
            ("nord", Target::Theme(Some("nord"))),
        ] {
            desk.palette_query.replace_text(query);
            desk.palette_edited();
            assert_eq!(desk.palette_rows(), desk.palette_hits());
            assert_eq!(desk.palette_target(None), Some(expected));
        }
        desk.palette_picked = 12;
        desk.palette_query.replace_text("  ");
        desk.palette_edited();
        assert_eq!(desk.palette_rows(), home);
        assert_eq!(desk.palette_picked, 0);
    }

    #[test]
    fn a_delayed_click_cannot_run_a_search_result_after_clearing_the_field() {
        let mut desk = crate::test_support::window();
        desk.toggle_palette();
        desk.palette_query.replace_text("keyboard shortcuts");
        desk.palette_edited();
        let target = Target::Action(Shortcut::EssentialShortcuts);
        assert!(desk.palette_rows().iter().any(|h| h.item.target == target));
        desk.palette_query.clear();
        desk.palette_edited();
        desk.palette_run_target(target, &mut Tx::default());
        assert!(desk.palette_open);
        assert_eq!(desk.palette_mode, Mode::All);
    }

    #[test]
    fn up_wraps_to_the_last_visible_row_and_return_runs_the_same_target_as_a_click() {
        for click in [false, true] {
            let mut desk = crate::test_support::window();
            desk.toggle_palette();
            let mut tx = Tx::default();
            let last = desk.palette_rows().pop().unwrap().item.target;
            if click {
                desk.palette_run_target(last, &mut tx);
            } else {
                assert!(desk.palette_key(&crate::keys::plain(Key::Up), &mut tx));
                assert_eq!(desk.palette_target(None), Some(last));
                desk.palette_run(None, &mut tx);
            }
            assert_eq!(desk.palette_mode, Mode::Shortcuts);
            assert_eq!(desk.palette_rows(), desk.palette_hits());
        }
    }

    #[test]
    fn phones_and_specialized_pickers_keep_their_own_lists() {
        let mut desk = crate::test_support::window();
        for mode in [Mode::Sessions, Mode::Themes, Mode::Essentials, Mode::Tabs] {
            desk.open_palette(mode);
            assert_eq!(desk.palette_rows(), desk.palette_hits());
        }
        desk.phone.get_or_insert_default();
        desk.open_palette(Mode::All);
        assert_eq!(desk.palette_rows(), desk.palette_hits());
    }
}
