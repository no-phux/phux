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
use rune::{Key, KeyEvent, TextEdit, Tx};

use super::{Desk, NoticeKind, Pending};
use crate::palette::pane_label;

mod close;
mod reopen;
#[cfg(test)]
pub(crate) use reopen::{GRACE, TAB_CLOSED};
mod scripted;
mod strip;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub id: [u8; 16],
    pub name: String,
    pub resources: Vec<ResourceId>,
    pub active: bool,
    /// Locked against close (`ARRANGEMENT_LOCK`) until unlocked.
    pub locked: bool,
}

impl Tab {
    /// The name a person gave the tab, trimmed; `None` for the server's
    /// default names, which are just numbers.
    pub fn given_name(&self) -> Option<&str> {
        let name = self.name.trim();
        (!name.is_empty() && name.parse::<u32>().is_err()).then_some(name)
    }
}

/// Why a close of a locked tab did nothing.
const LOCKED: &str = "This tab is locked. Unlock it to close it.";

/// What the rename sheet says under a tab's name.
pub(crate) const RENAME_TAB_HINT: &str = "Leave the name empty to restore the default.";

/// What the rename sheet is renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renaming {
    Session(SessionKey),
    Tab([u8; 16]),
}

#[derive(Default, Debug)]
pub struct Tabs {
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
    /// The tab the keyboard left last (`last-tab`).
    pub left_tab: Option<[u8; 16]>,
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
}

/// The group holding `shown`, which the rest of the window treats as active.
pub(super) fn focus_group(doc: &mut ArrangementDoc, shown: Option<&ResourceId>) {
    let Some(shown) = shown else { return };
    let holds = |tree: &phux_client_core::layout::LayoutNode| leaves(tree).contains(shown);
    if let Some(at) = doc
        .groups
        .iter()
        .position(|g| g.state.tree.as_ref().is_some_and(holds))
    {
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
            (!resources.is_empty()).then(|| Tab {
                id: group.id,
                name: group.name.clone(),
                resources,
                active: at == doc.active,
                locked: group.locked,
            })
        })
        .collect()
}

