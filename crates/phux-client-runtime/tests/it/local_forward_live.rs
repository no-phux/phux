//! `LocalForwards` against a real server over a Unix socket: a loopback port
//! is forwarded on its own number when nothing here serves it and on another
//! when something does, reused, shared by concurrent callers, stopped on
//! `close` and on drop, and served again after a reconnect. A refusal is
//! reported from the first connection it stops, once.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::local_forward::{
    EnsureError, Failure, LocalForwards, Port, Remote, Report, Stage,
};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::wire::frame::{AttachTarget, ErrorCode};
use phux_server_testkit::{eventually, run_local, spawn_server, spawn_server_with};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn browsing() -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: "phux-local-forward-e2e".to_owned(),
            attach: None,
            viewport: (0, 0),
            ..ControlOptions::default()
        },
        connect: ConnectOptions {
            ladder: Ladder::AGENT_VERB,
            ..ConnectOptions::default()
        },
    }
}

async fn wait_for_status(client: &Client, status: Status) {
    eventually(
        &format!("status {status:?}"),
        Duration::from_secs(20),
        Duration::from_millis(10),
        || (client.status() == status).then_some(()),
    )
    .await;
}

/// A target on the server's loopback that answers each connection with
/// `name`, then echoes until its peer finishes.
async fn target(name: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                stream.write_all(name.as_bytes()).await.unwrap();
                let (mut rd, mut wr) = stream.split();
                let _ = tokio::io::copy(&mut rd, &mut wr).await;
            });
        }
    });
    port
}

/// A port nothing here listens on, as the system just handed it out.
fn unused_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// What `local` answers a connection with, and its echo of `ping`.
async fn exchange(local: SocketAddr, greeting: &str) -> String {
    let mut stream = TcpStream::connect(local).await.unwrap();
    let mut got = vec![0; greeting.len()];
    stream.read_exact(&mut got).await.unwrap();
    stream.write_all(b"ping").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut echo = Vec::new();
    stream.read_to_end(&mut echo).await.unwrap();
    assert_eq!(echo, b"ping");
    String::from_utf8(got).unwrap()
}

/// A connection to `local` ends without a byte.
///
/// A down forward resets the socket (`set_zero_linger`) so the caller sees a
/// refusal. That reset can land during the handshake, which fails `connect`
/// with `ConnectionReset`, or after it, which fails the read. Either is the
/// connection ending.
async fn cut(local: SocketAddr) {
    let Ok(mut stream) = TcpStream::connect(local).await else {
        return;
    };
    let mut nothing = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut nothing));
    assert!(matches!(ended.await, Ok(Ok(0) | Err(_))));
}

type Seen = Arc<Mutex<Vec<Failure>>>;

fn failures() -> (Report, Seen) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let report: Report = Arc::new(move |failure| sink.lock().unwrap().push(failure));
    (report, seen)
}

async fn reported(seen: &Seen) -> Vec<Failure> {
    eventually(
        "a failure report",
        Duration::from_secs(10),
        Duration::from_millis(10),
        || {
            let seen = seen.lock().unwrap();
            (!seen.is_empty()).then(|| seen.clone())
        },
    )
    .await
}

async fn connected(socket: &std::path::Path, options: ClientOptions) -> Client {
    let client = Runtime::connect(Target::uds(socket), options).unwrap();
    wait_for_status(&client, Status::Attached).await;
    client
}

#[test]
fn a_loopback_port_is_forwarded_reused_and_stopped() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = connected(&socket, browsing()).await;
        let (report, seen) = failures();
        let forwards = LocalForwards::new(client.clone(), report).unwrap();

        // The server and this test share a machine, so the target's own
        // port is served here: the forward takes another, unless it must
        // be the same.
        let port = target("dev").await;
        assert_eq!(
            forwards.ensure(port, Port::Same),
            Err(EnsureError::PortTaken(port))
        );
        assert!(forwards.list().is_empty(), "nothing started for a clash");
        let local = forwards.ensure(port, Port::Prefer).unwrap();
        assert!(local.ip().is_loopback(), "{local}");
        assert_ne!(local.port(), port);
        assert_eq!(exchange(local, "dev").await, "dev");
        assert_eq!(
            forwards.ensure(port, Port::Prefer).unwrap(),
            local,
            "reused"
        );
        // A sign-in needs the number itself: the other one is no use to it.
        assert_eq!(
            forwards.ensure(port, Port::Same),
            Err(EnsureError::PortTaken(port))
        );
        assert_eq!(forwards.list().len(), 1);
        assert_eq!(forwards.list()[0].remote, Remote::loopback(port));

        let other = forwards.ensure(target("api").await, Port::Prefer).unwrap();
        assert_eq!(exchange(other, "api").await, "api");
        assert!(forwards.close(local));
        assert!(!forwards.close(local), "once");
        // Closed by the time close returns.
        assert!(TcpStream::connect(local).await.is_err());
        assert_eq!(exchange(other, "api").await, "api", "the other still runs");
        forwards.close_all();
        assert!(forwards.list().is_empty());
        assert!(TcpStream::connect(other).await.is_err());
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );

        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

// A forward that keeps a port's own number cannot be carried end to end on
// one machine: the server's dial of that port reaches the forward itself.
// The same-number bind is covered by the unit tests beside the manager,
// and here by callers that race for an unused port.

