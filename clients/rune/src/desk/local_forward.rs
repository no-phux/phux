//! A `localhost` link in another machine's pane names that machine, so
//! opening it here forwards its port first (`docs/ssh.md#opening-links`):
//! through this window's own phux connection, on the same port when it is
//! free here, reused by the next click, listed in the palette, and gone with
//! the connection.
//!
//! The forward is asked for off the main thread: the server is asked to
//! reach the port before anything listens here, so a refusal reads as a
//! notice instead of a page that never loads.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::local_forward::{Failure, LocalForwards, LoopbackLink, Report, Stage};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::ErrorCode;
use rune::Tx;

use super::{Desk, NoticeKind, worker};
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
    /// What a link asked to be opened needs forwarded, if anything: the
    /// link's own port, or the one its sign-in comes back to.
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

    /// The link to open once the port listens here on `local`, or why it
    /// is not opened.
    fn at(&self, local: u16) -> Result<String, String> {
        match self {
            Self::Link(link) => Ok(link.opened_at(local)),
            Self::SignIn { url, back } if *back == local => Ok(url.clone()),
            Self::SignIn { back, .. } => Err(format!(
                "Port {back} is in use on this machine, so the sign-in can't come back \
                 to it. Free it and try again."
            )),
        }
    }
}

/// A forward asked for, answered on the main thread.
enum Due {
    Ready {
        open: Open,
        /// The open-url question this answers, if one asked.
        asked: Option<(ResourceId, u64)>,
        local: Result<SocketAddr, ForwardError>,
    },
    /// A connection a running forward could not carry.
    Broken(String),
}

/// This connection's forwards; replaced with it, which stops them all.
pub struct Forwards {
    running: Option<Arc<LocalForwards>>,
    due: (Sender<Due>, Receiver<Due>),
}

impl Default for Forwards {
    fn default() -> Self {
        Self {
            running: None,
            due: channel(),
        }
    }
}

impl Desk {
    /// Open `link` from `terminal`, a pane on another machine. A pane on a
    /// linked machine behind the server is out of reach: forwards stop at
    /// the server.
    pub(super) fn forward_link(&mut self, terminal: &ResourceId, link: LoopbackLink) {
        if let Some(host) = terminal.host() {
            let words = format!(
                "{} is on {host}, a machine linked behind {}: its ports can't be forwarded \
                 here, so it wasn't opened.",
                link.as_str(),
                self.machines.label()
            );
            self.say(NoticeKind::Error, words);
            return;
        }
        self.forward_then(Open::Link(link), None);
    }

    /// Forward what `open` needs, then open it; `asked` hears whether it
    /// was.
    pub(super) fn forward_then(&mut self, open: Open, asked: Option<(ResourceId, u64)>) {
        let Some(forwards) = self.local_forwards() else {
            self.say(NoticeKind::Error, "Not connected to a server");
            self.answer_forwarded(asked, false);
            return;
        };
        let sender = self.connection.forwards.due.0.clone();
        worker::spawn(sender, self.waker.clone(), move |send| {
            let local = pollster::block_on(forwards.ensure(open.port()));
            send(Due::Ready { open, asked, local });
        });
    }

    /// The connection's forwards, started on first use.
    fn local_forwards(&mut self) -> Option<Arc<LocalForwards>> {
        if let Some(running) = &self.connection.forwards.running {
            return Some(Arc::clone(running));
        }
        let client = self.connection.client.as_deref()?.clone();
        let machine = self.machines.label().to_owned();
        let (sender, waker) = (self.connection.forwards.due.0.clone(), self.waker.clone());
        let report: Report = Arc::new(move |failure| {
            let _ = sender.send(Due::Broken(broken(&machine, &failure)));
            if let Some(waker) = &waker {
                waker();
            }
        });
        let started = LocalForwards::new(client, report);
        let running = Arc::new(started.ok()?);
        self.connection.forwards.running = Some(Arc::clone(&running));
        Some(running)
    }

    /// Open what each finished forward was for. True when a notice went up.
    pub(super) fn pump_forwards(&mut self, tx: &mut Tx) -> bool {
        let due: Vec<Due> = self.connection.forwards.due.1.try_iter().collect();
        let changed = !due.is_empty();
        for due in due {
            self.settle(due, tx);
        }
        changed
    }

    fn settle(&mut self, due: Due, tx: &mut Tx) {
        match due {
            Due::Ready { open, asked, local } => self.forwarded(&open, asked, local, tx),
            Due::Broken(why) => self.say(NoticeKind::Error, why),
        }
    }

    /// Wait for the next forward's answer, and act on it.
    #[cfg(test)]
    pub(super) fn settle_next_forward(&mut self, tx: &mut Tx) {
        let wait = std::time::Duration::from_secs(10);
        let due = self.connection.forwards.due.1.recv_timeout(wait);
        self.settle(due.expect("a forward's answer"), tx);
    }

