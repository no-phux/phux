//! Fixtures the live forward tests share: a client that attaches to nothing,
//! status waits, and loopback sockets.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::local_forward::Report;
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_server_testkit::eventually;
use tokio::net::TcpListener;

pub(super) const WAIT: Duration = Duration::from_secs(20);

/// A connection that attaches to nothing, as `phux forward` makes.
pub(super) fn browsing(name: &str) -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: name.to_owned(),
            attach: None,
            viewport: (0, 0),
            ..ControlOptions::default()
        },
        connect: ConnectOptions {
            // A local socket comes back in well under a second.
            ladder: Ladder::AGENT_VERB,
            ..ConnectOptions::default()
        },
    }
}

pub(super) async fn wait_for(client: &Client, status: Status) {
    eventually(
        &format!("status {status:?}"),
        WAIT,
        Duration::from_millis(10),
        || (client.status() == status).then_some(()),
    )
    .await;
}

pub(super) async fn connected(socket: &Path, name: &str) -> Client {
    let client = Runtime::connect(Target::uds(socket), browsing(name)).unwrap();
    wait_for(&client, Status::Attached).await;
    client
}

/// A port nothing here listens on, as the system just handed it out.
pub(super) fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A target that echoes each connection until its peer finishes.
pub(super) async fn echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut rd, mut wr) = stream.split();
                let _ = tokio::io::copy(&mut rd, &mut wr).await;
            });
        }
    });
    port
}

pub(super) fn no_report() -> Report {
    Arc::new(|_| {})
}
