//! A `localhost` link in another machine's pane names that machine, so
//! opening it here forwards its port first (`docs/ssh.md#opening-links`):
//! through this window's own phux connection, on the same port when it is
//! free here, reused by the next click, listed in the palette, and gone with
//! the connection. A sign-in that comes back to a `localhost` port forwards
//! exactly that port.
//!
//! Nothing is dialed to check: a refusal at the far end (a viewer without
//! input, nothing listening) is said from the first connection it stops.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::local_forward::{
    EnsureError, Failure, LocalForwards, LoopbackLink, Port, Report, Stage,
};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::ErrorCode;
use rune::Tx;

use super::{Desk, NoticeKind};
use crate::palette::{Item, Target};

/// What opens once a port is forwarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Open {
    /// The link itself, at the port it got here.
    Link(LoopbackLink),
    /// A sign-in elsewhere that comes back to `back` on this machine: opened
    /// as it is, once `back` here reaches the pane's machine.
    SignIn { url: String, back: u16 },
}

impl Open {
    /// What a link needs forwarded, if anything: the link's own port, or
    /// the one its sign-in comes back to.
    pub(crate) fn asked(url: &str) -> Option<Self> {
        if let Some(link) = LoopbackLink::parse(url) {
            return Some(Self::Link(link));
        }
        let back = LoopbackLink::callback_in(url)?.port();
        Some(Self::SignIn {
            url: url.to_owned(),
            back,
        })
    }

    pub(crate) const fn port(&self) -> u16 {
        match self {
            Self::Link(link) => link.port(),
            Self::SignIn { back, .. } => *back,
        }
    }

    /// A sign-in comes back to exactly its port; a page opens at any.
    const fn wanted(&self) -> Port {
        match self {
            Self::Link(_) => Port::Prefer,
            Self::SignIn { .. } => Port::Same,
        }
    }

    /// The link to open once the port listens here on `local`.
    fn at(&self, local: u16) -> String {
        match self {
            Self::Link(link) => link.opened_at(local),
            Self::SignIn { url, .. } => url.clone(),
        }
    }
}

/// This connection's forwards; replaced with it, which stops them all.
pub struct Forwards {
    running: Option<LocalForwards>,
    /// What running forwards could not carry, in words, from their thread.
    broken: (Sender<String>, Receiver<String>),
}

impl Default for Forwards {
    fn default() -> Self {
        Self {
            running: None,
            broken: channel(),
        }
    }
}

impl Desk {
    /// Forward what `open` needs from `terminal`'s machine, then open it.
    /// True when it opened. A pane on a linked machine behind the server is
    /// out of reach: forwards stop at the server.
    pub(super) fn forward_then(&mut self, terminal: &ResourceId, open: &Open, tx: &mut Tx) -> bool {
        if let Some(host) = terminal.host() {
            let words = format!(
                "That link is on {host}, a machine linked behind {}: its ports can't be \
                 forwarded here, so it wasn't opened.",
                self.machines.label()
            );
            self.say(NoticeKind::Error, words);
            return false;
        }
        let machine = self.machines.label().to_owned();
        let ensured = self.local_forwards().and_then(|forwards| {
            forwards
                .ensure(open.port(), open.wanted())
                .map_err(|error| refusal(&machine, open.port(), &error))
        });
        match ensured {
            Ok(local) => self.open_forwarded(&open.at(local.port()), tx),
            Err(why) => {
                self.say(NoticeKind::Error, why);
                false
            }
        }
    }

    /// The connection's forwards, started on first use.
    fn local_forwards(&mut self) -> Result<&LocalForwards, String> {
        if self.connection.forwards.running.is_none() {
            let started = self.start_forwards()?;
            self.connection.forwards.running = Some(started);
        }
        self.connection
            .forwards
            .running
            .as_ref()
            .ok_or_else(|| "Not connected to a server".to_owned())
    }

    fn start_forwards(&self) -> Result<LocalForwards, String> {
        let client = self
            .connection
            .client
            .as_deref()
            .ok_or("Not connected to a server")?
            .clone();
        let machine = self.machines.label().to_owned();
        let sender = self.connection.forwards.broken.0.clone();
        let waker = self.waker.clone();
        let report: Report = Arc::new(move |failure| {
            let _ = sender.send(broken(&machine, &failure));
            if let Some(waker) = &waker {
                waker();
            }
        });
        LocalForwards::new(client, report)
            .map_err(|err| format!("Couldn't start forwarding ports: {err}"))
    }

