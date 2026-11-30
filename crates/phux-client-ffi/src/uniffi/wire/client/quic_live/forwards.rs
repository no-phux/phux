//! A tapped `localhost` link over the phone's own QUIC connection: forwarded,
//! reachable on this device at the link `open_link` returns, reused, listed,
//! reported when nothing listens there, and stopped, also by a listener
//! from inside the wake that reported a failure.

#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, Weak};

use super::super::forwards::{WireForward, WireLinkOpening};
use super::servers::QuicServer;
use super::*;

/// A program on the server's loopback that greets each connection with
/// `name`.
fn dev_server(name: &'static str) -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.write_all(name.as_bytes());
        }
    });
    port
}

/// What this device's `localhost:port` answers with.
fn greeting(port: u16, len: usize) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    let mut got = vec![0; len];
    stream.read_exact(&mut got).unwrap();
    String::from_utf8(got).unwrap()
}

/// The local port in a link `open_link` returned.
fn port_of(opening: &WireLinkOpening) -> u16 {
    let WireLinkOpening::Open { url } = opening else {
        panic!("not forwarded: {opening:?}");
    };
    let authority = url.split('/').nth(2).unwrap();
    authority.rsplit_once(':').unwrap().1.parse().unwrap()
}

/// A forward to a dev server that stopped after its link was forwarded: its
/// local port, and the port it reaches. (It was serving here when tapped, so
/// the forward took another port; on its own number the forward would reach
/// itself through this machine's server.)
fn stopped_dev_server(remote: &RemoteClient) -> (u16, u16) {
    let stopped = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let silent = stopped.local_addr().unwrap().port();
    let link = format!("http://127.0.0.1:{silent}/");
    let quiet = port_of(&remote.open_link("local:1".into(), link));
    assert_ne!(quiet, silent);
    drop(stopped);
    (quiet, silent)
}

/// A connection through `local` that the far end refuses.
fn refused_through(local: u16) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, local)).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    let _ = stream.read(&mut [0; 1]);
}

/// Wait until `server` lists the forward listening on `local` here: its
/// `FORWARD_ANNOUNCE` was answered, so that reply's wake is behind us.
fn registered(server: &QuicServer, local: u16) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let socket = server.dir.path().join("phux.sock");
    let observer = phux_client_runtime::Runtime::connect(
        phux_client_runtime::Target::uds(&socket),
        phux_client_runtime::ClientOptions::default(),
    )
    .unwrap();
    eventually("the forward registered on the server", || {
        observer.status() == phux_client_runtime::control::Status::Attached
            && rt
                .block_on(phux_client_runtime::control::forward::list(&observer))
                .is_ok_and(|listed| listed.iter().any(|l| l.spec.listen_port == local))
    });
    observer.close();
}

fn held(remote: &RemoteClient) -> usize {
    remote.forwarding.held()
}

fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + DEADLINE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A phone attached over QUIC, naming its server `mini`, with `listener`.
fn attached(listener: Arc<dyn WireListener>) -> (QuicServer, Arc<RemoteClient>) {
    let server = QuicServer::start();
    let leaf = phux_server::transport::tls::cert_fingerprint(&server.cert()).expect("leaf");
    let remote = RemoteClient::new(format!("quic://{}", server.addr), 80, 24, Some(leaf), None);
    remote.set_machine_name(Some("mini".into()));
    remote.set_listener(listener);
    remote.connect().expect("connect");
    remote.attach_session(SESSION.to_owned());
    wait_for(&remote, |remote| remote.status() == WireStatus::Attached);
    (server, remote)
}

struct Wakes(AtomicUsize);

impl WireListener for Wakes {
    fn on_wire_activity(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_tapped_localhost_link_is_forwarded_reused_reported_and_stopped() {
    let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
    let (_server, remote) = attached(wakes.clone());

    // The server shares this machine, so the dev server's own port is taken
    // here: a page forwards on another one, and a sign-in, which must come
    // back to exactly its port, is refused in words.
    let port = dev_server("dev");
    let link = format!("http://localhost:{port}/app?x=1#top");
    let opened = remote.open_link("local:1".into(), link.clone());
    let local = port_of(&opened);
    assert_ne!(local, port);
    assert_eq!(
        opened,
        WireLinkOpening::Open {
            url: format!("http://localhost:{local}/app?x=1#top")
        }
    );
    assert_eq!(greeting(local, 3), "dev");
    assert_eq!(remote.open_link("local:1".into(), link), opened, "reused");
    assert_eq!(
        remote.list_forwards(),
        [WireForward {
            local_port: local,
            remote_port: port
        }]
    );
    let sign_in = format!("https://id.example/auth?redirect_uri=http://localhost:{port}/cb");
    let WireLinkOpening::Refused { message } = remote.open_link("local:1".into(), sign_in) else {
        panic!("a taken sign-in port opened");
    };
    assert!(
        message.starts_with(&format!("Port {port} is in use")),
        "{message}"
    );
    assert_eq!(remote.list_forwards().len(), 1, "nothing started for it");

    // The first connection to a stopped dev server says so, once. A wake
    // still pending when it lands cannot announce it, so the app's next
    // drain wakes it again, whichever it drains first.
    let (quiet, silent) = stopped_dev_server(&remote);
    remote.runtime_client().unwrap().wake();
    refused_through(quiet);
    eventually("a held failure", || held(&remote) == 1);
    let before = wakes.0.load(Ordering::SeqCst);
    let _ = remote.take_publication();
    eventually("a wake for the held failure", || {
        wakes.0.load(Ordering::SeqCst) > before
    });
    let failures = remote.take_forward_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].remote_port, silent);
    assert!(
        failures[0]
            .message
            .starts_with(&format!("Couldn't reach localhost:{silent} on mini")),
        "{failures:?}"
    );
    assert!(remote.take_forward_failures().is_empty(), "drained");

