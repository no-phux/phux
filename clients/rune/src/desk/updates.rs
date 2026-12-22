//! The updater's state: one worker at a time, its results drained on Rune's
//! poll. Downloading never restarts anything; that stays a separate click.

use std::path::PathBuf;
use std::time::Duration;

use phux_client_runtime::release::Channel;
use rune::prefs::Prefs;
use rune::{Tx, Waker};

use super::Desk;
use crate::diag;
use crate::launch::Resolved;
use crate::updates::install::{self, Progress};
use crate::updates::phux::{self, Cli, Handoff};
use crate::updates::{self, Release};

const CHECK_EVERY: Duration = Duration::from_hours(6);
const COPIED_FOR: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Idle,
    Checking,
    Downloading(u8),
    Verifying,
    /// phux installs and hands its server off.
    Server,
}

/// The one update button. A click prepares everything due; restarting the
/// app is always its own click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Download,
    Restart,
    UpdateServer {
        retry: bool,
    },
    /// The app downloads now; the server moves at the restart.
    DownloadForBoth,
    RestartAndUpdateServer,
    /// Exiting installs it. A window aimed by hand doesn't reopen itself: the
    /// relaunch couldn't carry that aim and would land on the default server.
    Quit,
}

impl Action {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Download => "Download update",
            Self::Restart => "Restart now",
            Self::UpdateServer { retry: false } => "Update server",
            Self::UpdateServer { retry: true } => "Retry server handoff",
            Self::DownloadForBoth => "Download app update",
            Self::RestartAndUpdateServer => "Restart & update server",
            Self::Quit => "Quit to update",
        }
    }
}

enum Done {
    Tick,
    Checked(Result<Release, String>, Option<Result<Cli, String>>),
    Progress(Progress),
    Staged(Result<Release, String>),
    /// The handoff, whether to restart after it, and whether it installed.
    Server(Result<Handoff, String>, bool, bool),
    /// Not handed over: the protocol it leads to, and whether by installing.
    Held(String, bool),
    CopiedShown,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the updater, not states of one machine"
)]
pub struct Updater {
    pub automatic: bool,
    pub manage_phux: bool,
    /// None follows the installed CLI's channel, preserving existing installs.
    pub phux_channel: Option<Channel>,
    /// The installed app, or why this copy can't replace itself.
    pub install: Result<PathBuf, &'static str>,
    /// The CLI and socket this window may update; absent when aimed by hand.
    pub(super) target: Option<(PathBuf, PathBuf)>,
    /// A flag or the environment chose this run's server.
    aimed: bool,
    pub work: Work,
    pub release: Option<Release>,
    pub cli: Option<Cli>,
    /// The version waiting for this process to exit.
    pub staged: Option<String>,
    pub pending_handoff: bool,
    pub message: Option<String>,
    /// Someone asked: the card answers even when the answer is "up to date".
    asked: bool,
    /// The version whose card was closed; a newer one reopens it. Kept in
    /// prefs, so a closed card stays closed across launches.
    dismissed: Option<String>,
    /// Diagnostics just went to the clipboard; the button says so for a moment.
    pub copied: bool,
    done: super::worker::Replies<Done>,
    waker: Option<Waker>,
}

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updater").finish_non_exhaustive()
    }
}

impl Updater {
    pub fn new(prefs: &Prefs, resolved: &Resolved) -> Self {
        let install = std::env::current_exe()
            .map_err(|_| "This copy can't find itself.")
            .and_then(|exe| updates::installation(&exe));
        let socket = resolved.socket.as_ref().ok().cloned();
        Self {
            automatic: prefs.get("update_automatic").unwrap_or(true),
            manage_phux: prefs.get("update_phux").unwrap_or(true),
            phux_channel: prefs
                .get::<String>("update_phux_channel")
                .as_deref()
                .and_then(Channel::parse),
            target: resolved
                .phux
                .clone()
                .zip(socket)
                .filter(|_| install.is_ok() && !resolved.aimed),
            aimed: resolved.aimed,
            install,
            work: Work::Idle,
            release: None,
            cli: None,
            staged: None,
            pending_handoff: false,
            message: None,
            asked: false,
            dismissed: prefs.get("update_dismissed"),
            copied: false,
            done: super::worker::Replies::default(),
            waker: None,
        }
    }

