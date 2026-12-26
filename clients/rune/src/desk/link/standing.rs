//! What the window says about its connection: where it stands, and what goes
//! over panes that have stopped updating.

use phux_client_runtime::connection::{ssh_needs_person, ssh_sign_in_refused};
use phux_client_runtime::control::Status;
use phux_client_runtime::reconnect::{AUTHORITY_CHANGED, NOT_LISTENING, is_fatal_refusal_detail};

use super::{BANNER_AFTER, Desk, incompatible, now};

/// How long the phone's own restore may take before Restore is offered.
const RESTORE_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// What the phone app says once its computer has refused its credential.
pub(super) const UNPAIRED: &str = "This computer no longer accepts this phone. Pair again.";

/// What a window whose connection dropped says it keeps.
pub(crate) const KEEPS: &str = "Your panes keep running; this window reconnects on its own.";

/// This computer as a sentence names it mid-way: "this Mac".
pub(crate) const fn here() -> &'static str {
    if cfg!(target_os = "macos") {
        "this Mac"
    } else {
        "this computer"
    }
}

/// A failure in words, without the transport's. `host` is the machine
/// dialed, or `None` for this computer's own server.
pub(super) fn plainly(error: &str, host: Option<&str>) -> String {
    let lower = error.to_ascii_lowercase();
    incompatible(error).unwrap_or_else(|| {
        if error.contains(NOT_LISTENING) {
            "The host is up, but phux isn't running there.".to_owned()
        } else if is_fatal_refusal_detail(error) {
            "This host no longer accepts this computer.".to_owned()
        } else if ssh_sign_in_refused(error) {
            "The ssh sign-in was refused or cancelled.".to_owned()
        } else if ssh_needs_person(error) {
            // Past the sign-in, only a refused host key needs a person.
            let host = host.unwrap_or("the host");
            format!(
                "ssh refused {host}'s host key. Check the key, update it if {host} was set up \
                 again, then Retry."
            )
        } else if lower.contains("refused") || lower.contains("no such file") {
            "The server isn't answering.".to_owned()
        } else if ["no answer", "did not answer", "timed out"]
            .iter()
            .any(|w| lower.contains(w))
        {
            // Nothing here promises a restart: a pinned or embedded server
            // is never started again, and one that hangs is kept.
            host.map_or_else(
                || format!("phux on {} isn't answering.", here()),
                |host| format!("No answer from {host}. Check that it's awake and on the network."),
            )
        } else if error.is_empty() {
            String::new()
        } else {
            // The transport's own words wait behind Details.
            "phux didn't answer.".to_owned()
        }
    })
}

/// The first things to check when the phone's computer, `name`, is silent.
pub(super) fn reach_hint(name: &str) -> String {
    format!("Check that Tailscale is on and {name} is awake.")
}

/// What to do once phux on the phone's computer has stopped: the computer
/// answered, its server didn't.
fn stopped_hint() -> String {
    "Start phux there again, or wait for it to restart.".to_owned()
}

/// The phone's heading for a silent computer, `name`: phux stopped there,
/// or the computer itself is out of reach. `None` when the words don't say.
pub(super) fn quiet_title(error: &str, name: &str) -> Option<String> {
    let words = plainly_on_phone(error, name);
    if words == stopped_hint() {
        Some(format!("phux on {name} stopped"))
    } else if words == reach_hint(name) || words.starts_with("Can't find") {
        Some(format!("Can't reach {name}"))
    } else {
        None
    }
}

/// The same failure for the phone app, which has no CLI to send anyone to
/// and knows its computer as `name`. Transport text never reaches the
/// screen: what isn't recognised is only a connection problem.
pub(super) fn plainly_on_phone(error: &str, name: &str) -> String {
    let lower = error.to_ascii_lowercase();
    let says = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    if error.is_empty() {
        String::new()
    } else if let Some(words) = incompatible(error) {
        words
    } else if says(&["fingerprint mismatch", AUTHORITY_CHANGED]) {
        // Before the refusals: a fingerprint's digits can spell one.
        format!(
            "{name} isn't the computer this phone paired with. Pair again if you set it up again."
        )
    } else if is_fatal_refusal_detail(error) {
        UNPAIRED.to_owned()
    } else if error.contains(NOT_LISTENING) {
        // Before the silences: its probe's words keep the dial's.
        stopped_hint()
    } else if says(&[
        "could not resolve",
        "failed to lookup address",
        "resolved to no addresses",
    ]) {
        format!("Can't find {name}. Check that Tailscale is on.")
    } else if says(&["stopped answering", "connection was lost"]) {
        // It was connected: the likeliest reason is phux restarting there.
        format!("{name} stopped answering. phux may be restarting there; retrying.")
    } else if says(&["did not answer", "no answer", "timed out"]) {
        reach_hint(name)
    } else if says(&["refused", "no such file"]) {
        stopped_hint()
    } else {
        format!("Check that {name} is awake and phux is running there.")
    }
}

