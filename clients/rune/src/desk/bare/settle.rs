//! The bare window's round trip, once a poll: what the window sees of its
//! session ([`Seen`]) decides the next step ([`step`]), which is carried
//! out here.

use phux_client_runtime::Client;
use phux_client_runtime::control::{SessionDescriptor, Topology};

use super::leave::Exit;
use super::{CREATE_MAX, LAND_MAX, LEAVE_MAX, Origin, RETURN_MAX, State};
use crate::desk::{Desk, NoticeKind};

/// The session the connection has selected, as the round trip cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selected {
    /// None the topology lists.
    Nothing,
    /// The bare window's own.
    Bare,
    /// The one it came from.
    Origin,
    /// Any other: the person went there by some other way.
    Other,
}

/// What is on screen, as the round trip cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Screen {
    /// No pane.
    Empty,
    /// The bare session's pane.
    Bare,
    /// A pane of any other session.
    Other,
}

/// What one poll sees of the bare session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Seen {
    /// The topology lists the session.
    pub listed: bool,
    pub screen: Screen,
    pub selected: Selected,
    /// The window no longer waits on the create this round trip submitted:
    /// the person chose something else meanwhile.
    pub orphaned: bool,
    /// Seconds since the state began.
    pub waited: f64,
}

/// What a poll does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    Wait,
    /// The topology named the session for the first time.
    Listed,
    /// Its pane reached the screen.
    Show,
    /// The session never reached the screen: say so, end it, go back.
    Fail,
    End(Exit),
    /// Something else is on screen: the chrome comes back.
    Unveil,
    GoHome,
    Done,
}

pub(super) fn step(state: State, seen: &Seen) -> Next {
    match state {
        State::Creating => creating(seen),
        State::Landing { listed } => landing(listed, seen),
        State::Shown => shown(seen),
        State::Leaving { chromeless, home } => leaving(chromeless, home, seen),
    }
}

fn creating(seen: &Seen) -> Next {
    if seen.orphaned {
        return Next::End(Exit::Stay);
    }
    if seen.waited >= CREATE_MAX {
        return Next::Fail;
    }
    Next::Wait
}

fn landing(listed: bool, seen: &Seen) -> Next {
    if seen.screen == Screen::Bare {
        return Next::Show;
    }
    if seen.selected == Selected::Other {
        return Next::End(Exit::Stay);
    }
    // Listed and no longer: the nested attach exited at once.
    let vanished = listed && !seen.listed;
    if vanished || seen.waited >= LAND_MAX {
        return Next::Fail;
    }
    if seen.listed && !listed {
        return Next::Listed;
    }
    Next::Wait
}

const fn shown(seen: &Seen) -> Next {
    if !seen.listed {
        // The terminal UI detached: its session ended with it.
        return Next::End(Exit::Home);
    }
    if matches!(seen.selected, Selected::Other | Selected::Origin) {
        return Next::End(Exit::Stay);
    }
    Next::Wait
}

/// An ending session is waited for, so the window re-fits the origin only
/// once the nested terminal UI is gone; then the window goes back, and the
/// round trip is over when something else is on screen. Each wait has a
/// deadline, so a session that will not end strands nothing.
fn leaving(chromeless: bool, home: bool, seen: &Seen) -> Next {
    if seen.listed && seen.waited < LEAVE_MAX {
        let unveil = chromeless && seen.screen == Screen::Other;
        return if unveil { Next::Unveil } else { Next::Wait };
    }
    if seen.waited >= LEAVE_MAX + RETURN_MAX {
        return Next::Done;
    }
    if home && seen.selected != Selected::Origin {
        return Next::GoHome;
    }
    if seen.screen == Screen::Other || !home {
        return Next::Done;
    }
    Next::Wait
}

/// The origin's entry in `topology`: by key, and by name only for a server
/// that keys nothing.
pub(super) fn origin_session<'a>(
    topology: &'a Topology,
    origin: &Origin,
) -> Option<&'a SessionDescriptor> {
    origin.key.map_or_else(
        || topology.session_named(&origin.name),
        |key| topology.session_keyed(&key),
    )
}

impl Desk {
    fn bare_seen(&self, client: &Client) -> Option<Seen> {
        let bare = self.bare.as_ref()?;
        let topology = self.connection.topology.as_ref()?;
        let session = bare.key.and_then(|key| topology.session_keyed(&key));
        let origin = origin_session(topology, &bare.origin);
        let selected = (client.selected_session()).and_then(|id| topology.session(id));
        let selected = match selected {
            None => Selected::Nothing,
            Some(at) if session.is_some_and(|bare| bare.id == at.id) => Selected::Bare,
            Some(at) if origin.is_some_and(|origin| origin.id == at.id) => Selected::Origin,
            Some(_) => Selected::Other,
        };
        let screen = match self.shown_resource() {
            None => Screen::Empty,
            Some(pane) if self.is_bare_pane(pane) => Screen::Bare,
            Some(_) => Screen::Other,
        };
        Some(Seen {
            listed: session.is_some(),
            screen,
            selected,
            orphaned: bare.operation.is_some() && self.link.creating != bare.operation,
            waited: self.clock - bare.since,
        })
    }