    fn worker(&self, job: impl FnOnce(&dyn Fn(Done)) + Send + 'static) {
        super::worker::spawn(self.done.sender.clone(), self.waker.clone(), job);
    }

    /// Rune's setup hook: clear what a reboot left, check now, and every six
    /// hours. Nothing runs for a copy that can't update.
    pub fn start(&mut self, waker: Waker) {
        self.waker = Some(waker);
        let Ok(path) = self.install.clone() else {
            return;
        };
        self.worker(move |send| {
            install::clear_stale(&path);
            loop {
                send(Done::Tick);
                std::thread::sleep(CHECK_EVERY);
            }
        });
    }

    fn show_copied(&mut self, shown_for: Duration) {
        self.copied = true;
        self.worker(move |send| {
            std::thread::sleep(shown_for);
            send(Done::CopiedShown);
        });
    }

    pub fn busy(&self) -> bool {
        self.work != Work::Idle
    }

    /// A check someone asked for from the palette or a menu: the corner
    /// card answers it, even when the answer is "up to date".
    pub fn check_now(&mut self) {
        self.asked = true;
        self.dismissed = None;
        self.check();
    }

    /// A check asked for from Settings' own button, which answers it in
    /// place: the corner card stays as it was.
    pub fn check_in_place(&mut self) {
        self.check();
    }

    pub fn check(&mut self) {
        if self.busy() {
            return;
        }
        if let Err(reason) = self.install {
            self.message = Some(reason.to_owned());
            return;
        }
        // The last failure stays said until this check answers it, so the
        // lines under it hold still while it runs.
        self.work = Work::Checking;
        let cli = self.managed().map(|(phux, _)| phux);
        let channel = self.phux_channel;
        self.worker(move |send| {
            let release = updates::latest();
            let cli = cli.map(|phux| phux::check(&phux, channel));
            send(Done::Checked(release, cli));
        });
    }

    fn managed(&self) -> Option<(PathBuf, PathBuf)> {
        self.target.clone().filter(|_| self.manage_phux)
    }

    /// Whether this window updates phux at all, whatever the switch says.
    pub const fn can_manage_phux(&self) -> bool {
        self.target.is_some()
    }

    pub fn phux_path(&self) -> Option<&std::path::Path> {
        self.target.as_ref().map(|(path, _)| path.as_path())
    }

    /// Keep the plan and its retry intact until the current update finishes.
    pub fn can_toggle_phux_management(&self) -> bool {
        self.can_manage_phux() && !self.busy() && self.staged.is_none() && !self.pending_handoff
    }

    /// Package-managed CLIs keep their own channel policy.
    pub fn can_choose_phux_channel(&self) -> bool {
        self.can_toggle_phux_management()
            && self.manage_phux
            && self.cli.as_ref().is_none_or(|cli| cli.mutable)
    }

    fn choose_phux_channel(&mut self, channel: Option<Channel>) -> bool {
        if !self.can_choose_phux_channel() || self.phux_channel == channel {
            return false;
        }
        self.phux_channel = channel;
        // Never offer a target checked on the previous channel, even offline.
        self.cli = None;
        self.message = None;
        self.dismissed = None;
        true
    }

    pub fn app_due(&self) -> bool {
        self.install.is_ok()
            && self
                .release
                .as_ref()
                .is_some_and(Release::newer_than_installed)
    }

    /// The server has an update this app may start.
    pub fn phux_due(&self) -> bool {
        self.phux_ready()
            && [updates::own_protocol(), self.next_app()]
                .iter()
                .any(|app| !self.locks_out(app, !self.pending_handoff))
    }

    /// The server's update suits the app that is running and not the newer one
    /// on offer. It goes first and by itself: the newer app may need it.
    fn phux_goes_alone(&self) -> bool {
        self.phux_due() && self.locks_out(&self.next_app(), !self.pending_handoff)
    }

    fn phux_ready(&self) -> bool {
        self.managed().is_some()
            && (self.pending_handoff || self.cli.as_ref().is_some_and(|c| c.available && c.mutable))
    }

    /// What the app speaks once the update it has, or is offered, is in.
    fn next_app(&self) -> String {
        let release = self.release.as_ref();
        release
            .filter(|_| self.staged.is_some() || self.app_due())
            .map_or_else(updates::own_protocol, |release| release.protocol.clone())
    }

