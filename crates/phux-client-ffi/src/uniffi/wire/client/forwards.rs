//! A tapped `localhost` link means the server's machine
//! (`docs/ssh.md#opening-links`).
//!
//! Its port is forwarded over this client's connection before the app opens
//! it. Every decision is `phux_client_runtime::local_forward`'s, the one Rune
//! makes: which links forward, which port they take, what opens, and every
//! refusal's words. This layer owns the forwards' lifetime and lowers their
//! reports.

use std::collections::VecDeque;

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::local_forward::open::{broken, out_of_reach, refusal};
use phux_client_runtime::local_forward::{EnsureError, Failure, LocalForwards, Open, Report};

use super::*;

/// The most failures held for `take_forward_failures`; older ones go first.
const FAILURES_HELD: usize = 32;

/// What to do with a tapped link.
#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum WireLinkOpening {
    /// Its port is forwarded: open `url`, on this device, in the app's own
    /// browser (a system browser that covers the app suspends it, and the
    /// forward with it).
    Open { url: String },
    /// Not a link to the server's machine: open it as any other link.
    NotLoopback,
    /// It names the server's machine but could not be forwarded: show
    /// `message` and open nothing.
    Refused { message: String },
}

/// One running forward.
#[derive(uniffi::Record, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireForward {
    /// Where it listens on this device (`127.0.0.1`, and `[::1]` when it
    /// can); `stop_forward` takes it.
    pub local_port: u16,
    /// The port it reaches on the server's own loopback.
    pub remote_port: u16,
}

/// A connection a running forward could not carry: nothing listening there,
/// no `input` grant, a broken relay.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct WireForwardFailure {
    /// The port on the server's loopback it was carried to.
    pub remote_port: u16,
    /// Why, in words for a notice.
    pub message: String,
}

/// This client's forwards and what they could not carry.
#[derive(Default)]
pub(super) struct Forwarding {
    /// Started by the first forwarded link, stopped by `stop_connection`
    /// and by dropping the client.
    running: Mutex<Option<LocalForwards>>,
    /// Shared with the forwards' thread, which reports into it.
    failures: Arc<Mutex<VecDeque<Failure>>>,
    /// What notices call the server's machine; unset, the endpoint's host.
    machine: Mutex<Option<String>>,
}

impl Forwarding {
    /// Stop every forward, closing what each carries.
    pub(super) fn stop(&self) {
        let stopped = self.running.lock().unwrap().take();
        drop(stopped);
    }
}

#[uniffi::export]
impl RemoteClient {
    /// What to do with `url`, tapped in `terminal_id`'s pane. A link to the
    /// server's machine (`localhost`, `*.localhost`, `127.0.0.0/8`, `[::1]`,
    /// `0.0.0.0`, `[::]`, over `http` or `https`) has its port forwarded
    /// here first, on the same number when it is free on this device; so
    /// does a sign-in whose `redirect_uri` comes back to a `localhost` port,
    /// on exactly that number. The next tap reuses the forward. Blocks only
    /// to bind a local port.
    pub fn open_link(&self, terminal_id: String, url: String) -> WireLinkOpening {
        let Some(open) = Open::asked(&url) else {
            return WireLinkOpening::NotLoopback;
        };
        let opened = id::parse(&terminal_id)
            .ok_or_else(|| "That link's pane isn't known here, so it wasn't opened.".to_owned())
            .and_then(|terminal| self.forward(&terminal, &open));
        match opened {
            Ok(url) => WireLinkOpening::Open { url },
            Err(message) => WireLinkOpening::Refused { message },
        }
    }

    /// Every running forward, oldest first.
    pub fn list_forwards(&self) -> Vec<WireForward> {
        let running = self.forwarding.running.lock().unwrap();
        let Some(forwards) = running.as_ref() else {
            return Vec::new();
        };
        forwards
            .list()
            .into_iter()
            .map(|forward| WireForward {
                local_port: forward.local.port(),
                remote_port: forward.remote.port,
            })
            .collect()
    }

    /// Stop the forward listening on `local_port`, closing what it carries;
    /// the port is free again when this returns. False when none listens
    /// there.
    pub fn stop_forward(&self, local_port: u16) -> bool {
        let running = self.forwarding.running.lock().unwrap();
        let Some(forwards) = running.as_ref() else {
            return false;
        };
        let local = forwards
            .list()
            .into_iter()
            .find(|forward| forward.local.port() == local_port);
        local.is_some_and(|forward| forwards.close(forward.local))
    }

    /// Stop every forward. `stop_connection` does too.
    pub fn stop_all_forwards(&self) {
        self.forwarding.stop();
    }

    /// Drain what running forwards could not carry since the last call,
    /// oldest first. A failure wakes the listener like any other activity,
    /// so drain this beside `take_publication` on each wake. The same
    /// failure again is reported once until a connection gets through. A
    /// lost phux connection is not one: the status says so.
    pub fn take_forward_failures(&self) -> Vec<WireForwardFailure> {
        let failures: Vec<Failure> = self.forwarding.failures.lock().unwrap().drain(..).collect();
        let machine = self.machine_name();
        failures
            .iter()
            .map(|failure| WireForwardFailure {
                remote_port: failure.remote.port,
                message: broken(&machine, failure),
            })
            .collect()
    }