    assert!(remote.stop_forward(quiet));
    assert!(!remote.stop_forward(quiet), "already stopped");
    assert_eq!(remote.list_forwards().len(), 1);
    remote.stop_all_forwards();
    assert!(remote.list_forwards().is_empty());
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, local)).is_err(),
        "its port is closed"
    );

    // Stopping forgets what the stopped forwards could not carry.
    let (quiet, _) = stopped_dev_server(&remote);
    refused_through(quiet);
    eventually("a held failure", || held(&remote) == 1);
    remote.stop_all_forwards();
    assert!(remote.take_forward_failures().is_empty());

    // A new tap starts again; closing the connection stops it for good.
    port_of(&remote.open_link("local:1".into(), format!("http://localhost:{port}/")));
    remote.stop_connection();
    assert!(remote.list_forwards().is_empty());
    let WireLinkOpening::Refused { message } =
        remote.open_link("local:1".into(), format!("http://localhost:{port}/"))
    else {
        panic!("a closed client forwarded");
    };
    assert!(message.starts_with("Not connected to mini"), "{message}");
    assert!(
        remote.list_forwards().is_empty(),
        "nothing started after close"
    );
}

/// An app's listener: each wake drains, and the one a failure delivers
/// closes the connection, as an app might when told a forward broke. Says
/// which thread woke it.
#[derive(Default)]
struct Closer {
    remote: OnceLock<Weak<RemoteClient>>,
    woken_on: Mutex<Vec<String>>,
    /// Closing wakes the listener again on this thread; close once.
    closed: std::sync::atomic::AtomicBool,
}

impl WireListener for Closer {
    fn on_wire_activity(&self) {
        let here = thread::current().name().unwrap_or_default().to_owned();
        let notice = here == "phux-forward-notice";
        self.woken_on.lock().unwrap().push(here);
        let Some(remote) = self.remote.get().and_then(Weak::upgrade) else {
            return;
        };
        let _ = remote.take_publication();
        if notice && !self.closed.swap(true, Ordering::SeqCst) {
            remote.stop_connection();
        }
    }
}

#[test]
fn a_listener_that_stops_forwards_from_a_failures_wake_does_not_wait_for_itself() {
    let closer = Arc::new(Closer::default());
    let (_server, remote) = attached(closer.clone());
    closer.remote.set(Arc::downgrade(&remote)).unwrap();
    let (quiet, _) = stopped_dev_server(&remote);
    let _ = remote.take_publication();
    refused_through(quiet);
    eventually("the wake closed the connection", || {
        remote.list_forwards().is_empty()
    });
    let woken_on = closer.woken_on.lock().unwrap().clone();
    assert!(
        woken_on.iter().all(|name| name != "phux-local-forward"),
        "the host was called on the forwards' thread: {woken_on:?}"
    );
    assert!(
        woken_on.iter().any(|name| name == "phux-forward-notice"),
        "{woken_on:?}"
    );
    assert!(matches!(
        remote.open_link("local:1".into(), "http://localhost:5173/".into()),
        WireLinkOpening::Refused { .. }
    ));
}

/// An app that drains its publication on every wake and its failures only
/// later (when a notice can be shown, say).
#[derive(Default)]
struct Drainer {
    remote: OnceLock<Weak<RemoteClient>>,
    wakes: AtomicUsize,
}

impl WireListener for Drainer {
    fn on_wire_activity(&self) {
        self.wakes.fetch_add(1, Ordering::SeqCst);
        if let Some(remote) = self.remote.get().and_then(Weak::upgrade) {
            let _ = remote.take_publication();
        }
    }
}

#[test]
fn a_held_failure_wakes_a_listener_that_does_not_drain_it_a_bounded_number_of_times() {
    let drainer = Arc::new(Drainer::default());
    let (server, remote) = attached(drainer.clone());
    drainer.remote.set(Arc::downgrade(&remote)).unwrap();
    let (quiet, silent) = stopped_dev_server(&remote);
    // The forward's registration is answered first: its reply wakes too.
    registered(&server, quiet);
    let _ = remote.take_publication();
    let before = drainer.wakes.load(Ordering::SeqCst);
    refused_through(quiet);
    eventually("a held failure", || held(&remote) == 1);
    // Each drain re-arms the wake; a held failure is announced again once,
    // not on every drain after.
    thread::sleep(Duration::from_millis(500));
    let settled = drainer.wakes.load(Ordering::SeqCst);
    assert!(
        settled - before <= 4,
        "{} wakes for one failure",
        settled - before
    );
    thread::sleep(Duration::from_millis(500));
    let later = drainer.wakes.load(Ordering::SeqCst);
    assert!(
        later - settled <= 2,
        "still waking: {} more",
        later - settled
    );
    let failures = remote.take_forward_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].remote_port, silent);
    remote.stop_connection();
}
