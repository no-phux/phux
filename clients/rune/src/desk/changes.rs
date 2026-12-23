//! Window effects for the feature-owned read-only Changes panel.

use phux_client_runtime::Client;
use phux_client_runtime::control::Status;
use rune::{Key, KeyEvent, Tx};

use super::{Desk, NoticeKind};
use crate::keys::Shortcut;

pub(crate) const DIFF_SELECTION: &str = "changes-diff-patch";
/// The scroller the picked file's diff reads in.
pub(crate) const DIFF_PANE: &str = "changes-diff";

impl Desk {
    pub(super) fn open_changes(&mut self) {
        let shown = self.shown_layout_owner().cloned();
        let Some(terminal) = shown.filter(|id| !self.is_document(id)) else {
            return self.say(NoticeKind::Error, "Focus a pane to see its changes.");
        };
        self.close_inbox();
        self.close_settings();
        self.connection.changes.open(terminal);
        self.refresh_changes();
    }

    pub const fn close_changes(&mut self) {
        self.connection.changes.close();
    }

    pub fn refresh_changes(&mut self) {
        self.connection.changes.refresh(
            self.connection.client.as_deref(),
            self.connection.status == Status::Attached,
        );
    }

    pub(super) fn take_changes(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let changed = self
            .connection
            .changes
            .take_answers(client, self.connection.status == Status::Attached);
        self.top_of_new_diff(tx);
        changed
    }

    /// Another file's diff starts at its top, never where the last one
    /// was read to.
    fn top_of_new_diff(&mut self, tx: &mut Tx) {
        if self.connection.changes.take_moved() {
            tx.scroll_to_instant(DIFF_PANE, 0.0, 0.0);
        }
    }

    pub fn pick_change(&mut self, index: usize, tx: &mut Tx) {
        self.connection.changes.pick(
            index,
            self.connection.client.as_deref(),
            self.connection.status == Status::Attached,
        );
        self.top_of_new_diff(tx);
        tx.scroll_into_view(format!("changes-row-{index}"));
    }

    /// Copy/Select All act only within the patch, including from the Edit menu.
    pub(crate) fn changes_selection(&self, action: Shortcut, tx: &mut Tx) {
        if !matches!(self.connection.changes.diff, Some(Ok(_))) {
            return;
        }
        match action {
            Shortcut::SelectAll => tx.select_all_text(DIFF_SELECTION),
            Shortcut::Copy => {
                let text = tx.text_selection().filter(|selection| {
                    selection
                        .texts()
                        .iter()
                        .all(|run| run.path().split('/').any(|part| part == DIFF_SELECTION))
                });
                if let Some(selection) = text {
                    tx.copy(selection.text().to_owned());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn changes_key(&mut self, event: &KeyEvent, action: Option<Shortcut>, tx: &mut Tx) {
        if let Some(action) = action.or_else(|| selection_chord(event)) {
            self.changes_selection(action, tx);
            return;
        }
        let (count, at) = (
            self.connection.changes.rows().len(),
            self.connection.changes.picked,
        );
        match &event.key {
            Key::Escape => self.close_changes(),
            Key::Down | Key::Tab if count > 0 => self.pick_change((at + 1) % count, tx),
            Key::Up if count > 0 => self.pick_change((at + count - 1) % count, tx),
            Key::Text(key) if key == "r" => self.refresh_changes(),
            _ => {}
        }
    }
}

const fn selection_chord(event: &KeyEvent) -> Option<Shortcut> {
    let m = event.mods;
    if !m.cmd || m.shift || m.alt || (m.ctrl && m.logo) {
        return None;
    }
    match event.key {
        Key::Command('a') => Some(Shortcut::SelectAll),
        Key::Command('c') => Some(Shortcut::Copy),
        _ => None,
    }
}
