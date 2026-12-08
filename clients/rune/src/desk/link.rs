//! The window's connection: finding the local server off the UI thread,
//! dialing, saying where things stand, and getting back after a failure.
//!
//! The runtime rides out a dropped socket itself, so a stale window usually
//! has a live client and only needs the server back (`phux server --ensure`).
//! A client that ended (a refusal, a first connection that never landed)
//! can't reopen, so this replaces it and keeps the rest of the window.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use phux_client_runtime::control::Status;
use phux_client_runtime::{Client, Listener, Target};
use phux_protocol::ids::SessionKey;

use super::{Desk, NoticeKind, sessions};
use crate::launch::Resolved;
use crate::machines::LOCAL;

mod path;
mod replacement;
mod retry;
pub(in crate::desk) use replacement::Replacement;
mod resume;
mod standing;

pub(crate) use standing::{Banner, Standing};

/// How long a connection may be down before anyone is told: a resync or a
/// server's own upgrade is over by then.
const BANNER_AFTER: Duration = Duration::from_secs(1);
/// How long a local server may stay down before this starts it again.
const ENSURE_AFTER: Duration = Duration::from_secs(3);
/// How long between those starts.
const ENSURE_EVERY: Duration = Duration::from_secs(30);

/// How long a refusal is put down to the old server after a handoff:
/// "upgrading" means its re-exec started, not that it finished.
const HANDOFF_PATIENCE: Duration = Duration::from_secs(30);

/// How the runtime renders a refusal of this client's protocol major.
const INCOMPATIBLE: &str = "VersionIncompatible";

/// A search's attempt number and what it found, or why installing phux
/// before it failed.
type Found = (u64, Result<Resolved, String>);

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about the hovered link, not states of one machine"
)]
pub struct Link {
    /// The network path a remote attach rides, watched for a move.
    path: path::Path,
    /// Bumped by each search for the server: only the latest answer counts.
    attempt: u64,
    found: (Sender<Found>, Receiver<Found>),
    /// A search for the server is running.
    finding: bool,
    /// That search installs phux first.
    pub(super) installing: bool,
    /// Why the last install failed, until a CLI turns up.
    pub(super) install_failed: Option<String>,
    /// Automatic attempts since the last good connection.
    tries: u32,
    retry_at: Option<Instant>,
    /// Since when the connection has been down.
    down_since: Option<Instant>,
    /// The banner has had its redraw.
    warned: bool,
    last_ensure: Option<Instant>,
    updater_started: bool,
    /// What the server said when it ended the attach.
    pub ended: Option<String>,
    /// This server's replay has been heard, so what it says next is news.
    /// Outlives a replaced client, which comes back to the same inbox.
    pub(super) heard: bool,
    /// The server refused this client's protocol, in its own words.
    pub incompatible: Option<String>,
    /// The session to return to, across a reconnect.
    pub home: Option<(String, Option<SessionKey>)>,
    pub(super) home_authority: Option<phux_protocol::ids::AuthorityId>,
    pub(super) saved_place: Option<(phux_protocol::ids::AuthorityId, super::home::Place)>,
    pub(super) place_retry_at: Option<Instant>,
    pub(crate) prefer_remembered: bool,
    /// The connection on which the organization records can't be read.
    pub org_unavailable: Option<u64>,
    /// Exact journaled creation awaiting its retained outcome.
    pub creating: Option<phux_protocol::ids::OperationId>,
    /// A committed create awaiting the inventory's live id for this exact key.
    pub created: Option<SessionKey>,
    pub(super) uncertain_session: Option<SessionUncertainty>,
    /// Why this window isn't on the machine it remembered, for after its
    /// first terminal opens.
    pub moved: Option<String>,
    /// Counts the servers this window has been on, so what was asked of one
    /// can tell it isn't on that one any more.
    pub(super) server: u64,
    /// The local server was just handed off: until then, a protocol refusal
    /// may be the old one on its way out.
    handoff_until: Option<Instant>,
    /// When typing last probed the link, on the app clock.
    nudged: Option<f64>,
    /// When a phone in front last cut the reconnect backoff short.
    hurried: Option<Instant>,
    /// The connection on which the phone started bringing back what a
    /// server restart ended, and since when.
    pub(super) restoring: Option<(u64, Instant)>,
    /// Until when (app clock) a new connection's picture lands as it is.
    pub(super) settling_until: f64,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            path: path::Path::default(),
            attempt: 0,
            found: channel(),
            finding: false,
            installing: false,
            install_failed: None,
            tries: 0,
            retry_at: None,
            down_since: None,
            settling_until: 0.0,
            warned: false,
            last_ensure: None,
            updater_started: false,
            ended: None,
            heard: false,
            incompatible: None,
            home: None,
            home_authority: None,
            saved_place: None,
            place_retry_at: None,
            prefer_remembered: false,
            org_unavailable: None,
            creating: None,
            created: None,
            uncertain_session: None,
            moved: None,
            server: 0,
            handoff_until: None,
            nudged: None,
            hurried: None,
            restoring: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionUncertainty {
    Operation(phux_protocol::ids::OperationId),
    /// The panel must not automatically ensure its session again. The old
    /// runtime's operation and receipt namespace have already been retired.
    InterruptedQuick,
}

impl Link {
    /// Render fixtures: the link went down `ago`.
    #[cfg(test)]
    pub(crate) fn down_for(&mut self, ago: Duration) {
        self.down_since = Some(Instant::now().checked_sub(ago).unwrap());
    }

