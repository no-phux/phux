//! Unix socket targets against a real server: a socket the server's
//! `[forward] allow` lists is reached through a local TCP forward
//! (`-L PORT:/path`), any other is refused; and a server listener carries
//! its connections to a Unix socket here (`-R PORT:/path`).

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::control::forward::{self, ForwardError, ListenerEvent};
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::local_forward::{LocalForwards, Report};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::forward::ForwardSpec;
use phux_protocol::wire::frame::ErrorCode;
use phux_server_testkit::{eventually, run_local, spawn_server_with};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UnixListener};

const WAIT: Duration = Duration::from_secs(20);

fn browsing() -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: "phux-forward-unix".to_owned(),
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

async fn connected(socket: &Path) -> Client {
    let client = Runtime::connect(Target::uds(socket), browsing()).unwrap();
    eventually("attached", WAIT, Duration::from_millis(10), || {
        (client.status() == Status::Attached).then_some(())
    })
    .await;
    client
}

/// A Unix socket at `path` that greets each connection with `name`, then
/// echoes until its peer finishes.
fn unix_target(path: &Path, name: &'static str) {
    let listener = UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                stream.write_all(name.as_bytes()).await.unwrap();
                let (mut rd, mut wr) = stream.split();
                let _ = tokio::io::copy(&mut rd, &mut wr).await;
            });
        }
    });
}

/// What a TCP connection to `port` here answers with, and its echo.
async fn exchange(port: u16, greeting: &str) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut got = vec![0; greeting.len()];
    stream.read_exact(&mut got).await.unwrap();
    assert_eq!(got, greeting.as_bytes());
    stream.write_all(b"ping").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut echo = Vec::new();
    stream.read_to_end(&mut echo).await.unwrap();
    assert_eq!(echo, b"ping");
}

fn no_report() -> Report {
    Arc::new(|_| {})
}

#[test]
fn a_listed_unix_socket_on_the_server_is_reached_and_no_other_is() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let listed = tmp.path().join("app.sock");
        let unlisted = tmp.path().join("other.sock");
        unix_target(&listed, "app");
        unix_target(&unlisted, "other");
        let allow = listed.to_str().unwrap().to_owned();
        let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), move |config| {
            config.forward.allow = vec![allow];
        });
        let client = connected(&socket).await;
        assert!(client.with_control(|control| control.forward_unix_supported()));

        // Not listed, or not an absolute path: refused, nothing dialed.
        let refused = forward::open_unix(&client, unlisted.to_str().unwrap()).await;
        assert!(
            matches!(
                refused,
                Err(ForwardError::Refused {
                    code: ErrorCode::PermissionDenied,
                    ..
                })
            ),
            "{refused:?}"
        );
        let relative = forward::open_unix(&client, "app.sock").await;
        assert!(matches!(
            relative,
            Err(ForwardError::Refused {
                code: ErrorCode::InvalidCommand,
                ..
            })
        ));

        // `-L PORT:/path`: a TCP port here reaches the listed socket there.
        let forwards = LocalForwards::new(client.clone(), no_report()).unwrap();
        let local = forwards
            .listen_unix(("127.0.0.1", 0), listed.to_str().unwrap().to_owned())
            .unwrap();
        exchange(local.port(), "app").await;
        assert_eq!(
            forwards.list()[0].remote.to_string(),
            listed.to_str().unwrap()
        );

        drop(forwards);
        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

#[test]
fn a_server_listener_reaches_a_unix_socket_here() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let here = tmp.path().join("here.sock");
        unix_target(&here, "here");
        let (shutdown, server) = spawn_server_with(socket.clone(), Some("main"), |_| {});
        let client = Arc::new(connected(&socket).await);

        // `-R PORT:/path`: the target is this machine's socket.
        let spec = ForwardSpec {
            listen_host: "127.0.0.1".to_owned(),
            listen_port: 0,
            host: here.to_str().unwrap().to_owned(),
            port: 0,
        };
        let listener = forward::listen(&client, spec).await.unwrap();
        let port = listener.spec.listen_port;
        let connecting = tokio::spawn(exchange(port, "here"));
        let id = tokio::time::timeout(WAIT, async {
            loop {
                let accepted = client.take_events().iter().find_map(|event| {
                    match forward::listener_event(event)? {
                        ListenerEvent::Accepted { forward, .. } => Some(forward),
                        ListenerEvent::Stopped { .. } => None,
                    }
                });
                if let Some(id) = accepted {
                    return id;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the server accepted the connection");
        forward::serve_accepted(
            &client,
            id,
            &forward::LocalTarget::Unix(here.to_str().unwrap().to_owned()),
        )
        .await
        .unwrap();
        connecting.await.unwrap();

        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
