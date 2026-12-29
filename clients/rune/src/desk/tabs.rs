//! Tabs: the session arrangement's groups, shared with the terminal UI.
//!
//! The active tab is simply the group holding the focused terminal, so a
//! jump from the sidebar or the inbox lands on the right tab by itself. The
//! wire carries no active group; which pane a tab returns to stays here.

use std::collections::HashMap;

use phux_client_core::layout::{ArrangementDoc, leaves};
use phux_client_runtime::Client;
use phux_client_runtime::control::SpawnRequest;
use phux_protocol::ids::{OperationId, ResourceId, SessionKey};
use rune::TextEdit;

use super::layout::Held;
use super::{Desk, NoticeKind, Pending};
use crate::palette::pane_label;

mod bulk;
mod close;
mod create;
mod hold;
pub(crate) use hold::UNDO_CLOSE_SECS;
mod rename;
pub(crate) use rename::RENAME_TAB_HINT;
mod reopen;
pub(crate) use reopen::UNDO;
#[cfg(test)]
pub(crate) use reopen::{GRACE, TAB_CLOSED};
mod scripted;
mod strip;
mod zoom;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: [u8; 16],
    pub name: String,
    /// The panes it shows, one per split position, in layout order.
    pub resources: Vec<ResourceId>,
    /// The panes stacked behind those. They are the tab's too:
    /// [`Self::members`] is what closing or moving it takes.
    pub stacked: Vec<ResourceId>,
    pub active: bool,
    /// Locked against close (`ARRANGEMENT_LOCK`) until unlocked.
    pub locked: bool,
}

impl Tab {
    /// Every pane in the tab, the shown ones first.
    pub fn members(&self) -> impl Iterator<Item = &ResourceId> {
        self.resources.iter().chain(&self.stacked)
    }

    /// Whether `id` is in the tab, shown or stacked.
    pub fn holds(&self, id: &ResourceId) -> bool {
        self.members().any(|held| held == id)
    }

    /// The name a person gave the tab, trimmed; `None` for the server's
    /// default names, which are just numbers.
    pub fn given_name(&self) -> Option<&str> {
        let name = self.name.trim();
        (!name.is_empty() && name.parse::<u32>().is_err()).then_some(name)
    }
}

/// Why a close of a locked tab did nothing.
const LOCKED: &str = "This tab is locked. Unlock it to close it.";

/// What the rename sheet is renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renaming {
    Session(SessionKey),
    Tab([u8; 16]),
}

#[derive(Default, Debug)]
pub struct Tabs {
    /// Alternate views remembered alongside tab focus, never stored in arrangements.
    pub(super) presentations: HashMap<ResourceId, (ResourceId, String)>,
    pub list: Vec<Tab>,
    /// Every session's tabs, by session id, for the sidebar's one list of
    /// work; the selected session's are `list`. A session whose arrangement
    /// the replica does not hold yet has none.
    pub by_session: HashMap<u32, Vec<Tab>>,
    /// The pane each tab last had the keyboard in.
    focus: HashMap<[u8; 16], ResourceId>,
    /// What the keyboard left, newest last: `last-pane`, and where a close
    /// goes back to.
    pub recent: Vec<ResourceId>,
    /// The zoomed panes of tabs not shown, one per tab (`Desk::carry_zoom`).
    pub(super) zoom_kept: Vec<ResourceId>,
    /// Server incarnation scoping `zoomed` and `zoom_kept`.
    pub(super) zoom_server: Option<Vec<u8>>,
    /// The tab the keyboard left last (`last-tab`).
    pub left_tab: Option<[u8; 16]>,
    /// The tab the stage drew when news last arrived: news that draws
    /// another lands whole (`Desk::animate_arrivals`).
    pub(super) drawn: Option<[u8; 16]>,
    pub renaming: Option<Renaming>,
    pub rename_field: TextEdit,
    /// The name the rename sheet opened with: an edit away from it is not
    /// swiped away by accident.
    pub rename_from: String,
    /// The title bar's room for the strip, in points, once it is laid out:
    /// what each tab's share is cut from.
    pub room: f32,
    strip: strip::Strip,
    /// Closed tabs whose terminals still run, newest last (Cmd+Shift+T).
    closed: Vec<reopen::Closed>,
    /// The reopen the server has yet to answer.
    reopening: Option<u32>,
}

/// The group holding `shown`, which the rest of the window treats as active.
pub(super) fn focus_group(doc: &mut ArrangementDoc, shown: Option<&ResourceId>) {
    let Some(shown) = shown else { return };
    if let Some(at) = doc.group_of(shown) {
        doc.active = at;
    }
}

