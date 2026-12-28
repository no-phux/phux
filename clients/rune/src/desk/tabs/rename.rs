//! The rename sheet: a session's or a tab's new name. A tab's field opens
//! on its given name, so an automatic one shows as the field's placeholder,
//! and an empty name gives the tab its automatic name back. A tab of one
//! pane names that pane too.

use phux_client_runtime::Client;
use phux_protocol::ids::SessionKey;
use rune::{Key, KeyEvent, TextEdit, Tx};

use crate::desk::{Desk, NoticeKind};

/// What the rename sheet is renaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renaming {
    Session(SessionKey),
    Tab([u8; 16]),
    /// Something of this computer over protocol 2, in this session.
    #[cfg(feature = "line2")]
    OnServer(
        phux_protocol::v2::HostKey,
        phux_core::SessionKey,
        phux_core::block::CloseTarget,
    ),
}

/// What the rename sheet says under a tab's name.
pub(crate) const RENAME_TAB_HINT: &str = "Leave the name empty to restore the default.";

impl Desk {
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
            let given = tab.given_name().unwrap_or_default().to_owned();
            self.open_rename(Renaming::Tab(tab.id), given);
        }
    }

    pub fn rename_active_tab(&mut self) {
        if let Some(at) = self.connection.tabs.list.iter().position(|t| t.active) {
            self.rename_tab(at);
        }
    }

    /// The name the tab being renamed has without one of its own: the rename
    /// field's placeholder. `None` while renaming a session, which always
    /// has a name.
    pub fn rename_automatic(&self) -> Option<String> {
        #[cfg(feature = "line2")]
        if let Some(Renaming::OnServer(_, session, thing)) = &self.connection.tabs.renaming {
            let is_named = !self.connection.tabs.rename_from.is_empty();
            let name = (!is_named).then(|| self.server()?.name_of(*session, *thing));
            return name.flatten();
        }
        let Some(Renaming::Tab(id)) = &self.connection.tabs.renaming else {
            return None;
        };
        let tabs = &self.connection.tabs;
        (tabs.list.iter())
            .find(|tab| tab.id == *id)
            .map(|tab| self.automatic_tab_label(tab))
    }

    pub(in crate::desk) fn open_rename(&mut self, target: Renaming, current: String) {
        self.retire_phone_dismissal();
        self.connection.tabs.renaming = Some(target);
        let end = current.len();
        self.connection.tabs.rename_from.clone_from(&current);
        self.connection.tabs.rename_field = TextEdit::new(current);
        // Typing replaces the name, as a Finder rename does.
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

    /// Save the field. An empty name gives a tab its automatic name back; a
    /// session always needs a name, so an empty one changes nothing.
    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    pub fn submit_rename(&mut self, tx: &mut Tx) {
        let name = self.connection.tabs.rename_field.text.trim().to_owned();
        let target = self.connection.tabs.renaming.clone();
        let from = self.connection.tabs.rename_from.trim().to_owned();
        self.cancel_rename();
        tx.blur();
        #[cfg(feature = "line2")]
        if let Some(Renaming::OnServer(host, _, thing)) = target {
            if name != from {
                self.renamed_on_server(host, thing, &name);
            }
            return;
        }
        let (Some(target), Some(client)) = (target, self.connection.client.clone()) else {
            return;
        };
        match target {
            #[cfg(feature = "line2")]
            Renaming::OnServer(..) => {}
            Renaming::Session(_) if name.is_empty() => {}
            Renaming::Session(key) => {
                if let Err(error) = client.with_control(|c| c.rename_session(key, &name)) {
                    eprintln!("Rename failed: {error}");
                    self.say(NoticeKind::Error, "Rename failed. Try again.");
                }
            }
            // Saved unedited, as Esc: nothing to change. A pane's own name
            // is cleared only by emptying a name its tab gave it.
            Renaming::Tab(_) if name == from => {}
            Renaming::Tab(id) => {
                if !name.is_empty() || !from.is_empty() {
                    self.name_lone_terminal(&client, id, &name);
                }
                if let Some((base, mut doc)) = self.arrangement(&client) {
                    if let Some(group) = doc.groups.iter_mut().find(|g| g.id == id) {
                        group.rename(name);
                    }
                    self.write_arrangement(&client, base, &doc, "Rename failed");
                }
            }
        }
    }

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
        let terminals: Vec<_> = (tab.members()).filter(|id| !self.is_document(id)).collect();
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
