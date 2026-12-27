//! Fixtures the live forward tests share: a client that attaches to nothing,
//! status waits, and loopback sockets.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use phux_client_runtime::control::{ControlOptions, Event, Status, forward};
use phux_client_runtime::local_forward::{EnsureError, LocalForwards, Port, Report};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_old_server::eventually;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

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

/// A port nothing here listens on, another one with each call.
pub(super) fn free_port() -> u16 {
    let [port] = free_ports();
    port
}

/// Different ports nothing here listens on: each is held until all are chosen. They lie below those
/// that a system gives to whoever asks for any port, so nobody gets one between here and its use.
pub(super) fn free_ports<const N: usize>() -> [u16; N] {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    // Tests that run beside each other have process ids beside each other.
    let first = 20_000 + u16::try_from(std::process::id() % 600).unwrap() * 20;
    let mut free = std::iter::from_fn(|| Some(first + NEXT.fetch_add(1, Ordering::Relaxed)))
        .take(2_000)
        .filter_map(|port| Some((std::net::TcpListener::bind(("127.0.0.1", port)).ok()?, port)));
    let held = [(); N].map(|()| free.next().expect("a free port"));
    held.map(|(_, port)| port)
}

/// Forward a port that no forward here has yet, on its own number: the port,
/// and where it listens. Another program may take a free port first, so this
/// goes on to the next one.
pub(super) fn forward_free_port(forwards: &LocalForwards) -> (u16, SocketAddr) {
    loop {
        let port = free_port();
        if forwards.list().iter().any(|f| f.remote.port == port) {
            continue;
        }
        match forwards.ensure(port, Port::Same) {
            Err(EnsureError::PortTaken(_)) => {}
            ensured => return (port, ensured.unwrap()),
        }
    }
}

/// A target that sends a greeting, then echoes until its peer finishes.
pub(super) async fn echo(greeting: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                stream.write_all(greeting.as_bytes()).await.unwrap();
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

/// Take the client's events, without acting on them, until one is a
/// `forward_stopped`; they are handed over later in the order they came.
pub(super) async fn events_until_stopped(client: &Client) -> Vec<Event> {
    let mut held = Vec::new();
    tokio::time::timeout(WAIT, async {
        loop {
            held.extend(client.take_events());
            let stopped = held.iter().any(|event| {
                matches!(
                    forward::listener_event(event),
                    Some(forward::ListenerEvent::Stopped { .. })
                )
            });
            if stopped {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the stop arrived");
    held
}

/// Write `len` patterned bytes through `app`, close its write half and read
/// it to the end while writing; panics unless the echo returns them all.
pub(super) async fn assert_echoes(app: &mut TcpStream, len: u32) {
    let sent: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    let (mut rd, mut wr) = app.split();
    let upload = async {
        wr.write_all(&sent).await.unwrap();
        wr.shutdown().await.unwrap();
    };
    let download = async {
        let mut received = Vec::new();
        rd.read_to_end(&mut received).await.unwrap();
        received
    };
    let ((), received) = tokio::join!(upload, download);
    assert_eq!(received.len(), sent.len());
    assert!(received == sent, "the bytes differ");
}
