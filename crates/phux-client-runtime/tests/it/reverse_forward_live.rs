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
use phux_client_runtime::reverse_forward::ReverseForwards;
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

#[test]
fn a_lost_port_after_a_restart_drops_only_itself_and_never_a_stale_id() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "phux-forward").await;
        let (lost_port, kept_port) = (free_port(), free_port());
        let mut reverses =
            ReverseForwards::new(owner.clone(), vec![spec(lost_port), spec(kept_port)]);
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
