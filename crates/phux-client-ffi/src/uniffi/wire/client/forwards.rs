//! A tapped `localhost` link means the server's machine
//! (`docs/ssh.md#opening-links`).
//!
//! Its port is forwarded over this client's connection before the app opens
//! it. Every decision is `phux_client_runtime::local_forward`'s, the one Rune
//! makes: which links forward, which port they take, what opens, and every
//! refusal's words. This layer owns the forwards' lifetime and lowers their
//! reports.
//!
//! The host is never called on the forwards' own thread: a failure crosses
//! to a notice thread that queues it and wakes the listener, so a listener
//! that stops the forwards never waits for the thread it runs on.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::local_forward::open::{broken, out_of_reach, refusal};
use phux_client_runtime::local_forward::{EnsureError, Failure, LocalForwards, Open, Report};

use super::*;

/// The most failures held for `take_forward_failures`; older ones go first.
const FAILURES_HELD: usize = 32;

/// What to do with a tapped link.
#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum WireLinkOpening {
    /// Its port is forwarded: open `url`, on this device, in a browser
    /// inside the app. The forward lives in this process, so the app must
    /// stay running while the page is in use: a browser that covers the app
    /// (Android Custom Tabs, another app) lets the system freeze or end it,
    /// and the forward with it. On Android hold a foreground service while
    /// forwards run.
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

/// Failures a notice thread queued, shared with it.
type Failures = Arc<Mutex<Held>>;

/// Failures not yet drained, oldest first.
#[derive(Default)]
struct Held {
    queue: VecDeque<Failure>,
    /// A failure arrived since the last re-wake or drain: the next drain
    /// wakes once more for it, in case a pending wake swallowed its own.
    /// Once only, so an app that never drains failures is not woken
    /// forever.
    unannounced: bool,
}

/// This client's forwards and what they could not carry.
#[derive(Default)]
pub(super) struct Forwarding {
    /// Started by the first forwarded link, stopped by `stop_all_forwards`,
    /// `stop_connection`, and dropping the client.
    running: Mutex<Option<Running>>,
    /// What notices call the server's machine; unset, the endpoint's host.
    machine: Mutex<Option<String>>,
    /// Set by `stop_connection`: no forward starts after it.
    closed: AtomicBool,
}

/// The forwards and the failures reported from them; dropped together, so a
/// stop forgets what the stopped forwards could not carry.
struct Running {
    forwards: LocalForwards,
    failures: Failures,
    /// The notice thread's queue.
    notices: mpsc::Sender<Notice>,
}

/// What the notice thread is told.
enum Notice {
    /// A forward could not carry a connection: queue it and wake.
    Failed(Failure),
    /// A drain re-armed the wake while failures are still held: wake.
    Rewake,
}

impl Forwarding {
    /// Stop every forward, closing what each carries, and forget their
    /// failures.
    pub(super) fn stop(&self) {
        let stopped = self.running.lock().unwrap().take();
        drop(stopped);
    }

