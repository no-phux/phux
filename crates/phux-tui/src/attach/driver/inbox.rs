//! Keyboard triage over the keeper's ranked snapshot. No local lifecycle:
//! only a returned receipt can become the target of quick undo.
mod paint;
mod terminal;
#[cfg(test)]
mod tests;

use crate::render::overlay::line_edit::LineEdit;
use phux_protocol::input::{
    InputEvent,
    key::{KeyAction, KeyEvent, ModSet, PhysicalKey as Key},
};
use phux_work::decision::{Action, Decision, Payload, State};
pub use terminal::Window;

/// The shell owns the socket, request IDs and dispatch.
pub enum Intent {
    /// Restore the terminal and exit.
    Quit,
    /// Inspect the selected source, subject to local routing checks.
    Drill,
    /// Submit once, against exactly the revision shown.
    Act {
        /// Keeper identity.
        id: String,
        /// Compare-and-set precondition.
        revision: u64,
        /// Advertised capability.
        action: Action,
        /// Choice or plain text.
        value: Option<String>,
    },
}

impl std::fmt::Debug for Intent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Quit => f.write_str("Quit"),
            Self::Drill => f.write_str("Drill"),
            Self::Act { action, .. } => f.debug_tuple("Act").field(action).finish(),
        }
    }
}

const TABS: [&str; 3] = ["Needs you", "In progress", "Closed"];

const fn readable(area: ratatui::layout::Rect) -> bool {
    area.height >= 8 && area.width >= 24
}

const fn tab(row: &Decision) -> usize {
    match row.state {
        State::NeedsYou => 0,
        State::InProgress => 1,
        State::Resolved | State::Deferred => 2,
    }
}

fn allows(row: &Decision, action: Action) -> bool {
    row.actions.iter().any(|cap| cap.action == action)
}

fn primary(row: &Decision) -> Option<(Action, &'static str)> {
    [(Action::Approve, "Approve"), (Action::Apply, "Apply")]
        .into_iter()
        .find(|(action, _)| allows(row, *action))
}

fn request(row: &Decision, action: Action, value: Option<String>) -> Option<Intent> {
    allows(row, action).then(|| Intent::Act {
        id: row.id.clone(),
        revision: row.revision,
        action,
        value,
    })
}

#[derive(Default)]
enum Mode {
    #[default]
    Browse,
    Detail,
    Filter(LineEdit),
    Write(Action, LineEdit),
    Choose(usize),
    Stale,
}

/// Selection is sticky by identity across ranking changes. Editing is
/// sticky by revision too: a refresh must never retarget a draft.
#[derive(Default)]
pub struct Inbox {
    items: Vec<Decision>,
    visible: Vec<usize>,
    tab: usize,
    at: usize,
    scroll: u16,
    filter: String,
    mode: Mode,
    undo: Option<(String, u64)>,
    notice: String,
    live_error: Option<String>,
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbox")
            .field("visible", &self.visible.len())
            .finish_non_exhaustive()
    }
}

impl Inbox {
    /// Mark a partial snapshot so a disconnected live source cannot look empty.
    pub fn coverage(&mut self, error: Option<String>) {
        self.live_error = error;
    }

    /// The same item the user sees, including its source identity.
    #[must_use]
    pub fn selected(&self) -> Option<&Decision> {
        self.items.get(*self.visible.get(self.at)?)
    }

    /// Report an error without dismissing the inbox.
    pub fn notify(&mut self, message: String) {
        self.notice = message;
    }

    /// Record only a confirmed mutation, never an optimistic state change.
    pub fn committed(&mut self, item: &Decision) {
        self.undo = allows(item, Action::Undo).then(|| (item.id.clone(), item.revision));
        self.mode = Mode::Browse;
        self.scroll = 0;
    }

    /// Install a complete server-ordered snapshot.
    pub fn replace(&mut self, items: Vec<Decision>) {
        let previous = self.selected().map(|d| (d.id.clone(), d.revision));
        self.items = items;
        if self.undo_target().is_none() {
            self.undo = None;
        }
        self.project();
        let Some((id, revision)) = previous else {
            return;
        };
        if let Some(pos) = self.visible.iter().position(|&i| self.items[i].id == id) {
            self.at = pos;
            if self.items[self.visible[pos]].revision == revision {
                return;
            }
        }
        self.scroll = 0;
        if matches!(self.mode, Mode::Detail) {
            self.mode = Mode::Browse;
        } else if matches!(self.mode, Mode::Write(..) | Mode::Choose(_)) {
            // Dictation may still be arriving. Never turn it into shortcuts.
            self.mode = Mode::Stale;
        }
    }

