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
        // A session made on another connection means nothing on this one;
        // `reap` ends it if this server still lists it.
        if (self.bare.as_ref()).is_some_and(|bare| bare.epoch != self.connection.view_epoch) {
            self.end_bare(Exit::Now);
        }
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
            Next::Show => self.bare_state(State::Shown, true),
            Next::Fail => {
                self.say(NoticeKind::Error, "The terminal UI didn’t start.");
                self.end_bare(Exit::Home);
            }
            Next::End(exit) => self.end_bare(exit),
            Next::Unveil => {
                if let State::Leaving { home, .. } = state {
                    let chromeless = false;
                    self.bare_state(State::Leaving { chromeless, home }, false);
                }
            }
            Next::GoHome => {
                self.bare_go_home(client);
            }
            Next::Done => self.bare_done(seen.listed),
        }
        let state = self.bare.as_ref().map(|bare| bare.state);
        matches!(state, Some(State::Leaving { .. }))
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
            self.bare_state(State::Shown, true);
        }
        landing && on_screen
    }

    /// Whether a switch has landed, for the scene that covers it. In: the
    /// terminal UI's pane is on screen with a frame at the size the window
    /// fitted it, so it is never shown at another. Out: the window is back
    /// and the pane it shows has a frame. A switch that was refused, or
    /// left before it happened, has landed too.
    pub(crate) fn bare_settled(&self, entering: bool) -> bool {
        let frame = || {
            let client = self.connection.client.as_ref()?;
            let pane = self.shown_resource()?;
            let frame = client.acquire_view(self.view_of(pane)?)?;
            Some((pane, (frame.cols, frame.rows)))
        };
        let Some(bare) = &self.bare else {
            return entering || frame().is_some();
        };
        if !entering {
            return false;
        }
        match bare.state {
            State::Creating | State::Landing { .. } | State::Leaving { .. } => false,
            State::Shown => frame().is_some_and(|(pane, size)| {
                let fitted = self.pane_area(pane).map(|area| self.metrics().fit(area));
                fitted == Some(size)
            }),
        }
    }
}