    /// Carry the round trip on. True while the window is on its way out of
    /// the terminal UI: where it goes next is decided here, not by the
    /// window's usual choice of a session. Runs every poll of an attached
    /// window, and first ends what an earlier run of the app left behind.
    pub(in crate::desk) fn settle_bare(&mut self, client: &Client) -> bool {
        self.bare_reconnected();
        self.reap_bare(client);
        let Some(seen) = self.bare_seen(client) else {
            return false;
        };
        let Some(state) = self.bare.as_ref().map(|bare| bare.state) else {
            return false;
        };
        match step(state, &seen) {
            Next::Wait => {}
            Next::Listed => self.bare_state(State::Landing { listed: true }, false),
            Next::Show => self.bare_show(),
            Next::Fail => self.bare_never_started(Exit::Home),
            Next::End(exit) => self.end_bare(exit),
            Next::Unveil => {
                if let State::Leaving { home, .. } = state {
                    let chromeless = false;
                    self.bare_state(State::Leaving { chromeless, home }, false);
                }
            }
            Next::GoHome => {
                // What it goes back to is drawn with its chrome from its
                // first frame, cover or none.
                if let State::Leaving { home, .. } = state {
                    let chromeless = false;
                    self.bare_state(State::Leaving { chromeless, home }, false);
                }
                self.bare_go_home(client);
            }
            Next::Done => self.bare_done(seen.listed),
        }
        let state = self.bare.as_ref().map(|bare| bare.state);
        matches!(state, Some(State::Leaving { .. }))
    }

    /// The connection came back as another. A session with a key is still
    /// this window's: keys outlive a reconnect, so it is ended and the
    /// window goes back where it came from, as any way out does. A create
    /// still unanswered is not followed across connections.
    fn bare_reconnected(&mut self) {
        let (epoch, clock) = (self.connection.view_epoch, self.clock);
        let Some(bare) = self.bare.as_mut().filter(|bare| bare.epoch != epoch) else {
            return;
        };
        let Some(key) = bare.key else {
            return self.end_bare(Exit::Now);
        };
        bare.epoch = epoch;
        // Panes are numbered anew.
        bare.pane = None;
        if !matches!(bare.state, State::Leaving { .. }) {
            return self.end_bare(Exit::Home);
        }
        // Its kill may have gone down with the old transport.
        bare.since = clock;
        if self.bare_session_id().is_some() {
            self.kill_bare_session(key, true);
        }
    }

    /// A deadline of the round trip passed and no poll of an attached
    /// window acted on it (`settle_bare` runs only for one): the connection
    /// is down, and nothing more can be seen of the session. The window
    /// stops waiting; the session is ended when the connection is back.
    pub(crate) fn expire_bare(&mut self) {
        let Some(bare) = &self.bare else { return };
        let waited = self.clock - bare.since;
        match bare.state {
            State::Creating if waited >= CREATE_MAX => self.bare_never_started(Exit::Now),
            State::Landing { .. } if waited >= LAND_MAX => self.bare_never_started(Exit::Now),
            State::Leaving { .. } if waited >= LEAVE_MAX + RETURN_MAX => self.retire_bare(),
            _ => {}
        }
    }

    fn bare_never_started(&mut self, exit: Exit) {
        self.say(NoticeKind::Error, "The terminal UI didn’t start.");
        self.end_bare(exit);
    }

    /// The terminal UI's pane is the one on screen: remember which.
    fn bare_show(&mut self) {
        let pane = self.shown_resource().cloned();
        self.bare_state(State::Shown, true);
        if let Some(bare) = &mut self.bare {
            bare.pane = pane;
        }
    }

    /// The round trip is over. A session seen gone leaves no record.
    fn bare_done(&mut self, listed: bool) {
        let gone = (self.bare.as_ref())
            .and_then(|bare| bare.key)
            .filter(|_| !listed);
        self.retire_bare();
        if let Some(key) = gone {
            self.forget_bare_made(key);
        }
    }

    /// Move to `state`; `restart` its clock when it is a new wait.
    const fn bare_state(&mut self, state: State, restart: bool) {
        let clock = self.clock;
        if let Some(bare) = &mut self.bare {
            bare.state = state;
            if restart {
                bare.since = clock;
            }
        }
    }

    /// The terminal UI's pane reached the screen this very poll: drop the
    /// chrome now, not a frame later. True when it did.
    pub(crate) fn bare_landed(&mut self) -> bool {
        let landing =
            (self.bare.as_ref()).is_some_and(|bare| matches!(bare.state, State::Landing { .. }));
        let on_screen = (self.shown_resource()).is_some_and(|pane| self.is_bare_pane(pane));
        if landing && on_screen {
            self.bare_show();
        }
        landing && on_screen
    }
}
