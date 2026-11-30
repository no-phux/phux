//! `ReverseForwards` across a server restart: listener ids start again on
//! the new server, so an id from before must never name a listener now. A
//! port the new server cannot take is dropped, the rest listen again, and
//! another client's listeners, holding the very ids this one used to, are
//! left alone.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::time::Duration;

use phux_client_runtime::control::forward;
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::reverse_forward::{ReverseEvent, ReverseForwards, ReverseSpec};
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::forward::ForwardSpec;
use phux_server_testkit::{eventually, run_local, spawn_server};
use tempfile::TempDir;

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

async fn wait_for(client: &Client, status: Status) {
    eventually(
        &format!("status {status:?}"),
        Duration::from_secs(20),
        Duration::from_millis(10),
        || (client.status() == status).then_some(()),
    )
    .await;
}

async fn connected(socket: &std::path::Path, name: &str) -> Client {
    let client = Runtime::connect(Target::uds(socket), browsing(name)).unwrap();
    wait_for(&client, Status::Attached).await;
    client
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn spec(listen_port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port: 9,
    }
}

fn reverse(listen_port: u16) -> ReverseSpec {
    ReverseSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        target: forward::LocalTarget::Tcp {
            host: "localhost".to_owned(),
            port: 9,
        },
    }
}

#[test]
fn a_lost_port_after_a_restart_drops_only_itself_and_never_a_stale_id() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "phux-forward").await;
        let (lost_port, kept_port) = (free_port(), free_port());
        let mut reverses =
            ReverseForwards::new(owner.clone(), vec![reverse(lost_port), reverse(kept_port)]);
        reverses.start().await.unwrap();
        let before: Vec<u64> = reverses.listening().iter().map(|(_, l)| l.id).collect();

        // The server restarts and numbers listeners from the start again.
        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for(&owner, Status::Connecting).await;
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for(&owner, Status::Attached).await;

        // Another client takes the ids this one held before.
        let other = connected(&socket, "other").await;
        let mut theirs = Vec::new();
        while theirs.len() < before.len() {
            theirs.push(forward::listen(&other, spec(0)).await.unwrap().id);
        }
        assert_eq!(theirs, before, "the new server reuses the old numbers");
        // And another program takes one of this client's ports.
        let squatter = std::net::TcpListener::bind(("127.0.0.1", lost_port)).unwrap();

        let failed = reverses.relisten().await;
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].spec.listen_port, lost_port);
        let held = reverses.listening();
        assert_eq!(held.len(), 1, "the other port listens again");
        assert_eq!(held[0].1.spec.listen_port, kept_port);
        assert!(!reverses.is_done());

        // The other client's listeners, with the old ids, are untouched.
        let listed: Vec<u64> = forward::list(&other)
            .await
            .unwrap()
            .iter()
            .map(|l| l.id)
            .collect();
        for id in &theirs {
            assert!(listed.contains(id), "listener {id} survived: {listed:?}");
        }
        assert!(listed.contains(&held[0].1.id));

        drop(squatter);
        owner.close();
        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

/// Take the client's events, without acting on them, until one is a
/// `forward_stopped`; they are handed over later in the order they came.
async fn events_until_stopped(client: &Client) -> Vec<phux_client_runtime::control::Event> {
    let mut held = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), async {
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

/// A reconnect that flaps: a re-listen the connection loses again before
/// the answer drops nothing, and the next reconnect listens again.
#[test]
fn a_relisten_the_connection_loses_is_retried_not_dropped() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "phux-forward").await;
        let port = free_port();
        let mut reverses = ReverseForwards::new(owner.clone(), vec![reverse(port)]);
        reverses.start().await.unwrap();

        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for(&owner, Status::Connecting).await;
        // Down: the listen fails on the connection, not on the server.
        assert_eq!(reverses.relisten().await, []);
        assert!(reverses.listening().is_empty());
        assert!(!reverses.is_done(), "nothing was refused");

        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for(&owner, Status::Attached).await;
        assert_eq!(reverses.relisten().await, []);
        let held = reverses.listening();
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].1.spec.listen_port, port);

        owner.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

/// A stop that arrived before a reconnect, and is handed over only after
/// it, still closes that listener for good: the reconnect does not listen
/// on it again.
#[test]
fn a_stop_from_before_a_reconnect_keeps_the_listener_closed() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "phux-forward").await;
        let other = connected(&socket, "other").await;
        let mut reverses = ReverseForwards::new(owner.clone(), vec![reverse(free_port())]);
        reverses.start().await.unwrap();
        let id = reverses.listening()[0].1.id;
        forward::stop(&other, id).await.unwrap();
        let mut queued = events_until_stopped(&owner).await;

        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for(&owner, Status::Connecting).await;
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for(&owner, Status::Attached).await;
        queued.extend(owner.take_events());

        let closed: Vec<_> = queued
            .iter()
            .filter_map(|event| reverses.handle_event(event))
            .collect();
        assert!(
            matches!(closed.as_slice(), [ReverseEvent::Closed { .. }]),
            "{closed:?}"
        );
        assert_eq!(reverses.relisten().await, []);
        assert!(reverses.listening().is_empty());
        assert!(reverses.is_done());

        owner.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