/// Where the window stands when there is no terminal to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// `phux server --ensure` is running.
    Starting,
    /// phux is being installed from this window.
    Installing,
    /// No CLI to start a server with, and why installing one failed.
    NoCli(Option<String>),
    /// The server speaks another protocol major.
    Incompatible(String),
    /// Nothing answered, and this keeps trying unless retrying can't help.
    Unreachable(String),
    /// The runtime is dialing, with the last thing it heard.
    Connecting(String),
    /// The connection ended on purpose.
    Closed(String),
    /// A server with no sessions at all.
    NoSessions,
    /// The selected session holds no terminals.
    NoTerminals,
    /// A server restart ended this many of the selected session's terminals.
    Ended(usize),
    /// The phone is bringing back this many terminals a restart ended.
    Restoring(usize),
    /// Nothing is wrong; a terminal is on its way.
    Opening,
    /// No first frame arrived, or the original view is no longer available.
    OpeningStalled,
}

/// What goes over panes that have stopped updating.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Banner {
    /// Still trying, with the last thing heard.
    Reconnecting(String),
    /// Trying stopped: someone has to act.
    Stuck(Standing),
    /// Moving to another host, the last one's picture held meanwhile.
    Switching,
}

impl Desk {
    pub fn standing(&self) -> Standing {
        if let Some(words) = &self.link.incompatible {
            return Standing::Incompatible(words.clone());
        }
        let why = || {
            let last = self
                .connection
                .client
                .as_ref()
                .and_then(|client| client.last_error());
            let error = self.connection.error.clone().or(last).unwrap_or_default();
            self.in_words(&error)
        };
        match (&self.connection.client, self.connection.status) {
            _ if self.link.handing_off() && !self.link_is_up() => {
                Standing::Connecting("The server is updating.".to_owned())
            }
            (None, _) if self.link.installing => Standing::Installing,
            (None, _) if self.link.finding => Standing::Starting,
            (None, _) if self.machines.current.is_none() && self.launch.missing_cli() => {
                Standing::NoCli(self.link.install_failed.clone())
            }
            (None, _) | (Some(_), Status::Failed) => {
                Standing::Unreachable(self.hinted(why(), true))
            }
            (Some(_), Status::Closed) => {
                Standing::Closed(self.link.ended.clone().unwrap_or_default())
            }
            (Some(_), Status::Attached) if self.link.ended.is_none() => match self.inventory() {
                Standing::Opening if self.opening_stalled(None) => Standing::OpeningStalled,
                other => other,
            },
            (Some(_), _) => {
                Standing::Connecting(self.hinted(why(), self.link.is_down_for(BANNER_AFTER)))
            }
        }
    }

    /// The failure `standing` came from, in the transport's own words, for
    /// Details: `None` where there is no failure or no words.
    pub fn raw_failure(&self, standing: &Standing) -> Option<String> {
        if !matches!(
            standing,
            Standing::Unreachable(_) | Standing::Connecting(_) | Standing::Closed(_)
        ) {
            return None;
        }
        let last = || self.connection.client.as_ref()?.last_error();
        let raw = self.connection.error.clone().or_else(last)?;
        (!raw.is_empty()).then_some(raw)
    }

    /// A failure in this window's words: a desktop's, or the phone app's.
    fn in_words(&self, error: &str) -> String {
        match &self.native {
            Some(_) => plainly_on_phone(error, self.machines.label()),
            None => plainly(error, self.machines.current.as_deref()),
        }
    }

    /// The phone app never waits or fails wordlessly: once `due`, it says
    /// what to check. A dial is due when it outlasts a healthy one.
    fn hinted(&self, why: String, due: bool) -> String {
        if due && why.is_empty() && self.native.is_some() {
            reach_hint(self.machines.label())
        } else {
            why
        }
    }

    /// Connected, with nothing on screen: is there anything to show?
    pub(in crate::desk) fn inventory(&self) -> Standing {
        let selected = self
            .connection
            .client
            .as_ref()
            .and_then(|c| c.selected_session());
        let Some(topology) = &self.connection.topology else {
            return Standing::Opening;
        };
        let session = topology.sessions.iter().find(|s| Some(s.id) == selected);
        let waiting =
            self.connection.pending_session.is_some() || !self.connection.pending_spawns.is_empty();
        // A pane held for Undo Close still runs on the server, but it is
        // closed here: a session left with only those is empty, not opening.
        let open = |session: u32| {
            (topology.panes.iter())
                .any(|p| p.session_id == session && !self.recently_closed(&p.terminal_id))
        };
        match session {
            _ if waiting => Standing::Opening,
            None if topology
                .sessions
                .iter()
                .all(|s| s.name == crate::desk::quick::SESSION) =>
            {
                Standing::NoSessions
            }
            Some(s) if !open(s.id) && self.default_document(s.id).is_none() => {
                match self.ended_by_restart().len() {
                    0 => Standing::NoTerminals,
                    ended if self.restoring() => Standing::Restoring(ended),
                    ended => Standing::Ended(ended),
                }
            }
            _ => Standing::Opening,
        }
    }

