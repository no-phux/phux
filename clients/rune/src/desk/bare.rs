//! The bare window: one pane with the terminal UI in it and none of the
//! window's chrome.
//!
//! Its command starts a session of its own whose only pane runs
//! `phux attach` back into the session the window was showing. The terminal
//! UI drives the real session; its pane lives apart, so it never draws
//! itself. Detaching ends the session, and the window goes back where it was.
//!
//! The round trip is a state machine ([`State`]): the session is being made,
//! made but not shown, shown, or being ended. The window loses its chrome
//! only while the pane it shows is that session's. Every way out ends the
//! session by key (`leave::Desk::end_bare`), and one this app could not end
//! is ended the next time it connects (`reap`).

use std::cell::Cell;

use phux_client_runtime::control::Topology;
use phux_protocol::ids::{OperationId, ResourceId, SessionKey};

use super::Desk;

mod cover;
mod enter;
mod leave;
mod owner;
mod pending;
mod reap;
mod settle;

/// The most creates left unanswered that are remembered to be ended.
const DOOMED_MAX: usize = 8;

/// What the bare window keeps beside the round trip in flight. It lives in
/// the scenes feature's state (`Scenes::bare`), which already follows it.
#[derive(Debug, Default)]
pub(crate) struct Aside {
    /// The height of the band the chrome-less window keeps for the traffic
    /// lights, as the last view build measured it: the window less this is
    /// the terminal UI's pane.
    band: Cell<f32>,
    /// The connection whose leftover sessions were ended (`reap`): the
    /// client's number, and its transport's.
    reaped: Option<(u64, u64)>,
    /// When, on the app clock, to look for leftovers again: a create went
    /// unanswered and is by then too old to be answered (`pending`).
    reap_at: Option<f64>,
    /// Creates the window stopped waiting for: each one's session is ended,
    /// by key, when its answer names it.
    doomed: Vec<OperationId>,
    /// Whether the last poll saw the window without its chrome.
    chromeless: bool,
    /// When, on the app clock, the last round trip ended.
    home_at: Option<f64>,
}

impl Aside {
    /// Note the band the chrome-less window would draw now.
    pub(crate) fn measure_band(&self, band: f32) {
        self.band.set(band);
    }

    /// Note whether the window is drawn without chrome now; what the last
    /// poll saw, so a change builds the view again.
    pub(crate) const fn drew(&mut self, chromeless: bool) -> bool {
        std::mem::replace(&mut self.chromeless, chromeless)
    }

    fn doom(&mut self, operation: OperationId) {
        if self.doomed.len() == DOOMED_MAX {
            self.doomed.remove(0);
        }
        self.doomed.push(operation);
    }

    /// Whether `operation` was doomed, forgetting it.
    fn take_doomed(&mut self, operation: OperationId) -> bool {
        let at = self.doomed.iter().position(|doomed| *doomed == operation);
        at.map(|at| self.doomed.remove(at)).is_some()
    }
}

/// Seconds a create may go unanswered before the window stops waiting for
/// it; its session is ended when the answer does come.
const CREATE_MAX: f64 = 4.0;
/// Seconds a session that was made may take to reach the screen.
const LAND_MAX: f64 = 3.0;
/// Seconds an ended session may stay listed before the window goes back
/// anyway, and then how long it may take to show what it went back to.
const LEAVE_MAX: f64 = 1.5;
const RETURN_MAX: f64 = 1.5;

/// The session the window was showing, to go back to: by key, so a rename
/// made from inside the terminal UI changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    name: String,
    key: Option<SessionKey>,
    /// The pane the window was showing there; its tab and zoom follow it.
    pane: Option<ResourceId>,
}

/// Where the round trip has got to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum State {
    /// The create is submitted and unanswered. Leaving now forgets the
    /// round trip and ends the session when its create answers (`Aside`).
    Creating,
    /// The session exists; the window does not show its pane yet. `listed`
    /// once the topology has named it: one that then vanishes ended itself.
    Landing { listed: bool },
    /// Its pane is the one on screen, without chrome.
    Shown,
    /// Being ended. `chromeless` while the window still stands where the
    /// terminal UI was; `home` when it is to go back to the origin, not
    /// where the person has already gone.
    Leaving { chromeless: bool, home: bool },
}