impl Desk {
    pub(super) fn sync_tabs(&mut self, client: &Client, listed: &[ResourceId]) {
        let shown = self.connection.tabs.list.len() > 1;
        self.connection.tabs.list = self
            .arrangement(client)
            .map_or_else(Vec::new, |(_, doc)| list(&doc, listed));
        self.note_tab_strip(shown);
        self.refresh_tab_drop_rects();
        self.sync_session_tabs(client, listed);
        let shown = self.shown_resource().cloned();
        if let (Some(tab), Some(shown)) =
            (self.connection.tabs.list.iter().find(|t| t.active), shown)
        {
            self.connection.tabs.focus.insert(tab.id, shown);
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
        if let Some(name) = tab.given_name() {
            return name.to_owned();
        }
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

    pub fn select_tab(&mut self, index: usize) {
        let Some(tab) = self.connection.tabs.list.get(index) else {
            return;
        };
        let remembered = self.connection.tabs.focus.get(&tab.id);
        let target = remembered
            .filter(|id| tab.resources.contains(id))
            .or_else(|| tab.resources.first())
            .cloned();
        let session = self.selected_session_name();
        if let (Some(target), Some(session)) = (target, session) {
            self.connection.zoomed = None;
            self.show(&target, &session);
        }
    }

    /// A new terminal in a new tab of the selected session; with nothing on
    /// screen to arrange beside, a plain terminal.
    pub fn new_tab(&mut self) {
        let cwd = self
            .shown_resource()
            .filter(|id| id.is_local())
            .and_then(|_| self.focused_cwd());
        self.new_tab_at(cwd, None);
    }

    /// A new tab in `cwd` running `command` (`None`: the shell), as
    /// `new_tab`.
    fn new_tab_at(&mut self, cwd: Option<String>, command: Option<Vec<String>>) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        if self.connection.shown.is_none() {
            return self.new_terminal_running(cwd, command);
        }
        let Some(request) = self.spawn_request(
            &client,
            SpawnRequest {
                command,
                cwd,
                env: None,
                session_id: client.selected_session(),
                initial_size: self.tab_spawn_size(),
            },
        ) else {
            return;
        };
        self.connection
            .pending_splits
            .insert(request, (self.placement_session(&client), None));
        self.connection.zoomed = None;
    }

    /// A tab in a local folder: Finder's service (`services.rs`), a folder
    /// opened with the app, or a `phux://folder/` link (`reveal.rs`).
    pub fn terminal_at_folder(&mut self, folder: &std::path::Path) {
        if self.machines.current.is_some() {
            return self.say(
                NoticeKind::Error,
                "That folder is on this Mac, and this window shows another machine.",
            );
        }
        self.new_tab_at(Some(folder.display().to_string()), None);
    }

    pub(super) fn write_tab(&mut self, client: &Client, new: &ResourceId) -> Option<OperationId> {
        self.arrangement(client).and_then(|(session, mut doc)| {
            doc.add_group(doc.default_group_name(), new.clone());
            self.submit_arrangement(client, session, &doc).ok()
        })
    }

    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    pub(super) fn write_arrangement(
        &mut self,
        client: &Client,
        session: SessionKey,
        doc: &ArrangementDoc,
        failure: &str,
    ) {
        if let Err(error) = self.submit_arrangement(client, session, doc) {
            eprintln!("{failure}: {error}");
            self.say(NoticeKind::Error, format!("{failure}. Try again."));
        }
    }

    /// Send `doc`, remembering the operation to hear how it went.
    pub(super) fn submit_arrangement(
        &mut self,
        client: &Client,
        session: SessionKey,
        doc: &ArrangementDoc,
    ) -> Result<OperationId, String> {
        let operation = client
            .with_control(|c| c.replace_arrangement(session, doc))
            .map_err(|error| error.to_string())?;
        self.connection.layout_ops.insert(operation);
        Ok(operation)
    }

    /// Close every terminal of a tab. With the setting on, asks first unless
    /// each one is vouched idle.
    pub fn close_tab(&mut self, index: usize) {
        let Some(tab) = self.connection.tabs.list.get(index) else {
            return;
        };
        if tab.locked {
            return self.say(NoticeKind::Info, LOCKED);
        }
        let terminals = tab.resources.clone();
        let (documents, terminals): (Vec<_>, Vec<_>) =
            terminals.into_iter().partition(|id| self.is_document(id));
        if !documents.is_empty() {
            self.hide_documents(&documents);
        }
        if terminals.is_empty() {
            return;
        }
        if terminals.iter().any(|id| self.asks_to_close(id)) {
            // The question is about the tab on screen.
            self.select_tab(index);
            self.pending = Some(Pending::CloseTab(terminals));
        } else {
            self.retire_terminals(terminals);
        }
    }

    /// Whether closing `terminal` asks first. An idle prompt never asks.
    /// With "Confirm before closing" on, anything else does. With it never
    /// chosen, a terminal an agent or another program runs in still does,
    /// so a stray Cmd+W or tap cannot end a server; turning the setting off
    /// by hand stops that too.
    pub(super) fn asks_to_close(&self, terminal: &ResourceId) -> bool {
        if self.vouched_idle(terminal) {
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
            && (self.runs_program(terminal)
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
        if self.is_document(&terminal) {
            return self.hide_documents(&[terminal]);
        }
        let last_of_locked = |tab: &Tab| tab.locked && tab.resources == [terminal.clone()];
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
    pub(super) fn vouched_idle(&self, terminal: &ResourceId) -> bool {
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
        let Some(tab) = self.connection.tabs.list.iter().find(|t| t.active) else {
            return;
        };
        let (group, locked) = (tab.id, !tab.locked);
        let session = self.selected_key();
        let (Some(client), Some(session)) = (&self.connection.client, session) else {
            return;
        };
        if let Err(error) = client.with_control(|c| c.lock_group(session, group, locked)) {
            self.say(NoticeKind::Error, format!("Tab unchanged: {error}"));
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

    pub fn rename_session(&mut self, key: SessionKey, name: &str) {
        self.open_rename(Renaming::Session(key), name.to_owned());
    }

    pub fn rename_selected_session(&mut self) {
        let session = self.connection.client.as_ref().and_then(|client| {
            let session = self.selected_entry(client)?;
            Some((session.key?, session.name.clone()))
        });
        if let Some((key, name)) = session {
            self.rename_session(key, &name);
        }
    }

    pub fn rename_tab(&mut self, index: usize) {
        if let Some(tab) = self.connection.tabs.list.get(index) {
            let (id, label) = (tab.id, self.tab_label(tab));
            self.open_rename(Renaming::Tab(id), label);
        }
    }

    pub fn rename_active_tab(&mut self) {
        if let Some(at) = self.connection.tabs.list.iter().position(|t| t.active) {
            self.rename_tab(at);
        }
    }

    fn open_rename(&mut self, target: Renaming, current: String) {
        self.retire_phone_dismissal();
        self.connection.tabs.renaming = Some(target);
        let end = current.len();
        self.connection.tabs.rename_from.clone_from(&current);
        self.connection.tabs.rename_field = TextEdit::new(current);
        self.connection.tabs.rename_field.set_selection(0, end);
        self.connection.tabs.rename_field.focused = true;
    }

    pub fn cancel_rename(&mut self) {
        if self.connection.tabs.renaming.is_some() {
            self.retire_phone_dismissal();
        }
        self.connection.tabs.renaming = None;
        self.connection.tabs.rename_field.focused = false;
    }

    pub fn rename_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if event.key != Key::Escape {
            return false;
        }
        self.cancel_rename();
        tx.blur();
        true
    }

    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    pub fn submit_rename(&mut self, tx: &mut Tx) {
        let name = self.connection.tabs.rename_field.text.trim().to_owned();
        let target = self.connection.tabs.renaming.clone();
        self.cancel_rename();
        tx.blur();
        let (Some(target), Some(client)) = (target, self.connection.client.clone()) else {
            return;
        };
        match target {
            // A session needs a name; an empty one changes nothing.
            Renaming::Session(_) if name.is_empty() => {}
            Renaming::Session(key) => {
                if let Err(error) = client.with_control(|c| c.rename_session(key, &name)) {
                    eprintln!("Rename failed: {error}");
                    self.say(NoticeKind::Error, "Rename failed. Try again.");
                }
            }
            Renaming::Tab(id) => {
                self.name_lone_terminal(&client, id, &name);
                if let Some((session, mut doc)) = self.arrangement(&client) {
                    // An empty name goes out as none: the default again.
                    if let Some(group) = doc.groups.iter_mut().find(|g| g.id == id) {
                        group.name = name;
                    }
                    self.write_arrangement(&client, session, &doc, "Rename failed");
                }
            }
        }
    }
}

impl Desk {
    /// A tab of one terminal is that terminal wherever panes are listed
    /// (the phone's header, Sessions, the palette, other clients), so it
    /// takes the tab's name too; an empty one gives it back its own.
    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log; the tab's own name still lands"
    )]
    fn name_lone_terminal(&self, client: &Client, tab: [u8; 16], name: &str) {
        let Some(tab) = self.connection.tabs.list.iter().find(|t| t.id == tab) else {
            return;
        };
        let terminals: Vec<_> = (tab.resources.iter())
            .filter(|id| !self.is_document(id))
            .collect();
        let [terminal] = terminals[..] else { return };
        let key = (self.connection.topology.as_ref())
            .and_then(|t| t.pane(terminal))
            .and_then(|pane| pane.key);
        let Some(resource) = key else { return };
        let rename = phux_protocol::wire::frame::Command::ResourceRename {
            operation: phux_client_runtime::control::mint_operation(),
            resource,
            name: (!name.is_empty()).then(|| name.to_owned()),
        };
        if let Err(error) = client.with_control(|c| c.submit_organization(rename)) {
            eprintln!("Pane rename failed: {error}");
        }
    }
}

#[cfg(test)]
mod close_tests;

#[cfg(test)]
mod tests;