    /// Say what running forwards could not carry. True when a notice went up.
    pub(super) fn pump_forwards(&mut self) -> bool {
        let broken: Vec<String> = self.connection.forwards.broken.1.try_iter().collect();
        let changed = !broken.is_empty();
        for why in broken {
            self.say(NoticeKind::Error, why);
        }
        changed
    }

    /// Open a forwarded link. On a phone app it stays in the app: iOS
    /// suspends an app the system browser covers, and the forward with it.
    fn open_forwarded(&mut self, url: &str, tx: &mut Tx) -> bool {
        if let Some(native) = self.native.as_mut() {
            native.in_app_urls.push(url.to_owned());
            return true;
        }
        match tx.open_url(url) {
            Ok(()) => true,
            Err(error) => {
                self.say(NoticeKind::Error, format!("Couldn't open {url}: {error}"));
                false
            }
        }
    }

    /// The palette's rows for the running forwards: each one stops it, and
    /// one more stops them all.
    pub(super) fn forward_items(&self) -> Vec<Item> {
        let Some(running) = &self.connection.forwards.running else {
            return Vec::new();
        };
        let forwards = running.list();
        let machine = self.machines.label();
        let mut items: Vec<Item> = forwards
            .iter()
            .map(|forward| Item {
                title: format!(
                    "Forwarding localhost:{} → {machine}:{}",
                    forward.local.port(),
                    forward.remote.port
                ),
                detail: "stop".to_owned(),
                kind: "forward",
                target: Target::StopForward(forward.local),
            })
            .collect();
        if forwards.len() > 1 {
            items.push(Item {
                title: "Stop all forwards".to_owned(),
                detail: format!("{} ports from {machine}", forwards.len()),
                kind: "forward",
                target: Target::StopForwards,
            });
        }
        items
    }

    /// Hand the forwards one of the connection's events: a reconnect
    /// announces them to the server again, and a forward another client
    /// stopped (`phux forward close`) closes here and is said. True when a
    /// notice went up.
    pub(super) fn forward_event(&mut self, event: &phux_client_runtime::control::Event) -> bool {
        let Some(running) = &self.connection.forwards.running else {
            return false;
        };
        let Some(stopped) = running.handle_event(event) else {
            return false;
        };
        let words = format!(
            "Another client stopped forwarding localhost:{} → {}:{}",
            stopped.local.port(),
            self.machines.label(),
            stopped.remote.port
        );
        self.say(NoticeKind::Info, words);
        true
    }

    /// Stop the forward on `local`, or every one.
    pub(super) fn stop_forward(&mut self, local: Option<SocketAddr>) {
        let Some(running) = &self.connection.forwards.running else {
            return;
        };
        let words = match local {
            Some(local) if running.close(local) => {
                format!("Stopped forwarding localhost:{}", local.port())
            }
            Some(local) => format!("localhost:{} was not being forwarded", local.port()),
            None => {
                running.close_all();
                "Stopped every forward".to_owned()
            }
        };
        self.say(NoticeKind::Info, words);
    }
}

/// Why a forward of `port` from `machine` did not start, in words.
fn refusal(machine: &str, port: u16, error: &EnsureError) -> String {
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

/// Why a connection through a running forward failed, in words.
fn broken(machine: &str, failure: &Failure) -> String {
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
    use phux_client_runtime::local_forward::Remote;

    use super::*;

    #[test]
    fn a_link_or_the_sign_in_it_comes_back_from_names_the_port_to_forward() {
        let link = Open::asked("http://localhost:5173/app?x#y").expect("forwards");
        assert_eq!((link.port(), link.wanted()), (5173, Port::Prefer));
        assert_eq!(link.at(5173), "http://localhost:5173/app?x#y");
        assert_eq!(link.at(50000), "http://localhost:50000/app?x#y");

        let sign_in = "https://id.example/auth?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
        let back = Open::asked(sign_in).expect("forwards");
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
