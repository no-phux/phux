//! macOS permissions as one pass: Grant is pressed once, then each missing
//! service's pane opens in turn as the one before it is granted, the window
//! staying beside System Settings until the last. The sheet opens from the
//! Agents step and, by Manage Permissions, over the panes.

use std::path::PathBuf;
use std::time::Duration;

use rune::Tx;

use super::{Desk, Done, NoticeKind, Probe, QUICK, SLOW, words};
use crate::onboarding::{Do, Pass, Permissions, Service, Step};
use crate::system_settings;

/// How often the grant sheet asks again, in seconds, and the Agents step's
/// card behind it.
const POLL_EVERY: f64 = 1.0;
const CARD_EVERY: f64 = 3.0;

/// `phux server restart` under launchd can wait a minute for a job that
/// started recently before the new server is up.
pub(super) const RESTART: Duration = Duration::from_secs(180);

/// A restart that outran its wait has still stopped the old server, so it
/// never says the sessions were left alone.
pub(super) fn restart_error(error: String) -> String {
    if error.contains("did not finish") {
        "The server is taking a long time to restart. Your panes reopen when it is back.".to_owned()
    } else {
        error
    }
}

/// A command the pass is waiting on: nothing else starts meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// `phux upgrade`: the server moves into phux Server, sessions kept.
    Moving,
    /// `phux server restart`: a new server, which has what was granted.
    Restarting,
}

impl Desk {
    pub(super) fn ask_permissions(&mut self) {
        self.onboarding.asking = true;
        self.onboarding.asked_at = self.clock;
        self.ask(&["server", "permissions", "--json"], QUICK, |out| {
            Done::Permissions(out.and_then(|b| words::parse_permissions(&b)))
        });
    }

    /// The sheet alone, as it stands: nothing opens until Grant is pressed.
    pub const fn open_grant_sheet(&mut self) {
        self.onboarding.grant_sheet = true;
    }

    /// Manage Permissions, from the palette, the Help menu or Settings: the
    /// same sheet over the panes, with no onboarding behind it.
    pub fn manage_permissions(&mut self) {
        if !words::PERMISSIONS || self.phone.is_some() {
            return;
        }
        self.close_settings();
        self.close_palette();
        self.close_inbox();
        self.onboarding.grant_sheet = true;
        if !self.onboarding.asking {
            self.ask_permissions();
        }
    }

    /// Closing the sheet ends the pass; the window goes back on the next poll.
    pub const fn close_grant_sheet(&mut self) {
        self.onboarding.grant_sheet = false;
        self.onboarding.pass = None;
    }

    /// Grant, pressed once: the sheet, and a pass through every permission
    /// still missing.
    pub fn grant_all(&mut self) {
        self.onboarding.grant_sheet = true;
        if self.onboarding.pass.is_some_and(|pass| pass.only.is_none()) {
            return;
        }
        self.start_pass(None);
    }

    /// A row's own button: that permission only. Pressed for the pane that
    /// is already open, it shows the pane again.
    pub fn grant(&mut self, service: Service) {
        if self
            .onboarding
            .pass
            .is_some_and(|p| p.open == Some(service))
        {
            return self.open_pane(service);
        }
        self.start_pass(Some(service));
    }

    fn start_pass(&mut self, only: Option<Service>) {
        // A pass already under way has settled which program is granted.
        let settled = self.onboarding.pass.is_some_and(|pass| pass.settled);
        self.onboarding.pass = Some(Pass {
            only,
            settled,
            open: None,
        });
        self.step_pass();
    }

    /// Whether a restart would interrupt nothing: this window is on this
    /// computer's server and it lists no terminal, agent or document.
    /// Anything it can't tell counts as work.
    fn server_idle(&self) -> bool {
        self.machines.current.is_none()
            && self.launch.socket.is_ok()
            && self.connection.client.is_some()
            && (self.connection.topology.as_ref()).is_some_and(|t| t.resources.is_empty())
    }

    /// The pass's next move, given the latest answer. True when it ended.
    fn step_pass(&mut self) -> bool {
        if self.onboarding.busy.is_some() {
            return false;
        }
        let idle = self.server_idle();
        let ob = &mut self.onboarding;
        let (Some(pass), Some(perms)) = (ob.pass.as_mut(), ob.permissions.ready()) else {
            return false;
        };
        // One move for a server and an installed app, however many passes:
        // a server that couldn't move then can't now.
        let seat = perms.seat();
        pass.settled |= ob.moved.as_ref() == Some(&seat);
        match pass.next(perms, idle) {
            Do::Wait => false,
            Do::Move => {
                ob.moved = Some(seat);
                ob.busy = Some(Busy::Moving);
                self.ask(&["upgrade", "--json"], SLOW, |out| {
                    Done::Moved(out.map(drop))
                });
                false
            }
            Do::Open(service) => {
                self.open_pane(service);
                false
            }
            Do::Restart => {
                self.land();
                self.restart_server();
                true
            }
            Do::Finish => {
                self.land();
                true
            }
        }
    }

