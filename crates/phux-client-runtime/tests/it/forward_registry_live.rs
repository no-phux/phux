//! The listener registry against a real server and real TCP sockets: a
//! reverse forward carries a connection made on the server's port to a
//! target here, another client lists and stops it, its owner hears, and
//! after the server comes back the owner listens on the same port again.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::control::forward::{self, ListenerEvent};
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::runtime::Listener;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::forward::{ForwardDirection, ForwardSpec};
use phux_server_testkit::{run_local, spawn_server};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

const WAIT: Duration = Duration::from_secs(20);

fn browsing(name: &str) -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: name.to_owned(),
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

/// Wakes the test whenever the client has something new.
struct Activity(Notify);

impl Listener for Activity {
    fn on_activity(&self) {
        self.0.notify_one();
    }
}

/// A client and the wake-up its events and status changes ring.
fn connect(socket: &std::path::Path, name: &str) -> (Arc<Client>, Arc<Activity>) {
    let client = Arc::new(Runtime::connect(Target::uds(socket), browsing(name)).unwrap());
    let activity = Arc::new(Activity(Notify::new()));
    client.set_listener(activity.clone());
    (client, activity)
}

/// Wait, woken by `activity`, until `found` picks something out of the
/// client's events or status.
async fn until<T>(
    client: &Client,
    activity: &Activity,
    mut found: impl FnMut(&Client, Vec<phux_client_runtime::control::Event>) -> Option<T>,
) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            let notified = activity.0.notified();
            if let Some(value) = found(client, client.take_events()) {
                return value;
            }
            notified.await;
        }
    })
    .await
    .expect("the client never got there")
}

async fn attached(client: &Client, activity: &Activity) {
    until(client, activity, |client, _| {
        (client.status() == Status::Attached).then_some(())
    })
    .await;
}

async fn listener_event(client: &Client, activity: &Activity) -> ListenerEvent {
    until(client, activity, |_, events| {
        events.iter().find_map(forward::listener_event)
    })
    .await
}

/// A target that echoes each connection until its peer finishes.
async fn echo() -> u16 {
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

fn spec(listen_port: u16, port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port,
    }
}

#[test]
fn a_reverse_forward_reaches_a_target_here_and_another_client_stops_it() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let (owner, owner_activity) = connect(&socket, "phux-forward");
        let (other, other_activity) = connect(&socket, "phux-forward-ls");
        attached(&owner, &owner_activity).await;
        attached(&other, &other_activity).await;
        assert!(owner.with_control(|control| control.forward_registry_supported()));

        let target = echo().await;
        let listener = forward::listen(&owner, spec(0, target)).await.unwrap();
        assert_eq!(listener.direction, ForwardDirection::Remote);
        let port = listener.spec.listen_port;

        // A program on the server's machine connects to the server's port.
        let mut app = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let ListenerEvent::Accepted {
            listener: from,
            forward: id,
        } = listener_event(&owner, &owner_activity).await
        else {
            panic!("expected a connection");
        };
        assert_eq!(from, listener.id);
        let serving = {
            let owner = Arc::clone(&owner);
            let target = tcp("localhost", target);
            tokio::spawn(async move { forward::serve_accepted(&owner, id, &target).await })
        };
        let sent: Vec<u8> = (0..512 * 1024_u32).map(|i| (i % 251) as u8).collect();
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
        assert!(received == sent, "the bytes differ");
        assert_eq!(serving.await.unwrap(), Ok(()));

        // Another client lists it, with what it carried, and stops it.
        let listed = forward::list(&other).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].client_name, "phux-forward");
        let traffic = listed[0].traffic.unwrap();
        assert_eq!(
            (traffic.to_target, traffic.from_target),
            (512 * 1024, 512 * 1024)
        );
        forward::stop(&other, listener.id).await.unwrap();
        assert_eq!(
            listener_event(&owner, &owner_activity).await,
            ListenerEvent::Stopped {
                listener: listener.id
            }
        );
        assert!(forward::list(&other).await.unwrap().is_empty());

        // A target that does not answer ends the accepted connection.
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_port = dead.local_addr().unwrap().port();
        drop(dead);
        let listener = forward::listen(&owner, spec(0, dead_port)).await.unwrap();
        let mut app = TcpStream::connect(("127.0.0.1", listener.spec.listen_port))
            .await
            .unwrap();
        let ListenerEvent::Accepted { forward: id, .. } =
            listener_event(&owner, &owner_activity).await
        else {
            panic!("expected a connection");
        };
        let refused = forward::serve_accepted(&owner, id, &tcp("127.0.0.1", dead_port)).await;
        assert!(
            matches!(&refused, Err(forward::ForwardError::Local(why)) if why.starts_with("cannot connect to 127.0.0.1:")),
            "{refused:?}"
        );
        let mut end = [0; 1];
        assert_eq!(app.read(&mut end).await.unwrap(), 0, "the connection ended");

        // The server restarts: registrations do not survive it, and the
        // owner listens on the same port again once it is back.
        let port = listener.spec.listen_port;
        drop(shutdown);
        server.await.unwrap().unwrap();
        until(&owner, &owner_activity, |client, _| {
            (client.status() != Status::Attached).then_some(())
        })
        .await;
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        attached(&owner, &owner_activity).await;
        let again = forward::listen(&owner, spec(port, target)).await.unwrap();
        assert_eq!(again.spec.listen_port, port);
        assert_eq!(forward::list(&owner).await.unwrap().len(), 1);

        owner.close();
        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

fn tcp(host: &str, port: u16) -> forward::LocalTarget {
    forward::LocalTarget::Tcp {
        host: host.to_owned(),
        port,
    }
}
