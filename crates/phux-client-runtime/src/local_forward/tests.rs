#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::io::Read as _;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener as StdListener, TcpStream};
use std::sync::{Arc, Mutex};

use super::{Carrier, EnsureError, Failure, Port, Remote, Reuse, Stage, bind_both, bind_loopback};
use crate::control::forward::ForwardError;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn bound(port: u16, wanted: Port) -> Result<Vec<SocketAddr>, EnsureError> {
    let runtime = runtime();
    let _context = runtime.enter();
    let listeners = bind_loopback(port, wanted)?;
    Ok(listeners.iter().map(|l| l.local_addr().unwrap()).collect())
}

/// A port no program here serves: one the system just handed out and
/// took back. Another program may take it in between, so a caller retries.
fn unused_port() -> u16 {
    StdListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Run `check` on unused ports until one stays unused long enough.
fn on_an_unused_port(check: impl Fn(u16) -> bool) {
    assert!(
        (0..8).any(|_| check(unused_port())),
        "every unused port was taken before it could be bound"
    );
}

#[test]
fn a_free_port_is_kept_on_both_loopbacks() {
    on_an_unused_port(|port| {
        let Ok(bound) = bound(port, Port::Same) else {
            return false;
        };
        assert_eq!(bound[0], SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
        assert!(bound.iter().all(|addr| addr.port() == port), "{bound:?}");
        true
    });
}

#[test]
fn a_port_a_local_program_serves_is_left_to_it() {
    // Each way a program can hold it: either loopback, every IPv4 address,
    // or every address of both families.
    let holders: [SocketAddr; 4] = [
        (Ipv4Addr::LOCALHOST, 0).into(),
        (Ipv6Addr::LOCALHOST, 0).into(),
        (Ipv4Addr::UNSPECIFIED, 0).into(),
        (Ipv6Addr::UNSPECIFIED, 0).into(),
    ];
    for holder in holders {
        let Ok(held) = StdListener::bind(holder) else {
            continue; // no IPv6 on this machine
        };
        let port = held.local_addr().unwrap().port();
        let elsewhere = bound(port, Port::Prefer).unwrap();
        assert!(elsewhere[0].ip().is_loopback(), "{elsewhere:?}");
        assert!(
            elsewhere.iter().all(|addr| addr.port() != port),
            "{holder}: {elsewhere:?}"
        );
        assert_eq!(bound(port, Port::Same), Err(EnsureError::PortTaken(port)));
    }
}

/// Whether the closed connection's `TIME_WAIT` refuses an exclusive bind of
/// `port`, once the kernel finishes the close it was handed.
fn lingers(port: u16) -> bool {
    let runtime = runtime();
    let _context = runtime.enter();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        match bind_both(port, Reuse::No) {
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => return true,
            _ => std::thread::yield_now(),
        }
    }
    false
}

#[test]
fn a_stopped_forwards_lingering_connections_do_not_move_it() {
    on_an_unused_port(|port| {
        let runtime = runtime();
        // The forward's own listener, as the manager binds it.
        let Ok(listeners) = runtime.block_on(async { bind_loopback(port, Port::Same) }) else {
            return false;
        };
        // The forward's side closes first, so its port keeps a TIME_WAIT
        // connection after the listener is gone.
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let (accepted, _) = runtime.block_on(listeners[0].accept()).unwrap();
        drop(accepted);
        // The end arrives; then the client's own end completes the close.
        assert_eq!(client.read(&mut [0; 1]).unwrap(), 0);
        drop(client);
        drop(listeners);
        drop(runtime);
        if !lingers(port) {
            return false;
        }
        let again = bound(port, Port::Same).unwrap();
        assert!(again.iter().all(|addr| addr.port() == port), "{again:?}");
        true
    });
}

#[test]
fn the_same_failure_is_reported_once_until_a_connection_is_carried() {
    let seen = Arc::new(Mutex::new(Vec::<Failure>::new()));
    let sink = Arc::clone(&seen);
    let carrier = Carrier {
        client: crate::Runtime::embedded(crate::control::ControlOptions::default()),
        remote: Remote::loopback(5173),
        reach: super::Reach::Tcp(Remote::loopback(5173)),
        report: Arc::new(move |failure| sink.lock().unwrap().push(failure)),
        said: Mutex::new(None),
    };
    let refused = ForwardError::Refused {
        code: phux_protocol::wire::frame::ErrorCode::Unavailable,
        message: "nothing listens".to_owned(),
    };
    for _ in 0..6 {
        carrier.failed(Stage::Open, refused.clone());
    }
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "one browser, six connections"
    );
    carrier.failed(Stage::Accept, ForwardError::Local("EMFILE".to_owned()));
    carrier.failed(Stage::Accept, ForwardError::Local("EMFILE".to_owned()));
    assert_eq!(seen.lock().unwrap().len(), 2);
    carrier.forget_failure();
    carrier.failed(Stage::Open, refused);
    assert_eq!(seen.lock().unwrap().len(), 3, "said again after a success");
}