    /// The pass is over: this window goes back where it was, in front.
    fn land(&mut self) {
        self.onboarding.pass = None;
        self.undock();
        if let Some(window) = &self.onboarding.dock.window {
            window.focus();
        }
    }

    /// macOS's own prompt for `service` when it has one and would name the
    /// right app, else its System Settings pane, with this window moved out
    /// from under it.
    fn open_pane(&mut self, service: Service) {
        self.start_dock();
        let prompt = std::env::current_exe().is_ok_and(|exe| {
            (self.onboarding.permissions.ready()).is_some_and(|p| p.prompts_here(service, &exe))
        });
        if prompt && system_settings::request(service) {
            return;
        }
        self.ask(
            &["server", "permissions", "--open", service.id(), "--json"],
            QUICK,
            |out| Done::Opened(out.map(|b| words::parse_opened(&b))),
        );
    }

    /// A new server, so the panes get what was granted since this one
    /// started. Its panes reopen; what ran in them is interrupted. Pressed
    /// during a pass, it ends the pass.
    pub fn restart_server(&mut self) {
        if self.onboarding.busy.is_some() {
            return;
        }
        if self.onboarding.pass.is_some() {
            self.land();
        }
        self.onboarding.busy = Some(Busy::Restarting);
        self.ask(&["server", "restart", "--json"], RESTART, |out| {
            Done::Restarted(out.map(drop).map_err(restart_error))
        });
    }

    /// `phux server permissions` answered. A poll that fails once there is
    /// an answer keeps it: the server is away for a moment while it moves or
    /// restarts.
    pub(super) fn permissions_answered(
        &mut self,
        result: Result<Permissions, String>,
        tx: &mut Tx,
    ) {
        let ob = &mut self.onboarding;
        ob.asking = false;
        match Probe::from(result) {
            Probe::Ready(perms) => {
                // The program to drag never changes under a pass, except by
                // the move or restart the pass itself made.
                if ob.pass.is_none() || ob.retarget || ob.bundle.is_none() {
                    ob.bundle = perms.target().or_else(|| ob.bundle.take());
                    ob.retarget = false;
                }
                ob.permissions = Probe::Ready(perms);
                if self.step_pass() {
                    tx.focus("grant-close", true);
                }
            }
            _ if ob.permissions.ready().is_some() => {}
            probe => {
                ob.permissions = probe;
                ob.pass = None;
            }
        }
    }

    /// `phux upgrade` or `phux server restart` came back: ask again, and
    /// take the program to drag from that answer.
    pub(super) fn server_changed(&mut self, result: Result<(), String>) {
        let was = self.onboarding.busy.take();
        self.onboarding.retarget = true;
        // A move that didn't happen is no error here: the pass goes on with
        // the program the server still runs from, and the sheet names it.
        if let (Some(Busy::Restarting), Err(error)) = (was, result) {
            self.say(NoticeKind::Error, error);
        }
        self.ask_permissions();
    }

    /// `--open` printed the path to add: only for a CLI whose status names
    /// none. It never replaces the program already shown.
    pub(super) fn pane_opened(&mut self, path: Option<String>) {
        if self.onboarding.bundle.is_none() {
            self.onboarding.bundle = path.map(PathBuf::from);
        }
    }

    /// The sheet's poll and the card's, and the dock. Without the sheet the
    /// pass is over and the window back where it was.
    pub(super) fn tick_grant(&mut self, tx: &mut Tx) {
        let ob = &self.onboarding;
        let card = words::PERMISSIONS && ob.open && ob.step == Step::Agents;
        let every = if ob.grant_sheet {
            POLL_EVERY
        } else {
            CARD_EVERY
        };
        if ob.grant_sheet || card {
            let due = ob.asked_at + every - self.clock;
            if due <= 0.0 && !ob.asking && ob.busy.is_none() {
                self.ask_permissions();
            }
            tx.wake_after(Duration::from_secs_f64(due.clamp(0.1, every)));
        }
        if self.onboarding.grant_sheet {
            self.tick_dock(tx);
        } else {
            self.onboarding.pass = None;
            self.undock();
        }
    }
}