/// The bare window's session, and the one it attaches.
#[derive(Debug, Clone, PartialEq)]
pub struct Bare {
    pub session: String,
    pub(super) key: Option<SessionKey>,
    origin: Origin,
    state: State,
    /// The app clock when `state` began.
    since: f64,
    /// The create this window submitted for it.
    operation: Option<OperationId>,
    /// The connection it was last seen on. Its key outlives a reconnect;
    /// a create still unanswered does not.
    epoch: u64,
    /// Its pane, once it reached the screen: still the terminal UI's when
    /// the topology has stopped listing its session.
    pane: Option<ResourceId>,
}

impl Bare {
    /// A bare window already showing `session`, attached to `origin`.
    #[cfg(test)]
    pub(crate) fn test(session: &str, origin: &str) -> Self {
        Self {
            session: session.to_owned(),
            key: None,
            origin: Origin {
                name: origin.to_owned(),
                key: None,
                pane: None,
            },
            state: State::Shown,
            since: 0.0,
            operation: None,
            epoch: 0,
            pane: None,
        }
    }

    /// One whose session is still being made: the window shows `origin`.
    #[cfg(test)]
    pub(crate) fn test_creating(session: &str, origin: &str) -> Self {
        Self {
            state: State::Creating,
            ..Self::test(session, origin)
        }
    }
}

/// Runs on the pane's host, where Rune's own lookup can't reach: a GUI app's
/// `PATH` is minimal, so the usual install locations come first. The pane is
/// this server's own, so attaching to it is nesting by intent.
const SCRIPT: &str = r#"export PHUX_ALLOW_NESTED=1
for p in "$1" "$HOME/.local/bin/phux" /opt/homebrew/bin/phux /usr/local/bin/phux "$HOME/.cargo/bin/phux"; do
  [ -n "$p" ] && [ -x "$p" ] && exec "$p" attach "$2"
done
exec phux attach "$2""#;

/// The pane's argv: the terminal UI attached to `origin`, trying `phux`
/// (this window's CLI, when the pane runs on this computer) first.
pub(super) fn command(phux: Option<&str>, origin: &str) -> Vec<String> {
    let argv = [
        "/bin/sh",
        "-c",
        SCRIPT,
        "phux-bare",
        phux.unwrap_or(""),
        origin,
    ];
    argv.map(str::to_owned).to_vec()
}