    /// Whether the server update leads where an app of protocol `app` can't
    /// follow, as far as the last check knows. A phux that doesn't say where it
    /// leads stays in its major. Without `install` the server goes to what is
    /// on disk.
    fn locks_out(&self, app: &str, install: bool) -> bool {
        let leads = self.cli.as_ref().and_then(|cli| {
            let on_disk = cli.protocol_current.as_ref().filter(|_| !install);
            on_disk.or(cli.protocol_target.as_ref())
        });
        leads.is_some_and(|leads| !updates::same_protocol_line(leads, app))
    }

    /// Why the server's update is held back, when it is: neither this app nor
    /// the one on offer could open what it leads to.
    pub fn server_waits(&self) -> Option<String> {
        let held = self.phux_ready() && !self.phux_due();
        held.then(|| self.waits_text())
    }

    /// Whether a held update is all there is to say: nothing failed.
    pub fn only_waits(&self) -> bool {
        self.message.as_ref().map_or_else(
            || self.server_waits().is_some(),
            |message| *message == self.waits_text(),
        )
    }

    fn waits_text(&self) -> String {
        let cli = self.cli.as_ref();
        let target = cli.map_or_else(String::new, |cli| format!(" {}", cli.target_label));
        format!(
            "phux{target} needs a newer app than this one. The server waits until this app can \
             be updated too, and everything in it keeps running."
        )
    }

    pub fn action(&self) -> Option<Action> {
        if self.busy() {
            return None;
        }
        if self.phux_goes_alone() {
            return Some(Action::UpdateServer {
                retry: self.pending_handoff,
            });
        }
        match (self.staged.is_some(), self.app_due(), self.phux_due()) {
            (true, _, true) => Some(Action::RestartAndUpdateServer),
            (true, _, false) if self.aimed => Some(Action::Quit),
            (true, _, false) => Some(Action::Restart),
            (false, true, true) => Some(Action::DownloadForBoth),
            (false, true, false) => Some(Action::Download),
            (false, false, true) => Some(Action::UpdateServer {
                retry: self.pending_handoff,
            }),
            (false, false, false) => None,
        }
    }

    /// `(the server now, incoming)` when the new app speaks another protocol
    /// major and this update won't move the server there.
    pub fn protocol_warning(&self) -> Option<(String, String)> {
        if self.phux_goes_alone() {
            return None;
        }
        let incoming = self.release.as_ref().filter(|_| self.app_due())?;
        let cli = self.cli.as_ref();
        let now = cli
            .and_then(|cli| cli.protocol_current.clone())
            .unwrap_or_else(updates::own_protocol);
        if updates::same_protocol_line(&now, &incoming.protocol) {
            return None;
        }
        let lands = cli
            .and_then(|cli| cli.protocol_target.as_deref())
            .is_some_and(|target| updates::same_protocol_line(target, &incoming.protocol));
        (!(lands && self.phux_due())).then(|| (now, incoming.protocol.clone()))
    }

    fn download(&mut self) {
        let (Ok(path), Some(release)) = (self.install.clone(), self.release.clone()) else {
            return;
        };
        self.work = Work::Downloading(0);
        self.message = None;
        self.worker(move |send| {
            let report = |progress| send(Done::Progress(progress));
            let result = install::stage(&path, &release, &report).map(|()| release);
            send(Done::Staged(result));
        });
    }

    fn update_server(&mut self, restart_after: bool) {
        // Without a restart the app that is running has to open what results.
        let app = if restart_after {
            self.next_app()
        } else {
            updates::own_protocol()
        };
        self.hand_off(self.managed(), !self.pending_handoff, restart_after, app);
    }

    /// The server is too old for a feature: install the newer release when
    /// one is due, else hot-swap the server to the installed phux, which may
    /// be newer than the image it runs. Panes survive either way, and the
    /// card shows the work and any refusal.
    pub fn upgrade_server(&mut self) {
        let due = self.cli.as_ref().is_some_and(|c| c.available && c.mutable);
        self.asked = true;
        self.dismissed = None;
        // This happens now, so what counts is the app that is running.
        let app = updates::own_protocol();
        let install = due && !self.pending_handoff;
        if self.locks_out(&app, install) {
            self.message = Some(self.waits_text());
            return;
        }
        self.hand_off(self.target.clone(), install, false, app);
    }

