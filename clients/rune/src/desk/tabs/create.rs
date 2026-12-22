use super::{Desk, NoticeKind, SpawnRequest};

impl Desk {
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
    pub(super) fn new_tab_at(&mut self, cwd: Option<String>, command: Option<Vec<String>>) {
        if self.connection.client.is_none() {
            return;
        }
        if self.connection.shown.is_none() {
            return self.new_terminal_running(cwd, command);
        }
        self.new_tab_with(SpawnRequest {
            command,
            cwd,
            ..SpawnRequest::default()
        });
    }

    /// A new tab of the selected session running `spawn` (its command, cwd
    /// and env), placed when the server answers.
    pub(in crate::desk) fn new_tab_with(&mut self, spawn: SpawnRequest) {
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let Some(request) = self.spawn_request(
            &client,
            SpawnRequest {
                session_id: client.selected_session(),
                initial_size: self.tab_spawn_size(),
                ..spawn
            },
        ) else {
            return;
        };
        self.close_find();
        self.connection
            .pending_splits
            .insert(request, (self.placement_session(&client), None));
    }

    /// A tab in a local folder: Finder's service (`services.rs`), a folder
    /// opened with the app, or a `phux://folder/` link (`reveal.rs`).
    pub fn terminal_at_folder(&mut self, folder: &std::path::Path) {
        if self.machines.current.is_some() {
            return self.say(
                NoticeKind::Error,
                "That folder is on this Mac, and this window shows another host.",
            );
        }
        self.new_tab_at(Some(folder.display().to_string()), None);
    }
}