/// The groups with a live terminal, in display order.
pub(super) fn list(doc: &ArrangementDoc, listed: &[ResourceId]) -> Vec<Tab> {
    doc.groups
        .iter()
        .enumerate()
        .filter_map(|(at, group)| {
            let resources: Vec<ResourceId> = group
                .state
                .tree
                .iter()
                .flat_map(leaves)
                .filter(|id| listed.contains(id))
                .collect();
            let stacked = (doc.panes_in(at).into_iter())
                .filter(|id| listed.contains(id) && !resources.contains(id))
                .collect();
            (!resources.is_empty()).then(|| Tab {
                id: group.id,
                name: group.name.clone(),
                resources,
                stacked,
                active: at == doc.active,
                locked: group.locked,
            })
        })
        .collect()
}

impl Desk {
    pub(super) fn sync_tabs(&mut self, client: &Client, listed: &[ResourceId]) {
        let shown = self.has_tab_strip();
        let active = self.connection.tabs.list.iter().find(|tab| tab.active);
        let before = active.map(|tab| tab.id);
        self.connection.tabs.list = self
            .arrangement(client)
            .map_or_else(Vec::new, |(_, doc)| list(&doc, listed));
        self.mark_active_tab(before);
        let connection = &mut self.connection;
        (connection.reorder).hold_tab_order(&mut connection.tabs.list);
        self.note_tab_strip(shown);
        self.refresh_tab_drop_rects();
        self.sync_session_tabs(client, listed);
        let shown = self.shown_layout_owner().cloned();
        if let (Some(tab), Some(shown)) =
            (self.connection.tabs.list.iter().find(|t| t.active), shown)
        {
            self.connection.tabs.focus.insert(tab.id, shown);
        }
    }

    /// No tab is active while the pane on screen is in none: a command on "the
    /// tab" must not take the first one for it. A new pane whose layout write
    /// is on its way keeps the tab it came from marked, `before`.
    fn mark_active_tab(&mut self, before: Option<[u8; 16]>) {
        let Some(shown) = self.shown_resource() else {
            return;
        };
        // A conversation is in its terminal's tab, on the phone too.
        let shown = self.companion(shown).map_or(shown, |(parent, _)| parent);
        let mut tabs = self.connection.tabs.list.iter();
        let active = tabs.find(|tab| tab.holds(shown)).map(|tab| tab.id);
        let active = active.or_else(|| before.filter(|_| self.awaits_placement(shown)));
        for tab in &mut self.connection.tabs.list {
            tab.active = Some(tab.id) == active;
        }
    }

    /// Every other session's tabs, fetching each arrangement once.
    fn sync_session_tabs(&mut self, client: &Client, listed: &[ResourceId]) {
        let selected = client.selected_session();
        let sessions: Vec<_> = (self.connection.topology.iter())
            .flat_map(|t| &t.sessions)
            .map(|s| (s.id, s.key, s.arrangement))
            .collect();
        let mut by_session = HashMap::with_capacity(sessions.len());
        for (id, key, held) in sessions {
            if Some(id) == selected {
                by_session.insert(id, self.connection.tabs.list.clone());
                continue;
            }
            let doc = key.and_then(|key| client.organization().arrangement_document(&key));
            if let Some((_, _, doc, _)) = doc {
                by_session.insert(id, list(&doc, listed));
            } else if let Some(arrangement) = held
                && !self.connection.fetched.contains(&arrangement)
                // Asked again next time when the link was not ready.
                && client.with_control(|c| c.fetch_arrangement(arrangement)).is_some()
            {
                self.connection.fetched.insert(arrangement);
            }
        }
        self.connection.tabs.by_session = by_session;
    }

    /// The pane `tab` last had the keyboard in, while it still holds it.
    pub fn tab_focus(&self, tab: &Tab) -> Option<&ResourceId> {
        (self.connection.tabs.focus.get(&tab.id)).filter(|id| tab.resources.contains(id))
    }

    /// A tab's label: its given name, else what its terminal is called
    /// (server default names are just numbers).
    pub fn tab_label(&self, tab: &Tab) -> String {
        tab.given_name()
            .map_or_else(|| self.automatic_tab_label(tab), str::to_owned)
    }

    /// What `tab` is called without a given name: what its pane is called.
    pub fn automatic_tab_label(&self, tab: &Tab) -> String {
        let terminal = self
            .connection
            .tabs
            .focus
            .get(&tab.id)
            .filter(|id| tab.resources.contains(id))
            .or_else(|| tab.resources.first());
        terminal
            .and_then(|id| self.connection.topology.as_ref()?.pane(id))
            .map_or_else(
                || {
                    terminal
                        .and_then(|id| self.connection.resources.entries.get(id))
                        .and_then(|doc| doc.record.name.clone())
                        .unwrap_or_else(|| tab.name.clone())
                },
                pane_label,
            )
    }

