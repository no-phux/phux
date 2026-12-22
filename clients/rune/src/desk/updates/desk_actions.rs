//! The desk's update actions: pumping the updater and acting on its card.

use super::*;

impl Desk {
    /// Drain finished work. True when the window should repaint.
    pub(in crate::desk) fn pump_updates(&mut self, tx: &mut Tx) -> bool {
        let mut changed = self.note_other_servers();
        while let Ok(done) = self.updater.done.receiver.try_recv() {
            changed = true;
            let updater = &mut self.updater;
            match done {
                Done::Tick => {
                    if updater.automatic {
                        updater.check();
                    }
                }
                Done::Checked(release, cli) => updater.checked(release, cli),
                Done::Progress(Progress::Downloading(percent)) => {
                    updater.work = Work::Downloading(percent);
                }
                Done::Progress(Progress::Verifying) => updater.work = Work::Verifying,
                Done::Staged(result) => {
                    updater.work = Work::Idle;
                    match result {
                        Ok(release) => {
                            updater.staged = Some(release.version);
                            updater.sync_hold();
                        }
                        Err(error) => updater.message = Some(format!("Phux app: {error}")),
                    }
                }
                Done::CopiedShown => updater.copied = false,
                Done::Held(leads, install) => updater.held(leads, install),
                Done::Server(result, restart_after, installed) => {
                    match (updater.server_done(result, installed), restart_after) {
                        (true, true) => self.restart(tx),
                        (true, false) => self.server_handed_off(),
                        (false, _) => {}
                    }
                }
            }
        }
        changed
    }

    /// Reopens on the session this window shows; the server keeps its panes.
    fn restart(&mut self, tx: &mut Tx) {
        let Ok(path) = self.updater.install.clone() else {
            return;
        };
        let session = self.return_session();
        match install::relaunch_after_exit(&path, session.as_deref()) {
            Ok(()) => tx.quit(),
            Err(error) => self.updater.message = Some(error),
        }
    }

    /// The session to reopen. A reconnect clears the selection until the
    /// window attaches again, and a handoff is a reconnect.
    pub(super) fn return_session(&self) -> Option<String> {
        let home = self.link.home.as_ref().map(|(name, _)| name.clone());
        self.selected_session_name().or(home)
    }

    pub fn update_act(&mut self, tx: &mut Tx) {
        match self.updater.action() {
            Some(Action::Download | Action::DownloadForBoth) => self.updater.download(),
            Some(Action::Restart) => self.restart(tx),
            Some(Action::UpdateServer { .. }) => self.updater.update_server(false),
            Some(Action::RestartAndUpdateServer) => self.updater.update_server(true),
            Some(Action::Quit) => tx.quit(),
            None => {}
        }
    }

    /// The palette's one verb: do what's due, or go and look.
    pub fn install_update(&mut self, tx: &mut Tx) {
        if self.updater.action().is_some() {
            self.updater.reopen();
            self.update_act(tx);
        } else {
            self.updater.check_now();
        }
    }

    /// The facts a bug report needs, and the logs, for the person to paste.
    pub fn copy_diagnostics(&mut self, tx: &mut Tx) {
        let updater = &self.updater;
        let install = match &updater.install {
            Ok(path) => path.display().to_string(),
            Err(reason) => (*reason).to_owned(),
        };
        let phux = updater.cli.as_ref().map(|cli| cli.current.clone());
        let facts = [
            ("connection", format!("{:?}", self.connection.status)),
            (
                "connection error",
                self.connection.error.clone().unwrap_or_default(),
            ),
            ("install", install),
            ("protocol", updates::own_protocol()),
            ("phux", phux.unwrap_or_default()),
            (
                "phux channel",
                updater
                    .cli
                    .as_ref()
                    .and_then(|cli| cli.channel)
                    .or(updater.phux_channel)
                    .map_or("follow installed (not checked)", Channel::as_str)
                    .to_owned(),
            ),
            ("update work", format!("{:?}", updater.work)),
            ("launch", crate::perf::launch::summary()),
            (
                "update message",
                updater.message.clone().unwrap_or_default(),
            ),
        ];
        tx.copy(diag::report(&facts));
        self.updater.show_copied(COPIED_FOR);
    }

    /// Close the update card until a newer version, across launches.
    pub fn dismiss_update(&mut self) {
        self.updater.dismiss();
        self.save_update_dismissal();
    }

    /// The status-line pill brings the card back.
    pub fn reopen_update(&mut self) {
        self.updater.reopen();
        self.save_update_dismissal();
    }

    fn save_update_dismissal(&mut self) {
        let _ = match self.updater.dismissed() {
            Some(version) => self.prefs.set("update_dismissed", version),
            None => self.prefs.remove("update_dismissed"),
        };
    }

    pub fn toggle_update_automatic(&mut self) {
        self.updater.automatic = !self.updater.automatic;
        let _ = self.prefs.set("update_automatic", &self.updater.automatic);
        if self.updater.automatic {
            self.updater.check();
        }
    }

    pub fn set_phux_channel(&mut self, channel: Option<Channel>) {
        if !self.updater.choose_phux_channel(channel) {
            return;
        }
        let value = channel.map_or("installed", Channel::as_str);
        let _ = self.prefs.set("update_phux_channel", &value);
        self.updater.check();
    }

    pub fn toggle_update_phux(&mut self) {
        if !self.updater.can_toggle_phux_management() {
            return;
        }
        self.updater.manage_phux = !self.updater.manage_phux;
        let _ = self.prefs.set("update_phux", &self.updater.manage_phux);
        if self.updater.manage_phux {
            self.updater.check();
        } else {
            self.updater.cli = None;
            self.updater.sync_hold();
        }
    }
}