    /// Install and hand off (`phux update`), or only hand off to the binary
    /// already installed (`phux upgrade`). The phux is asked first where that
    /// leads: the last check may be from before a release, or before a package
    /// manager replaced it, and an app of protocol `app` must be able to follow.
    fn hand_off(
        &mut self,
        target: Option<(PathBuf, PathBuf)>,
        install: bool,
        restart: bool,
        app: String,
    ) {
        let Some((phux, socket)) = target.filter(|_| !self.busy()) else {
            return;
        };
        let channel = self.phux_channel;
        self.work = Work::Server;
        self.message = None;
        self.worker(move |send| {
            let leads = phux::leads_to(&phux, install, channel);
            if let Some(leads) = leads.filter(|leads| !updates::same_protocol_line(leads, &app)) {
                send(Done::Held(leads, install));
                return;
            }
            let result = if install {
                phux::install(&phux, &socket, channel)
            } else {
                phux::retry(&phux, &socket)
            };
            send(Done::Server(result, restart, install));
        });
    }

    pub fn card_open(&self) -> bool {
        let closed = self.dismissed.is_some() && self.dismissed == self.card_version();
        let live = self.action().is_some() || !matches!(self.work, Work::Idle | Work::Checking);
        (live || self.asked) && !closed
    }

    fn card_version(&self) -> Option<String> {
        let cli = self.cli.as_ref().map(|cli| cli.target.clone());
        self.release
            .as_ref()
            .map(|release| release.version.clone())
            .or(cli)
    }

    pub fn dismiss(&mut self) {
        self.asked = false;
        self.dismissed = self.card_version();
    }

    pub fn reopen(&mut self) {
        self.dismissed = None;
    }

    /// The version whose card is closed, if any.
    pub fn dismissed(&self) -> Option<&str> {
        self.dismissed.as_deref()
    }

    /// A staged app stays out while the server still needs moving, so a plain
    /// quit can't land a new app on an old server.
    #[expect(
        clippy::print_stderr,
        reason = "stderr is the app's log for a failure the window also reports"
    )]
    fn sync_hold(&self) {
        if let (Ok(path), Some(_)) = (&self.install, &self.staged)
            && let Err(error) = install::hold(path, self.phux_due())
        {
            eprintln!("{error}");
        }
    }

    fn checked(&mut self, release: Result<Release, String>, cli: Option<Result<Cli, String>>) {
        self.work = Work::Idle;
        let mut failures = Vec::new();
        match release {
            Ok(release) => self.release = Some(release),
            Err(error) => failures.push(format!("Phux app: {error}")),
        }
        match cli {
            Some(Ok(cli)) => self.cli = Some(cli),
            Some(Err(error)) => failures.push(format!("phux: {error}")),
            None => {}
        }
        self.message = (!failures.is_empty()).then(|| failures.join("\n"));
        if let Some(message) = &self.message {
            diag::note(diag::EVENTS, &format!("update check failed: {message}"));
        }
        self.sync_hold();
    }

    /// The server stays: this app could not open what it would lead to.
    fn held(&mut self, leads: String, install: bool) {
        self.work = Work::Idle;
        self.message = Some(self.waits_text());
        if let Some(cli) = &mut self.cli {
            let known = if install {
                &mut cli.protocol_target
            } else {
                &mut cli.protocol_current
            };
            *known = Some(leads);
        }
        self.sync_hold();
    }

    fn server_done(&mut self, result: Result<Handoff, String>, installed: bool) -> bool {
        self.work = Work::Idle;
        let handoff = match result {
            Ok(handoff) => handoff,
            Err(error) => {
                diag::note(diag::EVENTS, &format!("server update failed: {error}"));
                self.message = Some(format!("phux: {error}"));
                return false;
            }
        };
        diag::note(
            diag::EVENTS,
            &format!("server update: done={} {}", handoff.done, handoff.detail),
        );
        self.pending_handoff = handoff.retry;
        if let Some(cli) = self.cli.as_mut().filter(|_| installed) {
            cli.current.clone_from(&cli.target_label);
            cli.available = false;
            cli.protocol_current = cli
                .protocol_target
                .clone()
                .or_else(|| cli.protocol_current.take());
        }
        self.message = (!handoff.done).then(|| {
            format!(
                "phux is installed, but the server stayed put: {}. No session was closed.",
                handoff.detail
            )
        });
        self.sync_hold();
        handoff.done
    }
}

mod desk_actions;

#[cfg(test)]
mod tests;