    fn is_down_for(&self, wait: Duration) -> bool {
        self.down_since.is_some_and(|since| since.elapsed() >= wait)
    }

    fn up(&mut self) {
        self.warned = false;
        self.tries = 0;
        self.retry_at = None;
        self.down_since = None;
        self.last_ensure = None;
        self.ended = None;
        self.incompatible = None;
        self.handoff_until = None;
        self.hurried = None;
    }

    fn handing_off(&self) -> bool {
        self.handoff_until
            .is_some_and(|until| Instant::now() < until)
    }

    /// What was true of the last server, for a window that has left it.
    fn left_server(&mut self) {
        self.up();
        self.server += 1;
        self.heard = false;
        self.home = None;
        self.home_authority = None;
        self.saved_place = None;
        self.place_retry_at = None;
        self.prefer_remembered = false;
        self.org_unavailable = None;
        self.creating = None;
        self.created = None;
        self.uncertain_session = None;
        self.nudged = None;
    }
}

/// The server's words from a protocol refusal, when `error` is one.
fn incompatible(error: &str) -> Option<String> {
    let (_, words) = error.split_once(INCOMPATIBLE)?;
    Some(words.trim_start_matches([':', ' ']).to_owned())
}

/// Wakes Rune's loop from the runtime's driver thread. Only posts; never
/// re-enters the client.
pub(super) struct Wake(pub(super) rune::Waker);

impl Listener for Wake {
    fn on_activity(&self) {
        phux_perf::echo_hop::record("client_recv");
        (self.0)();
    }
}

impl Desk {
    /// Rune's setup hook: the window is about to open, so everything slow
    /// starts here, on workers. Even on a remote the local server is found,
    /// because the updater manages it; a run that can't reach one starts
    /// the updater without it.
    pub fn listen(&mut self, waker: rune::Waker) {
        self.connection.resources.images = Some(rune::ImageCache::new(waker.clone()));
        crate::features::listen(self, &waker);
        if self.native.is_some() {
            self.watch(waker);
            self.dial();
            return;
        }
        if self.quick.is_none() {
            self.machines.listen(waker.clone());
            for link in std::mem::take(&mut self.machines.pending) {
                self.open_system_link(&link);
            }
        }
        crate::theme::watch(waker.clone());
        self.watch(waker);
        if !self.quick_idle() {
            self.dial();
        }
        if !self.launch.can_ensure() {
            self.start_updater();
        } else if self.machines.current.is_some() {
            self.find_server();
        }
    }

    /// Route this connection's wakes and alerts into Rune's loop.
    pub(super) fn watch(&mut self, waker: rune::Waker) {
        self.waker = Some(waker.clone());
        self.inbox.alerts.listen(waker.clone());
        if let Some(client) = &self.connection.client {
            client.set_listener(std::sync::Arc::new(Wake(waker)));
            client.with_control(phux_client_runtime::control::ControlPlane::watch_approvals);
        }
    }

    /// Route a new attempt: a remote dials at once, a named socket too, and
    /// this computer's server is found on a worker first.
    pub(super) fn dial(&mut self) {
        self.connection.error = None;
        if let Some(target) = self.native.as_ref().map(|n| n.target.clone()) {
            return self.connect(target);
        }
        let Some(machine) = self.machines.current.clone() else {
            return self.dial_local();
        };
        match Target::resolve(&machine, None) {
            Ok(target) => self.connect(target),
            Err(why) => self.lost_remembered(&machine, &why),
        }
    }

