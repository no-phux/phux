//! Where a timeline's transcript comes from: the seam the phux server will
//! fill.
//!
//! phux cannot yet ask its server how to reach the OpenCode server behind
//! an agent session; a separate change adds that request. Until then the
//! only way in is a local development override, both variables set:
//! [`URL_VAR`] names the server and [`PASSWORD_VAR`] its password. Without
//! them a pane offers its terminal instead. The client never reads
//! OpenCode's own `service.json`, and it only reads: messages, session info
//! and the event stream, never a write.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender};

use opencode_kit::client::{self, Incoming, Request, Server, Write};
use rune::Waker;

/// The development override's server URL (`http://127.0.0.1:4096`).
pub(crate) const URL_VAR: &str = "PHUX_RUNE_DEV_OPENCODE_URL";
/// The development override's server password.
pub(crate) const PASSWORD_VAR: &str = "PHUX_RUNE_DEV_OPENCODE_PASSWORD";

/// An OpenCode server and its password.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Endpoint {
    url: String,
    password: String,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the password.
        f.debug_struct("Endpoint")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// The development override, when both variables are set and the URL is
    /// an http(s) one. Tests never read the real environment.
    fn dev_override() -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        Self::from_vars(
            std::env::var(URL_VAR).ok(),
            std::env::var(PASSWORD_VAR).ok(),
        )
    }

    fn from_vars(url: Option<String>, password: Option<String>) -> Option<Self> {
        let url = url?.trim().to_owned();
        let password = password?.trim().to_owned();
        let web = url.starts_with("http://") || url.starts_with("https://");
        (web && !password.is_empty()).then_some(Self { url, password })
    }
}

/// How the event stream is doing, for the pane's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Stream {
    #[default]
    Connecting,
    Live,
    Down,
}

struct Conn {
    req: Sender<Request>,
    /// Held so the worker keeps running; nothing is ever sent on it.
    _write: Sender<Write>,
    inbox: Receiver<Incoming>,
}

/// The live connection, once a pane wants one and an endpoint is known.
#[derive(Default)]
pub(crate) struct Live {
    /// The endpoint, once looked for: `Some(None)` when there is none.
    #[allow(clippy::option_option)]
    endpoint: Option<Option<Endpoint>>,
    conn: Option<Conn>,
    pub(super) stream: Stream,
    /// The sessions whose messages and info were asked for.
    asked: HashSet<String>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("endpoint", &self.endpoint)
            .field("connected", &self.conn.is_some())
            .field("stream", &self.stream)
            .finish_non_exhaustive()
    }
}

impl Live {
    /// Whether a connection is open.
    pub(super) const fn connected(&self) -> bool {
        self.conn.is_some()
    }

    /// Whether there is an endpoint to follow sessions on, looking once.
    pub(super) fn available(&mut self) -> bool {
        self.endpoint
            .get_or_insert_with(Endpoint::dev_override)
            .is_some()
    }

    /// Follow session `id`: connect on first use, then read its messages and
    /// info once. False when there is no endpoint.
    pub(super) fn follow(&mut self, id: &str, waker: Option<&Waker>) -> bool {
        if !self.available() {
            return false;
        }
        if self.conn.is_none() {
            let (Some(Some(endpoint)), Some(waker)) = (&self.endpoint, waker) else {
                return false;
            };
            let server = Server::anonymous(&endpoint.url).with_password(&endpoint.password);
            let (req, write, inbox) = client::connect(server, waker.clone());
            self.conn = Some(Conn {
                req,
                _write: write,
                inbox,
            });
        }
        if self.asked.insert(id.to_owned()) {
            self.ask(id);
        }
        true
    }

    fn ask(&self, id: &str) {
        if let Some(conn) = &self.conn {
            let _ = conn.req.send(Request::Session(id.to_owned()));
            let _ = conn.req.send(Request::Info(id.to_owned()));
        }
    }

    /// What arrived since the last drain. A stream that came back asks for
    /// every followed session again: anything may have changed in the gap.
    pub(super) fn drain(&mut self) -> Vec<Incoming> {
        let Some(conn) = &self.conn else {
            return Vec::new();
        };
        let heard: Vec<Incoming> = conn.inbox.try_iter().collect();
        for m in &heard {
            match m {
                Incoming::Opened => self.stream = Stream::Live,
                Incoming::Reconnected => {
                    self.stream = Stream::Live;
                    self.asked.iter().for_each(|id| self.ask(id));
                }
                Incoming::StreamDown(_) | Incoming::Unanswered(_) => self.stream = Stream::Down,
                _ => {}
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_needs_a_web_url_and_a_password() {
        let some = |s: &str| Some(s.to_owned());
        let endpoint = Endpoint::from_vars(some(" http://127.0.0.1:4096 "), some("pw"));
        assert_eq!(
            endpoint,
            Some(Endpoint {
                url: "http://127.0.0.1:4096".into(),
                password: "pw".into()
            })
        );
        assert!(
            !format!("{endpoint:?}").contains("pw"),
            "never the password"
        );
        for (url, password) in [
            (None, some("pw")),
            (some("http://127.0.0.1:4096"), None),
            (some("http://127.0.0.1:4096"), some("  ")),
            (some("file:///tmp/sock"), some("pw")),
        ] {
            assert_eq!(Endpoint::from_vars(url, password), None);
        }
    }

    #[test]
    fn without_an_endpoint_nothing_connects() {
        let mut live = Live {
            endpoint: Some(None),
            ..Live::default()
        };
        assert!(!live.follow("ses_1", None));
        assert!(live.conn.is_none());
        assert!(live.drain().is_empty());
    }
}
