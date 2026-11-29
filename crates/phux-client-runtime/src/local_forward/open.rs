//! Opening a link from a pane on another machine (`docs/ssh.md#opening-links`).
//!
//! Which port it needs forwarded first, which local port that may take, the
//! link to open once it is, and every refusal in the words a client shows.
//! Rune and the phone apps decide with this alone, so a tapped link means
//! the same thing in each.

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::ErrorCode;

use super::{EnsureError, Failure, LocalForwards, LoopbackLink, Port, Stage};
use crate::control::forward::ForwardError;

/// What opens once a port is forwarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// The link itself, at the port it got here.
    Link(LoopbackLink),
    /// A sign-in elsewhere that comes back to `back` on this machine: opened
    /// as it is, once `back` here reaches the pane's machine.
    SignIn {
        /// The sign-in link, opened unchanged.
        url: String,
        /// The `localhost` port it comes back to.
        back: u16,
    },
}

impl Open {
    /// What `url`, in a pane on another machine, needs forwarded before it
    /// opens here: the link's own port, or the one its sign-in comes back
    /// to. `None` opens it as it is.
    #[must_use]
    pub fn asked(url: &str) -> Option<Self> {
        if let Some(link) = LoopbackLink::parse(url) {
            return Some(Self::Link(link));
        }
        let back = LoopbackLink::callback_in(url)?.port();
        Some(Self::SignIn {
            url: url.to_owned(),
            back,
        })
    }

    /// The port forwarded from the pane's machine.
    #[must_use]
    pub const fn port(&self) -> u16 {
        match self {
            Self::Link(link) => link.port(),
            Self::SignIn { back, .. } => *back,
        }
    }

    /// A sign-in comes back to exactly its port; a page opens at any.
    #[must_use]
    pub const fn wanted(&self) -> Port {
        match self {
            Self::Link(_) => Port::Prefer,
            Self::SignIn { .. } => Port::Same,
        }
    }

    /// The link to open once the port listens here on `local`.
    #[must_use]
    pub fn at(&self, local: u16) -> String {
        match self {
            Self::Link(link) => link.opened_at(local),
            Self::SignIn { url, .. } => url.clone(),
        }
    }

    /// Forward the port through `forwards`, from the server on `machine`,
    /// and say what to open here.
    ///
    /// # Errors
    /// Why it was not forwarded, in words for a notice ([`refusal`]).
    pub fn forward(&self, forwards: &LocalForwards, machine: &str) -> Result<String, String> {
        forwards
            .ensure(self.port(), self.wanted())
            .map(|local| self.at(local.port()))
            .map_err(|error| refusal(machine, self.port(), &error))
    }
}

/// Why a link in `terminal`'s pane can't be forwarded from the server on
/// `machine`, in words: the pane is on a machine linked behind it, and
/// forwards stop at the server. `None` when it can be.
#[must_use]
pub fn out_of_reach(terminal: &ResourceId, machine: &str) -> Option<String> {
    let host = terminal.host()?;
    Some(format!(
        "That link is on {host}, a machine linked behind {machine}: its ports can't be \
         forwarded here, so it wasn't opened."
    ))
}

/// Why a forward of `port` from `machine` did not start, in words.
#[must_use]
pub fn refusal(machine: &str, port: u16, error: &EnsureError) -> String {
    let target = format!("localhost:{port} on {machine}");
    match error {
        EnsureError::Forward(ForwardError::Unsupported) => format!(
            "{machine} doesn't forward ports, so {target} wasn't opened here: upgrade phux \
             there, or set [forward] tcp = true in its config."
        ),
        EnsureError::Forward(ForwardError::NotConnected | ForwardError::Disconnected) => {
            format!("Not connected to {machine}, so {target} wasn't opened here.")
        }
        EnsureError::Forward(error) => format!("Couldn't forward {target}: {error}"),
        EnsureError::PortTaken(port) => format!(
            "Port {port} is in use on this machine, so the sign-in can't come back to it \
             from {machine}. Free it and try again."
        ),
        EnsureError::Listen(why) => format!("Couldn't forward {target}: {why}"),
    }
}

/// Why a connection through a running forward from `machine` failed, in
/// words.
#[must_use]
pub fn broken(machine: &str, failure: &Failure) -> String {
    let target = format!("localhost:{} on {machine}", failure.remote.port);
    let error = &failure.error;
    match (failure.stage, error) {
        (
            Stage::Open,
            ForwardError::Refused {
                code: ErrorCode::PermissionDenied,
                ..
            },
        ) => format!(
            "{machine} doesn't let this connection forward ports (that needs input), so \
             {target} can't be reached from here."
        ),
        (Stage::Open, _) => format!("Couldn't reach {target}: {error}"),
        (Stage::Accept, _) => {
            format!("The forward to {target} couldn't take a connection: {error}")
        }
        (Stage::Relay, _) => format!("A connection to {target} broke: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Remote;
    use super::*;

    #[test]
    fn a_link_or_the_sign_in_it_comes_back_from_names_the_port_to_forward() {
        let link = Open::asked("http://localhost:5173/app?x#y").unwrap();
        assert_eq!((link.port(), link.wanted()), (5173, Port::Prefer));
        assert_eq!(link.at(5173), "http://localhost:5173/app?x#y");
        assert_eq!(link.at(50000), "http://localhost:50000/app?x#y");

        let sign_in = "https://id.example/auth?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
        let back = Open::asked(sign_in).unwrap();
        assert_eq!((back.port(), back.wanted()), (8085, Port::Same));
        assert_eq!(back.at(8085), sign_in);

        assert_eq!(Open::asked("https://phux.sh/"), None);
        assert_eq!(
            Open::asked("https://search.example/?q=http://localhost:6379"),
            None
        );
        assert_eq!(Open::asked("http://me@localhost:3000/"), None);
    }

    #[test]
    fn a_linked_machines_pane_is_out_of_reach() {
        assert_eq!(out_of_reach(&ResourceId::local(1), "mini"), None);
        let behind = out_of_reach(&ResourceId::satellite("box:2222", 1), "mini").unwrap();
        assert!(behind.starts_with("That link is on box:2222"), "{behind}");
        assert!(behind.contains("linked behind mini"), "{behind}");
    }

    #[test]
    fn a_refusal_says_what_would_let_it_through() {
        let says = |error| refusal("mini", 5173, &error);
        assert!(says(EnsureError::Forward(ForwardError::Unsupported)).contains("[forward] tcp"));
        assert!(
            says(EnsureError::Forward(ForwardError::NotConnected)).starts_with("Not connected")
        );
        assert!(says(EnsureError::PortTaken(8085)).starts_with("Port 8085 is in use"));
        let denied = Failure {
            remote: Remote::loopback(5173),
            stage: Stage::Open,
            error: ForwardError::Refused {
                code: ErrorCode::PermissionDenied,
                message: "no".to_owned(),
            },
        };
        assert!(broken("mini", &denied).contains("doesn't let this connection"));
        let nothing = Failure {
            error: ForwardError::Refused {
                code: ErrorCode::Unavailable,
                message: "could not connect to localhost:5173: refused".to_owned(),
            },
            ..denied
        };
        assert_eq!(
            broken("mini", &nothing),
            "Couldn't reach localhost:5173 on mini: could not connect to localhost:5173: refused"
        );
    }
}