    /// Stop every forward for good: the connection is closing.
    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.stop();
    }

    /// Failures queued and not yet drained.
    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        let running = self.running.lock().unwrap();
        running
            .as_ref()
            .map_or(0, |running| running.failures.lock().unwrap().queue.len())
    }

    /// Wake again, from the notice thread, once for each new failure still
    /// held after a drain re-armed the wake: one queued while an earlier
    /// wake was pending could not announce itself. Never on the caller's
    /// thread, which is the host's own, draining.
    pub(super) fn rewake(&self) {
        let running = self.running.lock().unwrap();
        let Some(running) = running.as_ref() else {
            return;
        };
        let unannounced = std::mem::take(&mut running.failures.lock().unwrap().unannounced);
        if unannounced {
            let _ = running.notices.send(Notice::Rewake);
        }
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
    ///
    /// A forward listens on this device's loopback: any app here can connect
    /// to it and reach that port on the server's machine as this user, past
    /// the sandbox between apps. Stop forwards that are no longer needed.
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
        let Some(running) = running.as_ref() else {
            return Vec::new();
        };
        running
            .forwards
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
        let Some(forwards) = running.as_ref().map(|running| &running.forwards) else {
            return false;
        };
        let local = forwards
            .list()
            .into_iter()
            .find(|forward| forward.local.port() == local_port);
        local.is_some_and(|forward| forwards.close(forward.local))
    }

    /// Stop every forward, and forget what they could not carry.
    /// `stop_connection` does too. Any app on this device can connect to a
    /// forward's local port, so stop forwards that are no longer needed.
    pub fn stop_all_forwards(&self) {
        self.forwarding.stop();
    }

    /// Drain what running forwards could not carry since the last call,
    /// oldest first. A failure wakes the listener like any other activity,
    /// never on the forwards' own thread, so drain this beside
    /// `take_publication` on each wake, in either order: a failure that
    /// lands while a wake is pending wakes once more after the next
    /// `take_publication` or `take_events`, and no more: an app that leaves
    /// failures undrained is not woken for them again. The same failure
    /// again is reported once until a connection gets through. A lost phux
    /// connection is not one: the status says so.
    pub fn take_forward_failures(&self) -> Vec<WireForwardFailure> {
        let failures: Vec<Failure> = (self.forwarding.running.lock().unwrap().as_ref())
            .map(|running| {
                let mut held = running.failures.lock().unwrap();
                held.unannounced = false;
                held.queue.drain(..).collect()
            })
            .unwrap_or_default();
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
        if self.forwarding.closed.load(Ordering::Acquire) {
            let closed = EnsureError::Forward(ForwardError::NotConnected);
            return Err(refusal(&machine, open.port(), &closed));
        }
        let started = match running.take() {
            Some(started) => started,
            None => self.start_forwards(&machine, open)?,
        };
        open.forward(&running.insert(started).forwards, &machine)
    }

    /// The forwards over this client's connection, with a notice thread
    /// that queues their failures and wakes the listener.
    fn start_forwards(&self, machine: &str, open: &Open) -> Result<Running, String> {
        let not_connected = EnsureError::Forward(ForwardError::NotConnected);
        let client = self
            .runtime_client()
            .ok_or_else(|| refusal(machine, open.port(), &not_connected))?;
        let failures = Failures::default();
        let cannot = |error: std::io::Error| format!("Couldn't start forwarding ports: {error}");
        let notices = notice_thread(&client, &failures).map_err(cannot)?;
        let reports = notices.clone();
        let report: Report = Arc::new(move |failure| {
            let _ = reports.send(Notice::Failed(failure));
        });
        let forwards = LocalForwards::new(client, report).map_err(cannot)?;
        Ok(Running {
            forwards,
            failures,
            notices,
        })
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

/// Start the thread that queues each failure in `failures` and wakes
/// `client`'s listener, so the host is never called on the forwards' own
/// thread. It ends once every sender, the forwards' report and [`Running`]'s,
/// is gone.
fn notice_thread(client: &Client, failures: &Failures) -> std::io::Result<mpsc::Sender<Notice>> {
    let (send, received) = mpsc::channel::<Notice>();
    let (client, failures) = (client.clone(), Arc::clone(failures));
    std::thread::Builder::new()
        .name("phux-forward-notice".to_owned())
        .spawn(move || {
            for notice in received {
                if let Notice::Failed(failure) = notice {
                    hold(&failures, failure);
                }
                client.wake();
            }
        })?;
    Ok(send)
}

/// Queue `failure`, dropping the oldest past [`FAILURES_HELD`].
fn hold(failures: &Failures, failure: Failure) {
    let mut held = failures.lock().unwrap();
    if held.queue.len() == FAILURES_HELD {
        held.queue.pop_front();
    }
    held.queue.push_back(failure);
    held.unannounced = true;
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