    /// The strip and tab finder both return to the remembered split and
    /// its current presentation, not necessarily the first terminal.
    pub(crate) fn tab_destination(&self, tab: &Tab) -> Option<ResourceId> {
        self.tab_focus(tab)
            .or_else(|| tab.resources.first())
            .map(|id| self.tab_presentation(id).clone())
    }

    pub fn select_tab(&mut self, index: usize) {
        let Some(tab) = self.connection.tabs.list.get(index) else {
            return;
        };
        let target = self.tab_destination(tab);
        let session = self.selected_session_name();
        // The tab left keeps its zoom, and this one shows with its own
        // (`Desk::carry_zoom`).
        if let (Some(target), Some(session)) = (target, session) {
            self.show(&target, &session);
        }
    }

    /// The tab holding the pane on screen, as soon as a switch picks it,
    /// before the session's arrangement says so.
    pub(crate) fn shown_tab(&self) -> Option<[u8; 16]> {
        let shown = self.shown_layout_owner()?;
        let list = &self.connection.tabs.list;
        list.iter().find(|t| t.holds(shown)).map(|t| t.id)
    }

    /// Land this poll's commit in its frame when the stage now draws
    /// another tab than it did at the last: a new tab, or the panes of a
    /// tab a key or another client switched to, show whole.
    pub(crate) fn land_drawn_tab(&mut self, tx: &mut rune::Tx) {
        let drawn = self.drawn_tab();
        let before = std::mem::replace(&mut self.connection.tabs.drawn, drawn);
        if before != drawn && self.phone.is_none() {
            tx.instant();
        }
    }

    /// Land this commit in its frame when it put another tab on screen
    /// than `before`: a switch, a new tab or another session's tab shows
    /// whole, its panes, rims, pill and sidebar row already in place, while
    /// a split or a close within the tab keeps its short motion
    /// (`ui::motion::stage`). A phone pages between tabs on its own
    /// springs instead.
    pub(crate) fn land_tab_change(&self, before: Option<[u8; 16]>, tx: &mut rune::Tx) {
        if self.phone.is_none() && self.shown_tab() != before {
            tx.instant();
        }
    }

    pub(super) fn write_tab(&mut self, client: &Client, new: &ResourceId) -> Option<OperationId> {
        self.arrangement(client).and_then(|(base, mut doc)| {
            doc.add_unnamed_group(new.clone());
            self.submit_arrangement(client, base, &doc).ok()
        })
    }

    /// Send `doc`, or say `failure`. True when it was sent.
    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    pub(super) fn write_arrangement(
        &mut self,
        client: &Client,
        base: Held,
        doc: &ArrangementDoc,
        failure: &str,
    ) -> bool {
        let Err(error) = self.submit_arrangement(client, base, doc) else {
            return true;
        };
        eprintln!("{failure}: {error}");
        self.say(NoticeKind::Error, format!("{failure}. Try again."));
        false
    }

    /// Send `doc`, made from what `base` names, remembering the operation to
    /// hear how it went.
    pub(super) fn submit_arrangement(
        &mut self,
        client: &Client,
        base: Held,
        doc: &ArrangementDoc,
    ) -> Result<OperationId, String> {
        let operation = client
            .with_control(|c| c.replace_arrangement(base.session, base.revision, doc))
            .map_err(|error| error.to_string())?;
        self.connection.layout_ops.insert(operation);
        Ok(operation)
    }

    /// Close every terminal of a tab. With the setting on, asks first unless
    /// each one is vouched idle.
    pub fn close_tab(&mut self, index: usize) {
        let Some(tab) = self.connection.tabs.list.get(index).cloned() else {
            return;
        };
        if let Some(asked) = self.close_tab_unless_busy(&tab) {
            // The question is about the tab on screen.
            self.select_tab(index);
            self.pending = Some(Pending::CloseTab(asked));
        }
    }

    /// Close `tab` unless it is locked or busy: the terminals to ask about
    /// when one is busy.
    fn close_tab_unless_busy(&mut self, tab: &Tab) -> Option<Vec<ResourceId>> {
        if tab.locked {
            self.say(NoticeKind::Info, LOCKED);
            return None;
        }
        let (documents, terminals): (Vec<_>, Vec<_>) =
            (tab.members().cloned()).partition(|id| self.is_document(id));
        if !documents.is_empty() {
            self.hide_documents(&documents);
        }
        if terminals.iter().any(|id| self.asks_to_close(id)) {
            return Some(terminals);
        }
        if !terminals.is_empty() {
            self.retire_terminals(terminals);
        }
        None
    }