/// `stem`, or the first `stem-N` no session has.
fn unused_name(topology: Option<&Topology>, stem: &str) -> String {
    let taken = |name: &str| topology.is_some_and(|t| t.session_named(name).is_some());
    if !taken(stem) {
        return stem.to_owned();
    }
    // One more candidate than there are sessions: one of them is free.
    let sessions = topology.map_or(0, |t| t.sessions.len());
    (2..=sessions + 2)
        .map(|n| format!("{stem}-{n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| stem.to_owned())
}

/// The saved name of the scene the window cuts over with.
const SCENE_PREF: &str = "bare_scene";

impl Desk {
    /// Into the bare window, or back out of it, behind the chosen scene:
    /// the window is covered, switched, and shown again. With no scene it
    /// happens at once, and a press that switches nothing plays none: a
    /// leave while the session is still being made only marks it to end.
    pub fn toggle_bare(&mut self) {
        self.toggle_bare_at(self.clock);
    }

    /// [`Self::toggle_bare`] at `clock`, the time now: a handler may run
    /// with no poll since the window last drew, and the round trip's
    /// deadlines are counted from when it began, not from that poll.
    pub fn toggle_bare_at(&mut self, clock: f64) {
        self.clock = self.clock.max(clock);
        let state = self.bare.as_ref().map(|bare| bare.state);
        let entering = match state {
            None => true,
            Some(State::Shown) => false,
            Some(State::Creating | State::Landing { .. }) => return self.leave_bare(),
            Some(State::Leaving { .. }) => return,
        };
        if self.features.scenes.cutting() || (entering && !self.can_enter_bare()) {
            return;
        }
        let scene = self.bare_scene();
        let plays = self.phone.is_none() && self.connection.client.is_some();
        if !(plays
            && self
                .features
                .scenes
                .cover(scene.as_deref(), entering, self.clock))
        {
            self.switch_bare();
        }
    }

    /// The switch itself, with nothing drawn over it.
    pub(crate) fn switch_bare(&mut self) {
        if self.bare.is_some() {
            self.leave_bare();
        } else {
            self.enter_bare();
        }
    }

    /// The scene the person chose for the cut, by name, if they chose one.
    pub(crate) fn bare_scene(&self) -> Option<String> {
        self.prefs.get::<String>(SCENE_PREF)
    }

    /// Keep `name` as the scene the cut plays.
    pub(crate) fn choose_bare_scene(&mut self, name: &str) {
        let _ = self.prefs.set(SCENE_PREF, name);
    }

    /// Whether the window is drawn without its chrome: the pane it shows is
    /// the terminal UI's, or was a moment ago and what replaces it has not
    /// landed. Never while the session is only being made, when the window
    /// still shows the session it is about to leave.
    pub(crate) const fn bare_chromeless(&self) -> bool {
        matches!(
            &self.bare,
            Some(Bare {
                state: State::Shown
                    | State::Leaving {
                        chromeless: true,
                        ..
                    },
                ..
            })
        )
    }

    /// Whether the terminal UI's pane is the one on screen.
    pub(crate) fn bare_shown(&self) -> bool {
        (self.bare.as_ref()).is_some_and(|bare| bare.state == State::Shown)
    }

    /// Whether the round trip waits on something a deadline bounds, so the
    /// window must be polled though nothing arrives.
    pub(crate) fn bare_waiting(&self) -> bool {
        (self.bare.as_ref()).is_some_and(|bare| bare.state != State::Shown)
    }

    /// Seconds until the round trip's next deadline, when it waits on one:
    /// the window must be polled then though nothing arrives.
    pub(crate) fn bare_deadline(&self) -> Option<f64> {
        let bare = self.bare.as_ref()?;
        let waited = self.clock - bare.since;
        let limit = match bare.state {
            State::Creating => CREATE_MAX,
            State::Landing { .. } => LAND_MAX,
            State::Shown => return None,
            State::Leaving { .. } if waited < LEAVE_MAX => LEAVE_MAX,
            State::Leaving { .. } => LEAVE_MAX + RETURN_MAX,
        };
        Some(limit - waited)
    }

    /// Seconds until the bare window next needs a poll nothing else will
    /// bring: a deadline of its round trip, or a second look for a session
    /// an unanswered create left. None while it waits on nothing.
    pub(crate) fn bare_wake(&self) -> Option<f64> {
        let again = self.features.scenes.bare.reap_at.map(|at| at - self.clock);
        // One already due runs with the next poll of an attached window.
        let again = again.filter(|left| *left > 0.0);
        match (self.bare_deadline(), again) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Whether `key` is a bare window's own session, this window's or one
    /// this app made and is still ending: never the window's home, which
    /// is where a reconnect returns.
    pub(super) fn is_bare_session(&self, key: Option<SessionKey>) -> bool {
        let Some(key) = key else { return false };
        self.bare.as_ref().is_some_and(|bare| bare.key == Some(key)) || reap::ours(&key)
    }

    /// The live id of the bare session, while the topology lists it.
    fn bare_session_id(&self) -> Option<u32> {
        let key = self.bare.as_ref()?.key?;
        Some(self.connection.topology.as_ref()?.session_keyed(&key)?.id)
    }

    /// Whether `terminal` is the terminal UI's own pane: the one it landed
    /// on, or any pane of its session while the topology lists it.
    fn is_bare_pane(&self, terminal: &ResourceId) -> bool {
        let landed = (self.bare.as_ref()).and_then(|bare| bare.pane.as_ref());
        if landed == Some(terminal) {
            return true;
        }
        let session = self.bare_session_id();
        session.is_some()
            && (self.connection.topology.as_ref())
                .and_then(|topology| super::view_intent::resource_session(topology, terminal))
                == session
    }

    /// Whether `terminal`'s size is not to be sent now. While the session
    /// is being made the nested terminal UI is about to size the origin's
    /// panes itself, so only its own pane is fitted; while it is being ended
    /// a resize of its pane would have it size them all once more, and the
    /// origin's wait until the window is back. Each state has a deadline, so
    /// a fit is held for seconds at most.
    pub(super) fn bare_holds_fit(&self, terminal: &ResourceId) -> bool {
        match self.bare.as_ref().map(|bare| bare.state) {
            Some(State::Creating | State::Landing { .. }) => !self.is_bare_pane(terminal),
            Some(State::Leaving { .. }) => true,
            Some(State::Shown) | None => false,
        }
    }
}

#[cfg(test)]
mod tests;