#[test]
fn a_sign_in_gets_the_number_itself_beside_an_earlier_forward_on_another() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = connected(&socket, browsing()).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        // A program here held the port when the page was opened...
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let page = forwards.ensure(port, Port::Prefer).unwrap();
        assert_ne!(page.port(), port);
        // ...and has let it go when a sign-in needs it.
        drop(held);
        let sign_in = forwards.ensure(port, Port::Same).unwrap();
        assert_eq!(sign_in.port(), port);
        // The page keeps its forward; later clicks take the number itself.
        assert_eq!(forwards.list().len(), 2);
        assert_eq!(forwards.ensure(port, Port::Prefer), Ok(sign_in));

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn callers_asking_for_one_port_at_once_share_one_forward() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = connected(&socket, browsing()).await;
        let forwards = Arc::new(LocalForwards::new(client.clone(), failures().0).unwrap());
        let port = unused_port();
        // Every racer is running before any asks: a double tap, four times.
        let start = Arc::new(std::sync::Barrier::new(4));
        #[allow(
            clippy::needless_collect,
            reason = "all four must be started before the first is joined"
        )]
        let racers: Vec<_> = (0..4)
            .map(|_| {
                let (forwards, start) = (Arc::clone(&forwards), Arc::clone(&start));
                std::thread::spawn(move || {
                    start.wait();
                    forwards.ensure(port, Port::Prefer).unwrap()
                })
            })
            .collect();
        let got: Vec<SocketAddr> = racers.into_iter().map(|r| r.join().unwrap()).collect();
        assert!(got.iter().all(|addr| addr.port() == port), "{got:?}");
        assert_eq!(forwards.list().len(), 1);

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn dropping_the_forwards_stops_them_and_closes_what_they_carry() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = connected(&socket, browsing()).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        let local = forwards.ensure(target("dev").await, Port::Prefer).unwrap();
        let mut carried = TcpStream::connect(local).await.unwrap();
        let mut greeting = [0; 3];
        carried.read_exact(&mut greeting).await.unwrap();

        drop(forwards);
        // Its thread is joined: nothing listens, and the carried connection
        // ends rather than hanging.
        assert!(TcpStream::connect(local).await.is_err());
        let mut rest = Vec::new();
        let ended = tokio::time::timeout(Duration::from_secs(10), carried.read_to_end(&mut rest));
        assert!(matches!(ended.await, Ok(Ok(0) | Err(_))));

        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn a_listener_outlives_a_reconnect_and_serves_again() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = connected(&socket, browsing()).await;
        let (report, seen) = failures();
        let forwards = LocalForwards::new(client.clone(), report).unwrap();
        let port = target("dev").await;
        // `phux forward -L` takes exactly the address it is given.
        let local = forwards
            .listen(("127.0.0.1", 0), Remote::loopback(port))
            .unwrap();
        assert!(forwards.listen(local, Remote::loopback(port)).is_err());
        assert_eq!(exchange(local, "dev").await, "dev");

        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for_status(&client, Status::Connecting).await;
        // Down: a connection is closed, and the outage is not a failure.
        cut(local).await;
        // A running forward is still reused; a new one waits for the
        // connection.
        assert_eq!(forwards.ensure(port, Port::Prefer), Ok(local));
        assert_eq!(
            forwards.ensure(unused_port(), Port::Prefer),
            Err(EnsureError::Forward(ForwardError::NotConnected))
        );

        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for_status(&client, Status::Attached).await;
        assert_eq!(exchange(local, "dev").await, "dev");
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn a_server_that_does_not_forward_starts_nothing() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), |config| {
            config.forward.tcp = false;
        });
        let client = connected(&socket, browsing()).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        let err = forwards.ensure(target("dev").await, Port::Prefer);
        assert_eq!(err, Err(EnsureError::Forward(ForwardError::Unsupported)));
        assert!(forwards.list().is_empty());

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn a_viewer_without_input_is_refused_at_its_first_connection_once() {
    use phux_protocol::scope::TerminalScopeSet;
    use phux_server::policy::{ConnectionGrant, PolicyEngine};

    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let viewer = phux_server_testkit::FnPolicy::new(|_, _| {
            let scope = TerminalScopeSet::parse_all(&["bind,observe@global".to_owned()]).unwrap();
            Ok(ConnectionGrant::scoped(scope, None).unwrap())
        });
        let engine: Arc<dyn PolicyEngine> = Arc::new(viewer);
        let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), move |config| {
            config.policy_engine = Some(engine);
        });
        // A viewer attaches to watch.
        let mut options = browsing();
        options.control.attach = Some(AttachTarget::ByName("main".to_owned()));
        let client = connected(&socket, options).await;
        let (report, seen) = failures();
        let forwards = LocalForwards::new(client.clone(), report).unwrap();
        let port = target("dev").await;
        let local = forwards.ensure(port, Port::Prefer).unwrap();
        // A browser's handful of connections, each refused: said once.
        for _ in 0..3 {
            cut(local).await;
        }
        let failures = reported(&seen).await;
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert_eq!(failures[0].stage, Stage::Open);
        assert!(
            matches!(
                failures[0].error,
                ForwardError::Refused {
                    code: ErrorCode::PermissionDenied,
                    ..
                }
            ),
            "{failures:?}"
        );
        // Clicked again: the same refusal is news again.
        assert_eq!(forwards.ensure(port, Port::Prefer), Ok(local));
        cut(local).await;
        assert_eq!(seen.lock().unwrap().len(), 2);

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