    fn forwarded(
        &mut self,
        open: &Open,
        asked: Option<(ResourceId, u64)>,
        local: Result<SocketAddr, ForwardError>,
        tx: &mut Tx,
    ) {
        let url = local
            .map_err(|error| refusal(self.machines.label(), open.port(), &error))
            .and_then(|local| open.at(local.port()));
        let opened = match url {
            Ok(url) => self.open_forwarded(&url, tx),
            Err(why) => {
                self.say(NoticeKind::Error, why);
                false
            }
        };
        self.answer_forwarded(asked, opened);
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

    fn answer_forwarded(&self, asked: Option<(ResourceId, u64)>, opened: bool) {
        if let (Some((terminal, id)), Some(client)) = (asked, &self.connection.client) {
            client.open_url_reply(&terminal, id, opened);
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

    /// Stop the forward on `local`, or every one.
    pub(super) fn stop_forward(&mut self, local: Option<SocketAddr>) {
        let Some(running) = &self.connection.forwards.running else {
            return;
        };
        match local {
            Some(local) => {
                running.close(local);
                self.say(
                    NoticeKind::Info,
                    format!("Stopped forwarding localhost:{}", local.port()),
                );
            }
            None => {
                running.close_all();
                self.say(NoticeKind::Info, "Stopped every forward");
            }
        }
    }
}

/// Why a forward of `port` from `machine` did not start, in words.
fn refusal(machine: &str, port: u16, error: &ForwardError) -> String {
    let target = format!("localhost:{port} on {machine}");
    match error {
        ForwardError::Unsupported => format!(
            "{machine} doesn't forward ports, so {target} wasn't opened here: upgrade phux \
             there, or set [forward] tcp = true in its config."
        ),
        ForwardError::Refused {
            code: ErrorCode::PermissionDenied,
            ..
        } => format!(
            "{machine} doesn't let this connection forward ports (that needs input), so \
             {target} wasn't opened here."
        ),
        ForwardError::Refused { message, .. } => {
            format!("Couldn't reach {target}: {message}")
        }
        ForwardError::NotConnected | ForwardError::Disconnected => {
            format!("Not connected to {machine}, so {target} wasn't opened here.")
        }
        ForwardError::Local(why) => {
            format!("Couldn't listen on this machine for {target}: {why}")
        }
        ForwardError::Invalid => format!("{target} can't be forwarded."),
    }
}

/// Why a connection through a running forward failed, in words.
fn broken(machine: &str, failure: &Failure) -> String {
    let target = format!("localhost:{} on {machine}", failure.remote.port);
    let error = &failure.error;
    match failure.stage {
        Stage::Accept => format!("The forward to {target} couldn't take a connection: {error}"),
        Stage::Open => format!("Couldn't reach {target}: {error}"),
        Stage::Relay => format!("A connection to {target} broke: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Resolved;

    fn desk() -> Desk {
        Desk::with_preferences(
            &Resolved::offline("forwards"),
            None,
            rune::prefs::Prefs::memory(),
        )
    }

    #[test]
    fn a_link_or_the_sign_in_it_comes_back_from_names_the_port_to_forward() {
        let link = Open::asked("http://localhost:5173/app?x#y").expect("forwards");
        assert_eq!(link.port(), 5173);
        assert_eq!(
            link.at(5173),
            Ok("http://localhost:5173/app?x#y".to_owned())
        );
        assert_eq!(
            link.at(50000),
            Ok("http://localhost:50000/app?x#y".to_owned())
        );

        let sign_in = "https://id.example/auth?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
        let back = Open::asked(sign_in).expect("forwards");
        assert_eq!(back.port(), 8085);
        assert_eq!(back.at(8085), Ok(sign_in.to_owned()));
        assert!(back.at(50000).is_err(), "it would come back to nothing");

        assert_eq!(Open::asked("https://phux.sh/"), None);
        assert_eq!(Open::asked("http://me@localhost:3000/"), None);
    }

    #[test]
    fn a_refusal_says_what_would_let_it_through() {
        let says = |error| refusal("mini", 5173, &error);
        assert!(says(ForwardError::Unsupported).contains("[forward] tcp = true"));
        let denied = ForwardError::Refused {
            code: ErrorCode::PermissionDenied,
            message: "no".to_owned(),
        };
        assert!(says(denied).contains("doesn't let this connection"));
        let nothing = ForwardError::Refused {
            code: ErrorCode::Unavailable,
            message: "could not connect to localhost:5173: refused".to_owned(),
        };
        assert_eq!(
            says(nothing),
            "Couldn't reach localhost:5173 on mini: could not connect to localhost:5173: refused"
        );
        assert!(says(ForwardError::NotConnected).starts_with("Not connected to mini"));
    }

    #[test]
    fn a_linked_machines_pane_is_not_forwarded() {
        let mut desk = desk();
        desk.machines.current = Some("mini".to_owned());
        let satellite = ResourceId::satellite("box:2222", 1);
        let link = LoopbackLink::parse("http://localhost:3000/").expect("loopback");
        desk.forward_link(&satellite, link);
        let notice = desk.notice.as_ref().map(|notice| notice.text.as_str());
        assert!(
            notice.is_some_and(|text| text.contains("linked behind mini")),
            "{notice:?}"
        );
        assert!(desk.connection.forwards.running.is_none());
    }

    #[test]
    fn without_a_connection_nothing_is_forwarded() {
        let mut desk = desk();
        desk.machines.current = Some("mini".to_owned());
        let link = LoopbackLink::parse("http://localhost:3000/").expect("loopback");
        desk.forward_link(&ResourceId::local(1), link);
        let notice = desk.notice.as_ref().map(|notice| notice.text.as_str());
        assert_eq!(notice, Some("Not connected to a server"));
        assert!(desk.forward_items().is_empty());
    }
}
