//! Upgrading a server that is in use: requests and exits that arrive while
//! the handoff is prepared.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;
use phux_protocol::ids::{OperationId, ResourceId};
use phux_protocol::wire::frame::{Command, CommandResult, FrameKind, LaunchSpec, SessionLifetime};

use crate::common::{self, ServerGuard};

fn start() -> ServerGuard {
    ServerGuard::builder("busyupg")
        .seed_command("exec sleep 600")
        .start()
}

fn exists(server: &ServerGuard, pane: u64) -> bool {
    server.run(&["snapshot", &format!("@{pane}")]).0 == 0
}

/// Whatever the server confirmed while it was upgrading is there afterwards:
/// a session with its running pane, a value written. A request it never
/// answered may be lost.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn nothing_confirmed_during_an_upgrade_is_lost() {
    let server = start();
    let done = AtomicBool::new(false);
    let (created, written) = std::thread::scope(|scope| {
        let clients: Vec<_> = (0..6)
            .map(|client| {
                let (server, done) = (&server, &done);
                scope.spawn(move || ask_until(server, client, done))
            })
            .collect();
        std::thread::sleep(Duration::from_millis(100));
        for _ in 0..3 {
            server.upgrade();
        }
        done.store(true, Ordering::Relaxed);
        let answers = clients.into_iter().map(|client| client.join().unwrap());
        let (created, written): (Vec<_>, Vec<_>) = answers.unzip();
        (created.concat(), written.concat())
    });
    assert!(!created.is_empty() && !written.is_empty(), "nothing ran");
    let lost: Vec<_> = (created.iter())
        .filter(|name| server.run(&["snapshot", name]).0 != 0)
        .collect();
    assert!(lost.is_empty(), "{lost:?} of {}", created.len());
    let keys: Vec<&str> = written.iter().map(String::as_str).collect();
    let kept = common::runtime().block_on(async {
        let mut conn = Connection::connect(&server.socket).await.unwrap();
        let kept = phux_client::global_metadata::read(&mut conn, &keys).await;
        kept.unwrap()
    });
    let lost = kept.iter().filter(|value| value.is_none()).count();
    assert_eq!(lost, 0, "of {} keys", keys.len());
}

/// A client that asks for the upgrade and stops reading holds up only its own
/// answer. Everyone else's requests wait for the upgrade, so it must go on.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_client_that_stops_reading_cannot_freeze_the_upgrade() {
    let server = start();
    let noisy = ["spawn", "--json", "--", "sh", "-c", "exec yes"];
    let noisy = common::Out::of(&mut server.cmd_global(&noisy)).json();
    let noisy = u32::try_from(noisy["terminal_id"].as_u64().unwrap()).unwrap();
    let runtime = common::runtime();
    let _stalled = runtime.block_on(async {
        let mut conn = Connection::connect(&server.socket).await.unwrap();
        let attach = Command::AttachResource {
            terminal_id: ResourceId::local(noisy),
            role_policy: None,
            agent_after_seq: None,
            size: None,
        };
        for (request_id, command) in [(1, attach), (2, Command::Upgrade)] {
            // Long enough for its mailbox and socket to fill.
            let ask = FrameKind::Command {
                request_id,
                command,
            };
            conn.send(&ask).await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        conn
    });
    // One request may meet the exec itself and lose its connection.
    let asked = Instant::now();
    let (_, _, first) = server.run(&["ls"]);
    let waited = asked.elapsed();
    assert!(waited < Duration::from_secs(8), "{waited:?}: {first}");
    let starts = server.xdg.state.join("phux-dev/server-starts.log");
    let resumed = || std::fs::read_to_string(&starts).unwrap().lines().count() == 2;
    assert!(
        common::eventually(Duration::from_secs(5), resumed),
        "the upgrade went on"
    );
    assert!(common::eventually(Duration::from_secs(5), || exists(
        &server,
        u64::from(noisy)
    )));
}

/// Create sessions and write values over one connection, redialing when an
/// upgrade drops it, and return the names and keys the server confirmed.
fn ask_until(server: &ServerGuard, client: u8, done: &AtomicBool) -> (Vec<String>, Vec<String>) {
    let (mut created, mut written) = (Vec::new(), Vec::new());
    common::runtime().block_on(async {
        let mut link = None;
        for n in 0_u8.. {
            if done.load(Ordering::Relaxed) || n == u8::MAX {
                break;
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
            let mut conn = match link.take() {
                Some(conn) => conn,
                None => match Connection::connect(&server.socket).await {
                    Ok(conn) => conn,
                    Err(_) => continue,
                },
            };
            let key = format!("test.busy-{client}-{n}/v1");
            let write = phux_client::global_metadata::write(&mut conn, &key, b"kept".to_vec());
            if write.await.is_err() {
                continue;
            }
            written.push(key);
            let name = format!("busy-{client}-{n}");
            let create = Command::SessionCreate {
                operation: OperationId::new(
                    [[client + 1; 8], [n + 1; 8]].concat().try_into().unwrap(),
                )
                .unwrap(),
                name: name.clone(),
                lifetime: SessionLifetime::Persistent,
                attrs: Vec::new(),
                launch: Some(Box::new(LaunchSpec::new(vec!["/bin/cat".to_owned()]))),
            };
            let Ok(reply) = conn.request(2, create).await else {
                continue;
            };
            if matches!(reply.result(), CommandResult::OkWith(_)) {
                created.push(name);
            }
            link = Some(conn);
        }
    });
    (created, written)
}

/// Panes that come and go do not keep a server from upgrading, and one that
/// stays keeps running.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_server_with_a_steady_stream_of_exits_upgrades_at_once() {
    let server = start();
    let stays = server.spawn_pane(std::path::Path::new("/bin/cat"));
    for _ in 0..3 {
        // One exit about every 0.3 s for the length of the upgrade.
        for n in 1..=20 {
            let nap = format!("sleep {}.{}", n * 3 / 10, n * 3 % 10);
            let (code, _, stderr) = common::Out::of(
                &mut server.cmd_global(&["spawn", "--json", "--", "sh", "-c", &nap]),
            )
            .into_parts();
            assert_eq!(code, 0, "{stderr}");
        }
        let answer = common::runtime().block_on(async {
            let mut conn = Connection::connect(&server.socket).await.unwrap();
            phux_client::upgrade::upgrade(&mut conn, 1).await
        });
        // One request, no retry: the ack, or the exec closing the link first.
        if let Ok((ack, _)) = answer {
            assert_eq!(ack, phux_client::upgrade::UpgradeAck::Upgrading);
        }
        assert!(common::eventually(Duration::from_secs(20), || exists(
            &server,
            u64::from(stays)
        )));
    }
}