    /// What `open_link` and `take_forward_failures` call the server's
    /// machine (the name the app shows for it); `None` restores the
    /// default, the relay route or the endpoint's host.
    pub fn set_machine_name(&self, name: Option<String>) {
        *self.forwarding.machine.lock().unwrap() = name.filter(|name| !name.trim().is_empty());
    }
}

impl RemoteClient {
    /// Forward what `open` needs from `terminal`'s machine, and the link to
    /// open here; or why not, in words.
    fn forward(&self, terminal: &ResourceId, open: &Open) -> Result<String, String> {
        let machine = self.machine_name();
        if let Some(why) = out_of_reach(terminal, &machine) {
            return Err(why);
        }
        let mut running = self.forwarding.running.lock().unwrap();
        let forwards = match running.take() {
            Some(forwards) => forwards,
            None => self.start_forwards(&machine, open)?,
        };
        open.forward(running.insert(forwards), &machine)
    }

    /// The forwards over this client's connection, reporting into
    /// [`Forwarding::failures`] and waking the listener.
    fn start_forwards(&self, machine: &str, open: &Open) -> Result<LocalForwards, String> {
        let not_connected = EnsureError::Forward(ForwardError::NotConnected);
        let client = self
            .runtime_client()
            .ok_or_else(|| refusal(machine, open.port(), &not_connected))?;
        let failures = Arc::clone(&self.forwarding.failures);
        let waker = client.clone();
        let report: Report = Arc::new(move |failure| {
            {
                let mut failures = failures.lock().unwrap();
                if failures.len() == FAILURES_HELD {
                    failures.pop_front();
                }
                failures.push_back(failure);
            }
            waker.wake();
        });
        LocalForwards::new(client, report)
            .map_err(|error| format!("Couldn't start forwarding ports: {error}"))
    }

    fn machine_name(&self) -> String {
        if let Some(name) = self.forwarding.machine.lock().unwrap().clone() {
            return name;
        }
        self.route
            .lock()
            .unwrap()
            .clone()
            .or_else(|| endpoint_host(&self.url))
            .unwrap_or_else(|| self.url.clone())
    }
}

/// The host `endpoint` dials, as written: never its token or path.
fn endpoint_host(endpoint: &str) -> Option<String> {
    let url = url::Url::parse(endpoint.trim()).ok()?;
    url.host_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_that_needs_nothing_forwarded_opens_as_before() {
        let remote = RemoteClient::new("quic://mini.example:7443".into(), 0, 0, None, None);
        for url in [
            "https://phux.sh/",
            "mailto:a@b.example",
            "file:///etc/hosts",
            "x",
        ] {
            assert_eq!(
                remote.open_link("local:1".into(), url.into()),
                WireLinkOpening::NotLoopback,
                "{url}"
            );
        }
        assert!(remote.list_forwards().is_empty());
    }

    #[test]
    fn a_loopback_link_with_nowhere_to_forward_is_refused_in_words() {
        let remote = RemoteClient::new("quic://mini.example:7443".into(), 0, 0, None, None);
        let refused =
            |terminal: &str, url: &str| match remote.open_link(terminal.into(), url.into()) {
                WireLinkOpening::Refused { message } => message,
                other => panic!("{terminal} {url}: {other:?}"),
            };
        let link = "http://localhost:5173/";
        assert_eq!(
            refused("local:1", link),
            "Not connected to mini.example, so localhost:5173 on mini.example wasn't opened here."
        );
        assert!(refused("satellite:box:1", link).contains("linked behind mini.example"));
        assert!(refused("nonsense", link).contains("pane isn't known"));
        remote.set_machine_name(Some("mini".into()));
        let sign_in = "https://id.example/?redirect_uri=http%3A%2F%2Flocalhost%3A8085%2F";
        assert_eq!(
            refused("local:1", sign_in),
            "Not connected to mini, so localhost:8085 on mini wasn't opened here."
        );
        assert!(remote.list_forwards().is_empty(), "nothing started");
        assert!(!remote.stop_forward(5173));
    }

    #[test]
    fn the_machine_is_named_by_the_app_the_route_or_the_endpoint() {
        let remote = RemoteClient::new(
            "wss://relay.example/ws?token=s3cret".into(),
            0,
            0,
            None,
            None,
        );
        assert_eq!(remote.machine_name(), "relay.example");
        remote.set_relay_route(Some("home.route.example".into()));
        assert_eq!(remote.machine_name(), "home.route.example");
        remote.set_machine_name(Some("home".into()));
        assert_eq!(remote.machine_name(), "home");
        remote.set_machine_name(Some(" ".into()));
        assert_eq!(remote.machine_name(), "home.route.example");
        let v6 = RemoteClient::new("quic://[::1]:7443".into(), 0, 0, None, None);
        assert_eq!(v6.machine_name(), "[::1]");
    }
}
