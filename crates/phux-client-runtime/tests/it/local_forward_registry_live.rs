//! `LocalForwards` and the server's forward registry over a real socket:
//! each listener is announced, so another client lists it; a stop from that
//! client closes it here; a local close withdraws it; a reconnect announces
//! the rest again.

#![allow(clippy::expect_used, reason = "test assertions")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
#![allow(clippy::panic, reason = "test assertions")]

use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::control::forward;
use phux_client_runtime::control::{ControlOptions, Status};
use phux_client_runtime::local_forward::{LocalForwards, Port, Report};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::forward::{ForwardDirection, ForwardListener};
use phux_server_testkit::{eventually, run_local, spawn_server};
use tempfile::TempDir;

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

async fn connected(socket: &std::path::Path, name: &str) -> Client {
    let client = Runtime::connect(Target::uds(socket), browsing(name)).unwrap();
    wait_for(&client, Status::Attached).await;
    client
}

async fn wait_for(client: &Client, status: Status) {
    eventually(
        &format!("status {status:?}"),
        WAIT,
        Duration::from_millis(10),
        || (client.status() == status).then_some(()),
    )
    .await;
}

/// The listeners `other` sees once `ready` holds for them.
async fn listed_until(
    other: &Client,
    what: &str,
    ready: impl Fn(&[ForwardListener]) -> bool + Sync,
) -> Vec<ForwardListener> {
    tokio::time::timeout(WAIT, async {
        loop {
            let listed = forward::list(other).await.unwrap();
            if ready(&listed) {
                return listed;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("never listed {what}"))
}

/// Feed `forwards` the owner's events until it closes a forward another
/// client stopped.
async fn remote_stop(
    owner: &Client,
    forwards: &LocalForwards,
) -> phux_client_runtime::local_forward::Forward {
    tokio::time::timeout(WAIT, async {
        loop {
            for event in owner.take_events() {
                if let Some(stopped) = forwards.handle_event(&event).pop() {
                    return stopped;
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the stop never arrived")
}

fn no_report() -> Report {
    Arc::new(|_| {})
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn every_local_forward_is_announced_listed_and_stopped_from_another_client() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "rune").await;
        let other = connected(&socket, "phux-forward-ls").await;
        let forwards = LocalForwards::new(owner.clone(), no_report()).unwrap();

        let kept_port = free_port();
        let stopped_port = free_port();
        let kept = forwards.ensure(kept_port, Port::Same).unwrap();
        let stopped = forwards.ensure(stopped_port, Port::Same).unwrap();
        let listed = listed_until(&other, "both forwards", |listed| listed.len() == 2).await;
        assert!(
            listed
                .iter()
                .all(|l| l.direction == ForwardDirection::Local)
        );
        assert!(listed.iter().all(|l| l.client_name == "rune"));
        let ports: Vec<u16> = listed.iter().map(|l| l.spec.listen_port).collect();
        assert_eq!(ports, [kept.port(), stopped.port()]);
        assert_eq!(
            listed[0].spec.port, kept_port,
            "it reaches the same port there"
        );

        // Another client stops one: it closes here, and the port is free.
        let id = listed[1].id;
        forward::stop(&other, id).await.unwrap();
        let closed = remote_stop(&owner, &forwards).await;
        assert_eq!(closed.local, stopped);
        assert_eq!(forwards.list().len(), 1);
        assert!(
            std::net::TcpListener::bind(stopped).is_ok(),
            "{stopped} is free"
        );

        // A forward closed here leaves the server's list too.
        forwards.close(kept);
        listed_until(&other, "nothing", <[_]>::is_empty).await;

        // After a reconnect the forwards still running are announced again.
        let again = forwards.ensure(kept_port, Port::Same).unwrap();
        listed_until(&other, "the new forward", |listed| listed.len() == 1).await;
        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for(&owner, Status::Connecting).await;
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for(&owner, Status::Attached).await;
        let other = connected(&socket, "phux-forward-ls").await;
        for event in owner.take_events() {
            assert_eq!(forwards.handle_event(&event), []);
        }
        let listed = listed_until(&other, "the forward again", |listed| listed.len() == 1).await;
        assert_eq!(listed[0].spec.listen_port, again.port());

        drop(forwards);
        owner.close();
        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

/// A stop that arrived before a reconnect, and is handed over only after
/// it, still closes that forward here: the reconnect does not announce it
/// again.
#[test]
fn a_stop_from_before_a_reconnect_closes_the_forward_here() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        let owner = connected(&socket, "rune").await;
        let other = connected(&socket, "phux-forward-ls").await;
        let forwards = LocalForwards::new(owner.clone(), no_report()).unwrap();
        let local = forwards.ensure(free_port(), Port::Same).unwrap();
        let listed = listed_until(&other, "the forward", |listed| listed.len() == 1).await;
        forward::stop(&other, listed[0].id).await.unwrap();

        // The stop is queued, not yet handed over, when the server restarts.
        let mut queued = Vec::new();
        tokio::time::timeout(WAIT, async {
            loop {
                queued.extend(owner.take_events());
                let stopped = queued.iter().any(|event| {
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
        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for(&owner, Status::Connecting).await;
        let (shutdown, server) = spawn_server(socket.clone(), Some("main"));
        wait_for(&owner, Status::Attached).await;
        queued.extend(owner.take_events());

        let closed: Vec<_> = queued
            .iter()
            .flat_map(|event| forwards.handle_event(event))
            .collect();
        assert_eq!(closed.len(), 1, "{closed:?}");
        assert_eq!(closed[0].local, local);
        assert!(forwards.list().is_empty());
        let other = connected(&socket, "phux-forward-ls").await;
        assert!(
            forward::list(&other).await.unwrap().is_empty(),
            "not announced again"
        );

        drop(forwards);
        owner.close();
        other.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
