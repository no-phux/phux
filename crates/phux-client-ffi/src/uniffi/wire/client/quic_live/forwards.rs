//! A tapped `localhost` link over the phone's own QUIC connection: forwarded,
//! reachable on this device at the link `open_link` returns, reused, listed,
//! reported when nothing listens there, and stopped.

#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};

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

struct Wakes(AtomicUsize);

impl WireListener for Wakes {
    fn on_wire_activity(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_tapped_localhost_link_is_forwarded_reused_reported_and_stopped() {
    let server = QuicServer::start();
    let leaf = phux_server::transport::tls::cert_fingerprint(&server.cert()).expect("leaf");
    let remote = RemoteClient::new(format!("quic://{}", server.addr), 80, 24, Some(leaf), None);
    remote.set_machine_name(Some("mini".into()));
    let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
    remote.set_listener(wakes.clone());
    remote.connect().expect("connect");
    remote.attach_session(SESSION.to_owned());
    wait_for(&remote, |remote| remote.status() == WireStatus::Attached);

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

    // A dev server that stopped after its link was forwarded: the first
    // connection through says so, once, and wakes the app to drain it. (It
    // was serving here when tapped, so the forward took another port; on
    // its own number the forward would reach itself through this machine's
    // server.)
    let stopped = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let silent = stopped.local_addr().unwrap().port();
    let quiet = port_of(&remote.open_link("local:1".into(), format!("http://127.0.0.1:{silent}/")));
    assert_ne!(quiet, silent);
    drop(stopped);
    // A drain re-arms the wake, as the app's own does on each one.
    let _ = remote.take_publication();
    let before = wakes.0.load(Ordering::SeqCst);
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, quiet)).unwrap();
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    let _ = stream.read(&mut [0; 1]);
    let deadline = Instant::now() + DEADLINE;
    let failures = loop {
        let failures = remote.take_forward_failures();
        if !failures.is_empty() {
            break failures;
        }
        assert!(Instant::now() < deadline, "no failure reported");
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0].remote_port, silent);
    assert!(
        failures[0]
            .message
            .starts_with(&format!("Couldn't reach localhost:{silent} on mini")),
        "{failures:?}"
    );
    assert!(
        wakes.0.load(Ordering::SeqCst) > before,
        "the failure woke the app"
    );

    assert!(remote.stop_forward(quiet));
    assert!(!remote.stop_forward(quiet), "already stopped");
    assert_eq!(remote.list_forwards().len(), 1);
    remote.stop_all_forwards();
    assert!(remote.list_forwards().is_empty());
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, local)).is_err(),
        "its port is closed"
    );

    // A new tap starts again; closing the connection stops it.
    port_of(&remote.open_link("local:1".into(), format!("http://localhost:{port}/")));
    remote.stop_connection();
    assert!(remote.list_forwards().is_empty());
}