    fn project(&mut self) {
        let query = self.filter.to_lowercase();
        self.visible = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let agent = row.provenance.harness.as_deref().unwrap_or_default();
                let matches = query.is_empty()
                    || [row.source.as_str(), agent, &row.title]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query));
                (tab(row) == self.tab && matches).then_some(i)
            })
            .collect();
        self.at = self.at.min(self.visible.len().saturating_sub(1));
    }

    fn event(&mut self, event: InputEvent) -> Option<Intent> {
        match event {
            InputEvent::Paste(paste) => {
                if let Mode::Write(_, edit) | Mode::Filter(edit) = &mut self.mode {
                    edit.insert(&String::from_utf8_lossy(&paste.data).replace(['\r', '\n'], " "));
                }
                None
            }
            InputEvent::Key(key) if key.action != KeyAction::Release => self.key(&key),
            _ => None,
        }
    }

    fn key(&mut self, key: &KeyEvent) -> Option<Intent> {
        self.notice.clear();
        if key.mods == ModSet::CTRL && key.key == Key::C {
            return Some(Intent::Quit);
        }
        if key.key == Key::Escape {
            self.mode = Mode::Browse;
            self.scroll = 0;
            return None;
        }
        match &mut self.mode {
            Mode::Browse | Mode::Detail => self.browse(key),
            Mode::Stale => None,
            Mode::Choose(_) => self.choice(key.key),
            Mode::Write(_, edit) | Mode::Filter(edit) => {
                if key.key == Key::Enter {
                    return self.submit();
                }
                edit.handle_key(key);
                None
            }
        }
    }

    fn submit(&mut self) -> Option<Intent> {
        match &self.mode {
            Mode::Filter(edit) => {
                self.filter = edit.as_str().trim().to_owned();
                self.mode = Mode::Browse;
                self.at = 0;
                self.scroll = 0;
                self.project();
                None
            }
            Mode::Write(action, edit) if !edit.as_str().trim().is_empty() => {
                request(self.selected()?, *action, Some(edit.as_str().to_owned()))
            }
            _ => None,
        }
    }

    fn browse(&mut self, key: &KeyEvent) -> Option<Intent> {
        if !key.mods.is_empty() {
            return None;
        }
        match key.key {
            Key::J | Key::ArrowDown => {
                self.at = (self.at + 1).min(self.visible.len().saturating_sub(1));
            }
            Key::K | Key::ArrowUp => self.at = self.at.saturating_sub(1),
            Key::Tab => {
                self.tab = (self.tab + 1) % TABS.len();
                self.at = 0;
                self.project();
            }
            Key::Slash => self.mode = Mode::Filter(LineEdit::default()),
            Key::PageDown => {
                self.scroll = self.scroll.saturating_add(3);
                return None;
            }
            Key::PageUp => {
                self.scroll = self.scroll.saturating_sub(3);
                return None;
            }
            _ if key.action == KeyAction::Press => return self.command(key.key),
            _ => return None,
        }
        if matches!(self.mode, Mode::Detail) {
            self.mode = Mode::Browse;
        }
        self.scroll = 0;
        None
    }

    fn command(&mut self, key: Key) -> Option<Intent> {
        match key {
            Key::Q => Some(Intent::Quit),
            Key::Z => self.undo_request(),
            Key::P => self.selected().map(|_| Intent::Drill),
            Key::A => {
                let row = self.selected()?;
                request(row, primary(row)?.0, None)
            }
            Key::D => request(self.selected()?, Action::Defer, None),
            Key::R => request(self.selected()?, Action::Resolve, None),
            Key::N => request(self.selected()?, Action::Deny, None),
            Key::Space => self.write(Action::Steer),
            Key::Enter => self.open(),
            _ => None,
        }
    }

    fn undo_request(&self) -> Option<Intent> {
        let row = self
            .selected()
            .filter(|d| allows(d, Action::Undo))
            .or_else(|| self.undo_target())?;
        request(row, Action::Undo, None)
    }

    fn undo_target(&self) -> Option<&Decision> {
        let (id, rev) = self.undo.as_ref()?;
        self.items
            .iter()
            .find(|d| &d.id == id && d.revision == *rev && allows(d, Action::Undo))
    }

    fn write(&mut self, action: Action) -> Option<Intent> {
        if allows(self.selected()?, action) {
            self.mode = Mode::Write(action, LineEdit::default());
        }
        None
    }

    fn open(&mut self) -> Option<Intent> {
        let row = self.selected()?;
        if allows(row, Action::Choose) {
            self.mode = Mode::Choose(0);
            self.scroll = 0;
            return None;
        }
        if allows(row, Action::Answer) {
            return self.write(Action::Answer);
        }
        if row.id.starts_with("live:") && row.provenance.pane.is_some() {
            return Some(Intent::Drill);
        }
        self.mode = Mode::Detail;
        self.scroll = 0;
        None
    }

    fn choice(&mut self, key: Key) -> Option<Intent> {
        let Mode::Choose(at) = self.mode else {
            return None;
        };
        let row = self.selected()?;
        let Payload::Choice { choices } = &row.payload else {
            return None;
        };
        self.mode = Mode::Choose(match key {
            Key::J | Key::ArrowDown => (at + 1).min(choices.len().saturating_sub(1)),
            Key::K | Key::ArrowUp => at.saturating_sub(1),
            Key::Enter => return request(row, Action::Choose, Some(choices.get(at)?.clone())),
            _ => return None,
        });
        None
    }
}
