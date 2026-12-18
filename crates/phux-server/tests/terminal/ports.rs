//! `phux.ports/v1`: a pane whose program opens a TCP listener gets a record
//! naming it, pushed to a metadata subscriber, and the list empties when the
//! listener goes.

use std::time::Duration;

use phux_core::process::{PortFamily, PortsRecord};
use phux_protocol::wire::frame::{FrameKind, RESOURCE_PORTS_KEY, Scope, SpawnResult};
use phux_server_testkit::{Spawn, recv_until_deadline, run_local, send_frame, spawn_resource};
use tokio::net::UnixStream;

/// The full identity recheck is 5 s; a hang guard well past it.
const DEADLINE: Duration = Duration::from_secs(30);

/// Set for the pane program [`listener_child`] runs as.
const CHILD_ENV: &str = "PHUX_TEST_PANE_LISTENER";

/// Not a test of its own: the program the live test runs in a pane. It
/// listens on a loopback port until Enter, then exits.
#[test]
#[ignore = "runs only as the pane program of the live test"]
fn listener_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let _ = std::io::stdin().read_line(&mut String::new());
    drop(listener);
}

/// The next `phux.ports/v1` value pushed for `scope` that satisfies `done`.
async fn next_ports(
    stream: &mut UnixStream,
    scope: &Scope,
    done: impl Fn(&PortsRecord) -> bool,
) -> Option<PortsRecord> {
    let deadline = tokio::time::Instant::now() + DEADLINE;
    recv_until_deadline(stream, deadline, |_, frame| match frame {
        FrameKind::MetadataChanged {
            scope: changed,
            key,
            value: Some(value),
            ..
        } if &changed == scope && key == RESOURCE_PORTS_KEY => {
            let record: PortsRecord = serde_json::from_slice(&value).expect("a ports record");
            done(&record).then_some(record)
        }
        _ => None,
    })
    .await
}

#[test]
fn a_pane_that_listens_reports_its_port_and_loses_it_when_it_stops() {
    run_local(async {
        let (mut stream, _server) = super::common::server_and_client().await;

        // The shell waits for Enter before starting the listener: a subscription
        // only receives changes, so binding at spawn can lose the first push.
        let exe = std::env::current_exe().unwrap();
        let script = format!(
            "read _; \"{}\" --exact ports::listener_child --ignored --test-threads=1; read _",
            exe.display()
        );
        let spawn = Spawn {
            env: Some(vec![(CHILD_ENV.to_owned(), "1".to_owned())]),
            ..Spawn::command(&["/bin/sh", "-c", &script])
        };
        let SpawnResult::Ok(pane) = spawn_resource(&mut stream, 2, spawn).await else {
            panic!("spawn failed");
        };
        let scope = Scope::Resource(pane.clone());
        let subscribe = phux_server_testkit::subscribe_metadata(scope.clone(), RESOURCE_PORTS_KEY);
        send_frame(&mut stream, &subscribe).await;
        let enter = phux_server_testkit::input_key(
            pane,
            super::common::named_key(phux_protocol::input::key::PhysicalKey::Enter),
        );
        send_frame(&mut stream, &enter).await;
        let record = next_ports(&mut stream, &scope, |record| !record.ports.is_empty())
            .await
            .expect("phux.ports/v1 never reported the listener");
        let [entry] = record.ports.as_slice() else {
            panic!("one listener, got {record:?}");
        };
        assert_eq!(entry.family, PortFamily::Ipv4);
        assert!(entry.is_loopback(), "{entry:?}");
        // It is a real listener: a connection is accepted.
        std::net::TcpStream::connect((entry.address, entry.port)).expect("connect");

        // Enter stops the listener; the shell stays, now listening on nothing.
        send_frame(&mut stream, &enter).await;
        let cleared = next_ports(&mut stream, &scope, |record| record.ports.is_empty()).await;
        assert!(cleared.is_some(), "listener removal not reported");
    });
}