    /// A phone back on a server that restarted brings back what the restart
    /// ended in the session it shows, once a connection, rather than waiting
    /// on a Restore tap. True when it started.
    pub(super) fn restore_on_return(&mut self) -> bool {
        let epoch = self.connection.view_epoch;
        if self.phone.is_none() || self.link.restoring.is_some_and(|(at, _)| at == epoch) {
            return false;
        }
        if !matches!(self.inventory(), Standing::Ended(_)) {
            return false;
        }
        self.link.restoring = Some((epoch, now(&self.link)));
        self.restore_session();
        true
    }

    /// Whether the phone's own restore is still on its way. Past
    /// [`RESTORE_PATIENCE`] the Restore button comes back.
    fn restoring(&self) -> bool {
        self.link.restoring.is_some_and(|(epoch, since)| {
            epoch == self.connection.view_epoch
                && now(&self.link).saturating_duration_since(since) < RESTORE_PATIENCE
        })
    }

    /// The phone's heading for its silent computer (`quiet_title`), from
    /// the failure `standing` and `banner` word. Never over the server's
    /// own parting words.
    pub fn quiet_title(&self) -> Option<String> {
        if self.native.is_none() || self.link.ended.is_some() {
            return None;
        }
        let last = || self.connection.client.as_ref()?.last_error();
        let error = self.connection.error.clone().or_else(last)?;
        quiet_title(&error, self.machines.label())
    }

    /// Panes on screen have stopped updating: the banner is up, the
    /// terminal dims and what needs the server waits.
    pub fn offline(&self) -> bool {
        self.connection.shown.is_some() && !self.link_is_up() && self.link.is_down_for(BANNER_AFTER)
    }

    /// The link is down and will come back on its own, rather than waiting
    /// for a person: unlike `offline`, a stuck refusal is not reconnecting.
    pub fn reconnecting(&self) -> bool {
        self.offline() && !self.stuck()
    }

    /// What to say over panes that have stopped updating, or a picture
    /// held from the last connection. Silent for the first moment of any
    /// drop; a host switch says so once its wait would show.
    pub fn banner(&self) -> Option<Banner> {
        let held = self.holding();
        if (self.connection.shown.is_none() && held.is_none()) || self.link_is_up() {
            return None;
        }
        if held.is_some_and(|held| held.switching) {
            let due = self.link.stage.step > super::WaitStep::Quiet;
            return (due || self.link.is_down_for(BANNER_AFTER)).then_some(Banner::Switching);
        }
        if !self.link.is_down_for(BANNER_AFTER) {
            return None;
        }
        if self.stuck() {
            return Some(Banner::Stuck(self.standing()));
        }
        let last = self
            .connection
            .client
            .as_ref()
            .and_then(|client| client.last_error());
        let ended = self.link.ended.clone();
        let why = match &self.native {
            // The server's own parting words are already plain.
            Some(_) => ended.or_else(|| last.map(|why| self.in_words(&why))),
            None => ended.or(last).map(|why| self.in_words(&why)),
        };
        let why = why.filter(|why| !why.is_empty());
        // Nothing has failed yet: lead with what is kept.
        Some(Banner::Reconnecting(
            why.unwrap_or_else(|| KEEPS.to_owned()),
        ))
    }

    /// Whether the link has been down long enough to say so: past the
    /// banner's delay, so a resync never flickers anything.
    pub(crate) fn connection_wait_is_slow(&self) -> bool {
        self.link.is_down_for(BANNER_AFTER)
    }

    /// The machine refused this window's credential: pairing again is the
    /// only way back.
    pub fn unpaired(&self) -> bool {
        self.connection
            .error
            .as_deref()
            .is_some_and(is_fatal_refusal_detail)
    }

    /// The link to the current machine as the status ladder draws it: up
    /// is done, coming up is working, down is failed. Every mark of the
    /// link reads this, so its tone never disagrees with its word.
    pub fn link_state(&self) -> phux_design::State {
        use phux_design::State;
        #[cfg(feature = "line2")]
        if let Some(two) = self.two() {
            return two.link_state();
        }
        match self.connection.status {
            _ if self.link_is_up() => State::Done,
            Status::Failed | Status::Closed => State::Failed,
            _ if self.connection.client.is_none() && !self.link.finding => State::Failed,
            _ => State::Working,
        }
    }

    /// Whether a computer is attached, over either protocol.
    pub(crate) fn is_attached(&self) -> bool {
        #[cfg(feature = "line2")]
        if let Some(two) = self.two() {
            return two.is_here();
        }
        self.connection.status == Status::Attached
    }

    /// A word for the current machine's row.
    pub fn link_word(&self) -> &'static str {
        match self.link_state() {
            phux_design::State::Done => "connected",
            phux_design::State::Working if self.reconnecting() => "reconnecting",
            phux_design::State::Working => "connecting",
            _ => "not connected",
        }
    }
}

#[cfg(test)]
mod restore_tests;