    fn dial_local(&mut self) {
        match (self.launch.can_ensure(), self.launch.socket.clone()) {
            (false, Ok(socket)) => self.connect(Target::uds(socket)),
            _ => self.find_server(),
        }
    }

    /// The machine this window remembered can't be dialed: this computer
    /// stands in, and a host that's gone is forgotten for the next launch.
    fn lost_remembered(&mut self, machine: &str, why: &str) {
        let stored = self.prefs.get::<String>("machine");
        if forgets(self.launch.aimed, stored.as_deref(), machine, why) {
            let _ = self.prefs.set("machine", &String::new());
        }
        self.machines.current = None;
        self.want_glances();
        self.replace_connection(Replacement::Machine);
        self.link.moved = Some(format!("{machine} isn't available, so this is {LOCAL}."));
        self.dial_local();
    }

    /// This window is leaving one server for another: terminal ids and news
    /// mean nothing on the next one, so nothing held here may land there.
    pub(super) fn left_server(&mut self) {
        self.link.left_server();
        self.pending = None;
        self.connection.wanted = None;
        // Notifications from the machine being left would open nothing here.
        self.inbox.alerts.sync(
            &[],
            |_| true,
            |_| phux_protocol::wire::frame::PaneNotify::On,
            false,
        );
    }

    fn connect(&mut self, mut target: Target) {
        // The machine the person chose may ask for a password or 2FA code;
        // background watchers never get a dialog and ride its login.
        target.ssh_askpass = crate::askpass::program();
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let transport = target.transport.label();
        match sessions::connect(target) {
            Ok(client) => {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    self.connection.action_transport = Some(transport);
                }
                self.connection.client = Some(std::sync::Arc::new(client));
                self.apply_theme();
                if let Some(waker) = self.waker.clone() {
                    self.watch(waker);
                }
            }
            Err(error) => self.connection.error = Some(error),
        }
    }

    /// Ask the CLI for the local server on a worker. The answer is never
    /// waited for: a stale one is dropped by `pump_link`. An install under
    /// way finds the server when it's done.
    pub(super) fn find_server(&mut self) {
        if !self.link.installing {
            self.search(false);
        }
    }

    /// Install phux the way `curl … | sh` would, then find its server.
    pub fn install_phux(&mut self) {
        if !self.link.installing {
            self.link.installing = true;
            self.link.install_failed = None;
            self.search(true);
        }
    }