    /// Whether closing `terminal` asks first: never for an idle prompt with
    /// nothing unseen; with "Confirm before closing" on, always. Never
    /// chosen, an agent, a program or unseen output asks.
    pub(super) fn asks_to_close(&self, terminal: &ResourceId) -> bool {
        let unseen = self.activities.unseen(terminal);
        if self.vouched_idle(terminal) && !unseen {
            return false;
        }
        if self.settings.confirm_close {
            return true;
        }
        let chosen =
            self.file.confirm_close.is_some() || self.prefs.get::<bool>("confirm_close").is_some();
        let agents = self
            .connection
            .topology
            .iter()
            .flat_map(|t| &t.agent_sessions);
        !chosen
            && (unseen
                || self.runs_program(terminal)
                || agents
                    .into_iter()
                    .any(|a| a.parent.as_ref() == Some(terminal)))
    }

    /// Whether a program other than the shell has the terminal: shell
    /// integration says a command runs, or the server's occupant record
    /// names something that is not a shell.
    fn runs_program(&self, terminal: &ResourceId) -> bool {
        let command = (self.connection.client.as_ref())
            .and_then(|c| c.with_control(|control| control.command_state(terminal)));
        if let Some(running) = command {
            return running;
        }
        (self.connection.topology.as_ref())
            .and_then(|t| t.pane(terminal)?.foreground.as_deref())
            .is_some_and(|program| !phux_client_core::pane_label::is_shell(program))
    }

    /// Close the focused terminal: at once at a prompt shell integration
    /// vouches for, after asking otherwise. Closing is not undoable, so
    /// "unknown" asks too.
    pub fn close_terminal(&mut self) {
        // A popup is closed before anything under it.
        if self.connection.popup.command().is_some() {
            return self.dismiss_popup();
        }
        let Some(terminal) = self.shown_resource().cloned() else {
            return;
        };
        self.close_resource(terminal);
    }

    /// Close `terminal`, shown or not, by the same rules as the focused one:
    /// a document hides, the last terminal of a locked tab stays, and a busy
    /// terminal asks first (`Pending::Close`).
    pub fn close_resource(&mut self, terminal: ResourceId) {
        // A conversation projected into a terminal slot has no leaf of its
        // own to remove. Restore that slot without closing its process.
        if let Some((parent, _)) = self.companion(&terminal)
            && self.tab_presentation(parent) == &terminal
            && let Some(session) = self.session_of_terminal(parent)
        {
            return self.show(&parent.clone(), &session);
        }
        if self.is_document(&terminal) {
            return self.hide_documents(&[terminal]);
        }
        let last_of_locked = |tab: &Tab| tab.locked && tab.members().eq([&terminal]);
        let tabs = &self.connection.tabs;
        if tabs
            .list
            .iter()
            .chain(tabs.by_session.values().flatten())
            .any(last_of_locked)
        {
            return self.say(NoticeKind::Info, LOCKED);
        }
        if self.asks_to_close(&terminal) {
            self.pending = Some(Pending::Close(terminal));
        } else {
            self.close_now(&terminal);
        }
    }

    /// Whether shell integration vouches this terminal is at a prompt.
    pub(crate) fn vouched_idle(&self, terminal: &ResourceId) -> bool {
        let Some(client) = &self.connection.client else {
            return false;
        };
        client
            .with_control(|control| control.command_state(terminal))
            .map_or_else(
                || {
                    client.engine().is_some_and(|engine| {
                        engine.replica_prompt(terminal)
                            == phux_client_runtime::engine::ReplicaPrompt::AtPrompt
                    })
                },
                |running| !running,
            )
    }

    pub(super) fn close_now(&mut self, terminal: &ResourceId) {
        if self.connection.popup.terminal() == Some(terminal) {
            if let Some(client) = self.connection.client.clone() {
                self.close_popup(&client, true);
            } else {
                self.report_close_submission(None);
            }
            return;
        }
        if self.is_document(terminal) {
            return self.hide_documents(std::slice::from_ref(terminal));
        }
        self.retire_terminals(vec![terminal.clone()]);
    }

    /// Lock the active tab, or unlock it if it is locked.
    pub fn toggle_tab_lock(&mut self) {
        if let Some(tab) = self.connection.tabs.list.iter().find(|t| t.active) {
            self.toggle_lock_of(tab.id);
        }
    }

    pub fn close_session(&mut self) {
        if let Some(key) = self.selected_key() {
            self.close_session_key(key);
        }
    }

    /// Ask before ending this local session, without selecting it. Resolve
    /// its name now: a memoized sidebar control may predate a rename or close.
    /// A stale key must never fall back to a reused name or live handle.
    pub fn close_session_key(&mut self, key: SessionKey) {
        if self.connection.client.is_none() {
            return;
        }
        if let Some(session) = self
            .connection
            .topology
            .as_ref()
            .and_then(|t| t.session_keyed(&key))
        {
            self.pending = Some(Pending::CloseSession(key, session.name.clone()));
        }
    }
}

#[cfg(test)]
mod close_tests;

#[cfg(test)]
mod tests;
