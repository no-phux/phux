//! `LocalForwards` against a real server over a Unix socket: a loopback port
//! is forwarded and reused, a taken port falls back to another, a refusal is
//! the call's error, a forward stops on `close` and on drop, and listeners
//! serve again after a reconnect.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_client_runtime::control::forward::ForwardError;
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::local_forward::{Failure, LocalForwards, Remote, Report};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::wire::frame::{AttachTarget, ErrorCode};
use phux_server_testkit::{eventually_async, run_local, spawn_server, spawn_server_with};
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
    phux_server_testkit::eventually(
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

/// Whether nothing listens on `local` any more.
async fn refused(local: SocketAddr) -> Option<()> {
    TcpStream::connect(local).await.is_err().then_some(())
}

async fn eventually_refused(local: SocketAddr) {
    eventually_async(
        "the forward stopped",
        Duration::from_secs(10),
        Duration::from_millis(10),
        || refused(local),
    )
    .await;
}

fn failures() -> (Report, Arc<Mutex<Vec<Failure>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let report: Report = Arc::new(move |failure| sink.lock().unwrap().push(failure));
    (report, seen)
}

#[test]
fn a_loopback_port_is_forwarded_reused_and_stopped() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = Runtime::connect(Target::uds(&socket), browsing()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let (report, seen) = failures();
        let forwards = LocalForwards::new(client.clone(), report).unwrap();

        // The server and this test share a machine, so the target's own
        // port is taken here: the forward listens on another one.
        let port = target("dev").await;
        let local = forwards.ensure(port).await.unwrap();
        assert!(local.ip().is_loopback(), "{local}");
        assert_ne!(local.port(), port);
        assert_eq!(exchange(local, "dev").await, "dev");
        assert_eq!(forwards.ensure(port).await.unwrap(), local, "reused");
        assert_eq!(forwards.list().len(), 1);
        assert_eq!(forwards.list()[0].remote, Remote::loopback(port));

        // Nothing listens there: said by the call, nothing starts.
        let dead = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let err = forwards.ensure(dead).await.unwrap_err();
        assert!(matches!(err, ForwardError::Refused { .. }), "{err:?}");
        assert_eq!(forwards.list().len(), 1);

        // A second forward, then close each way.
        let other = forwards.ensure(target("api").await).await.unwrap();
        assert_eq!(exchange(other, "api").await, "api");
        assert!(forwards.close(local));
        assert!(!forwards.close(local), "once");
        eventually_refused(local).await;
        assert_eq!(exchange(other, "api").await, "api", "the other still runs");
        forwards.close_all();
        assert!(forwards.list().is_empty());
        eventually_refused(other).await;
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

#[test]
fn dropping_the_forwards_stops_them_and_closes_what_they_carry() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let client = Runtime::connect(Target::uds(&socket), browsing()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        let local = forwards.ensure(target("dev").await).await.unwrap();
        let mut carried = TcpStream::connect(local).await.unwrap();
        let mut greeting = [0; 3];
        carried.read_exact(&mut greeting).await.unwrap();

        drop(forwards);
        // Its thread is joined: nothing listens, and the carried connection
        // ends rather than hanging.
        assert!(refused(local).await.is_some());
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
        let client = Runtime::connect(Target::uds(&socket), browsing()).unwrap();
        wait_for_status(&client, Status::Attached).await;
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
        let mut early = TcpStream::connect(local).await.unwrap();
        let mut nothing = Vec::new();
        let cut = tokio::time::timeout(Duration::from_secs(10), early.read_to_end(&mut nothing));
        assert!(matches!(cut.await, Ok(Ok(0) | Err(_))));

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
fn a_server_that_does_not_forward_is_the_calls_error() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), |config| {
            config.forward.tcp = false;
        });
        let client = Runtime::connect(Target::uds(&socket), browsing()).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        let err = forwards.ensure(target("dev").await).await.unwrap_err();
        assert_eq!(err, ForwardError::Unsupported);
        assert!(forwards.list().is_empty());

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn a_viewer_without_input_is_refused() {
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
        let client = Runtime::connect(Target::uds(&socket), options).unwrap();
        wait_for_status(&client, Status::Attached).await;
        let forwards = LocalForwards::new(client.clone(), failures().0).unwrap();
        let err = forwards.ensure(target("dev").await).await.unwrap_err();
        assert!(
            matches!(
                err,
                ForwardError::Refused {
                    code: ErrorCode::PermissionDenied,
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(forwards.list().is_empty());

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