    fn search(&mut self, install: bool) {
        self.link.attempt += 1;
        self.link.finding = true;
        self.link.last_ensure = Some(Instant::now());
        let attempt = self.link.attempt;
        let launch = self.launch.clone();
        let sender = self.link.found.0.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let found = if install {
                crate::launch::install().map(|()| launch.ensured())
            } else {
                Ok(launch.ensured())
            };
            let _ = sender.send((attempt, found));
            if let Some(waker) = waker {
                waker();
            }
        });
    }

    /// Start the updater once it knows which CLI and server it manages.
    pub(super) fn start_updater(&mut self) {
        if self.native.is_some() || self.quick.is_some() {
            return;
        }
        if std::mem::replace(&mut self.link.updater_started, true) {
            return;
        }
        if let Some(waker) = self.waker.clone() {
            self.updater.start(waker);
        }
    }

    pub(super) fn pump_link(&mut self) -> bool {
        let mut changed = false;
        while let Ok((attempt, found)) = self.link.found.1.try_recv() {
            if attempt == self.link.attempt {
                self.link.finding = false;
                self.link.installing = false;
                match found {
                    Ok(found) => {
                        if found.phux.is_some() {
                            self.link.install_failed = None;
                        }
                        self.adopt(found);
                    }
                    Err(why) => self.link.install_failed = Some(why),
                }
                changed = true;
            }
        }
        changed
    }

    /// The worker answered. A window on a remote only learns what to update.
    fn adopt(&mut self, found: Resolved) {
        let moved = found.socket.is_ok() && found.socket != self.launch.socket;
        self.machines.phux = found.phux.clone();
        // A failed search says nothing about where the server is.
        if let Ok(socket) = &found.socket {
            self.updater.target = found.phux.clone().zip(Some(socket.clone()));
            crate::standing::follow(found.phux.as_ref(), socket);
            self.launch.socket = found.socket.clone();
        }
        self.updater
            .target
            .take_if(|_| self.updater.install.is_err() || found.aimed);
        self.start_updater();
        self.launch.phux = found.phux;
        if self.machines.current.is_some() {
            return;
        }
        match found.socket {
            Err(why) => self.connection.error = Some(why),
            Ok(socket) => {
                self.connection.error = None;
                self.reach(socket, moved);
            }
        }
    }

    /// The local server is up at `socket`: use it, by the client that's
    /// still dialing when that client can get there.
    fn reach(&mut self, socket: std::path::PathBuf, moved: bool) {
        self.launch.socket = Ok(socket.clone());
        let keeps = |client: &Client| !moved && !client.status().is_terminal();
        if let Some(client) = self
            .connection
            .client
            .as_ref()
            .filter(|client| keeps(client))
        {
            return client.nudge();
        }
        if moved {
            self.replace_connection(Replacement::Machine);
        } else if self.connection.client.is_some() {
            self.renew();
        }
        self.connect(Target::uds(socket));
    }

    /// Retry from the placeholder, the banner or the machine row.
    pub fn reconnect(&mut self) {
        self.link.tries = 0;
        self.link.retry_at = None;
        self.link.incompatible = None;
        self.attempt();
    }

    /// The local server was handed off. Until it comes back it may still
    /// refuse, so that isn't final yet. A remote isn't this server.
    pub(super) fn server_handed_off(&mut self) {
        if self.machines.current.is_some() || self.link_is_up() {
            return;
        }
        self.link.handoff_until = Some(Instant::now() + HANDOFF_PATIENCE);
        self.reconnect();
    }

    fn attempt(&mut self) {
        let alive = self
            .connection
            .client
            .as_ref()
            .filter(|client| !client.status().is_terminal());
        if let Some(client) = alive {
            client.nudge();
            if self.machines.current.is_none() && self.launch.can_ensure() {
                self.find_server();
            }
            return;
        }
        self.renew();
        self.dial();
    }

    /// Whether the connection is working: anything else waits on this module.
    pub(super) fn link_is_up(&self) -> bool {
        self.connection.client.is_some()
            && self.connection.status == Status::Attached
            && self.link.ended.is_none()
    }

    /// Retrying can't change this answer: someone has to act first.
    fn stuck(&self) -> bool {
        self.link.incompatible.is_some()
            || self.connection.status == Status::Closed
            || self.unpaired()
    }

    /// A connection opened. Only a server's first replays news: after that
    /// its items are known by id, and what arrived during a gap is new.
    pub(super) fn first_contact(&mut self) {
        if std::mem::replace(&mut self.link.heard, true) {
            self.inbox.relist = true;
        } else {
            self.inbox.alerts.connected();
            self.first_run();
        }
    }

    /// Note a terminal failure the runtime reported.
    pub(super) fn failed_with(&mut self, error: &str) {
        self.link.incompatible = incompatible(error).filter(|_| !self.link.handing_off());
    }

    /// Back at the window: try now, whatever the schedule said.
    pub(super) fn hurry_link(&mut self) {
        if let Some(client) = &self.connection.client {
            client.nudge();
        }
        if self.link.retry_at.is_some() {
            self.link.retry_at = Some(Instant::now());
        }
    }

    pub(super) fn say_link_moved(&mut self) {
        if let Some(text) = self.link.moved.take() {
            self.say(NoticeKind::Error, text);
        }
    }

    /// Whether the server lists `terminal`.
    pub(super) fn lists(&self, terminal: &phux_protocol::ids::ResourceId) -> bool {
        self.connection
            .topology
            .as_ref()
            .is_some_and(|t| t.panes.iter().any(|p| &p.terminal_id == terminal))
    }
}

/// Whether a machine that's gone leaves the next launch on this computer: only
/// a real launch forgets, and only the machine it had stored.
fn forgets(aimed: bool, stored: Option<&str>, machine: &str, why: &str) -> bool {
    !aimed && stored == Some(machine) && why.contains("not a registered host")
}

/// Whether a client's control plane has the records a home choice reads.
pub(super) fn seeded(client: &Client, unavailable: Option<u64>) -> bool {
    client.with_control(|control| {
        !control.organization_supported()
            || unavailable == Some(control.connection_epoch())
            || control.organization().is_live()
    })
}

#[cfg(test)]
mod tests;
