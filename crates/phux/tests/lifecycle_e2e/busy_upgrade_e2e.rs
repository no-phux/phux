//! Upgrading a server that is in use: requests and exits that arrive while
//! the handoff is prepared.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;
use phux_client::org::{self, OrgOutcome};
use phux_protocol::ids::{OperationId, ResourceId, SessionKey};
use phux_protocol::wire::frame::{Command, FrameKind, LaunchSpec, SessionLifetime};

use crate::common::{self, ServerGuard};

fn start() -> ServerGuard {
    ServerGuard::builder("busyupg")
        .seed_command("exec sleep 600")
        .start()
}

fn exists(server: &ServerGuard, pane: u64) -> bool {
    server.run(&["snapshot", &format!("@{pane}")]).0 == 0
}

/// Clients that ask at once, and sessions each keeps open. Every session has
/// a pane, and the machine has few terminals for everyone on it, so their
/// number must not depend on how long the upgrades take.
const CLIENTS: u8 = 6;
const OPEN: usize = 4;

/// Whatever the server confirmed while it was upgrading is there afterwards:
/// a session with its running pane, a value written. A request it never
/// answered may be lost.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn nothing_confirmed_during_an_upgrade_is_lost() {
    let server = start();
    let done = AtomicBool::new(false);
    let confirmed_so_far = AtomicUsize::new(0);
    let confirmed: Vec<_> = std::thread::scope(|scope| {
        let clients: Vec<_> = (0..CLIENTS)
            .map(|client| {
                let (server, done, count) = (&server, &done, &confirmed_so_far);
                scope.spawn(move || ask_until(server, client, done, count))
            })
            .collect();
        // Also when something below fails: they would ask forever.
        let end = End(&done);
        std::thread::sleep(Duration::from_millis(100));
        for _ in 0..2 {
            server.upgrade();
        }
        // With few panes an upgrade leaves little time to lose anything in.
        // For this one the server waits a second to be heard before it goes.
        let noisy = noisy_pane(&server);
        let before = confirmed_so_far.load(Ordering::Relaxed);
        let stalled = common::runtime();
        let _stalled = stalled.block_on(ask_and_stop_reading(&server, noisy));
        assert!(
            common::eventually(Duration::from_secs(20), || starts(&server) == 4),
            "the upgrade went on"
        );
        // They were at it when it began, and are again after it.
        let begun = confirmed_so_far.load(Ordering::Relaxed);
        assert!(
            begun > before,
            "nobody asked while the last one was asked for"
        );
        let again = || confirmed_so_far.load(Ordering::Relaxed) > begun + usize::from(CLIENTS);
        assert!(
            common::eventually(Duration::from_secs(20), again),
            "nobody asked after the last upgrade"
        );
        drop(end);
        let answers = clients.into_iter().map(|client| client.join().unwrap());
        answers.collect()
    });
    let open: Vec<_> = confirmed.iter().flat_map(|all| &all.open).collect();
    let written: Vec<_> = confirmed.iter().flat_map(|all| &all.written).collect();
    let closed: usize = confirmed.iter().map(|all| all.closed).sum();
    assert!(!open.is_empty() && !written.is_empty(), "nothing ran");
    assert!(open.len() <= usize::from(CLIENTS) * OPEN, "{}", open.len());
    let gone = open
        .iter()
        .filter(|(name, _)| server.run(&["snapshot", name]).0 != 0)
        .map(|(name, _)| name);
    let missed = confirmed.iter().flat_map(|all| &all.lost);
    let lost: Vec<_> = gone.chain(missed).collect();
    assert!(lost.is_empty(), "{lost:?} of {}", open.len() + closed);
    let keys: Vec<&str> = written.iter().map(|key| key.as_str()).collect();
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
    let noisy = noisy_pane(&server);
    let runtime = common::runtime();
    let _stalled = runtime.block_on(ask_and_stop_reading(&server, noisy));
    // One request may meet the exec itself and lose its connection.
    let asked = Instant::now();
    let (_, _, first) = server.run(&["ls"]);
    let waited = asked.elapsed();
    assert!(waited < Duration::from_secs(8), "{waited:?}: {first}");
    assert!(
        common::eventually(Duration::from_secs(5), || starts(&server) == 2),
        "the upgrade went on"
    );
    assert!(common::eventually(Duration::from_secs(5), || exists(
        &server,
        u64::from(noisy)
    )));
}

fn noisy_pane(server: &ServerGuard) -> u32 {
    let noisy = ["spawn", "--json", "--", "sh", "-c", "exec yes"];
    let noisy = common::Out::of(&mut server.cmd_global(&noisy)).json();
    u32::try_from(noisy["terminal_id"].as_u64().unwrap()).unwrap()
}

/// How often a server process has begun, the first one included.
fn starts(server: &ServerGuard) -> usize {
    let log = server.xdg.state.join("phux-dev/server-starts.log");
    std::fs::read_to_string(&log).unwrap().lines().count()
}

/// Attach to a pane that never stops writing, ask for an upgrade, and read
/// nothing of it.
async fn ask_and_stop_reading(server: &ServerGuard, noisy: u32) -> Connection {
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
}

/// Tells the clients to stop when it goes.
struct End<'a>(&'a AtomicBool);

impl Drop for End<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What the server confirmed to one client.
#[derive(Default)]
struct Confirmed {
    /// Sessions that are still open, the oldest first.
    open: VecDeque<(String, SessionKey)>,
    /// How many were there with their pane when the client closed them.
    closed: usize,
    /// Those that were not.
    lost: Vec<String>,
    written: Vec<String>,
}

fn operation(kind: u8, client: u8, n: u64) -> OperationId {
    let bytes = [[kind + client; 8], n.to_be_bytes()].concat();
    OperationId::new(bytes.try_into().unwrap()).unwrap()
}

/// Create sessions and write values over one connection, redialing when an
/// upgrade drops it. The oldest session is closed before another is opened,
/// which also shows that it was there. A request that got no answer is sent
/// again under the same operation, so none is left that nobody knows of.
/// `count` rises with every session that is confirmed.
fn ask_until(
    server: &ServerGuard,
    client: u8,
    done: &AtomicBool,
    count: &AtomicUsize,
) -> Confirmed {
    let mut all = Confirmed::default();
    common::runtime().block_on(async {
        let mut link = None;
        let (mut n, mut session, mut close) = (0_u64, 1, 1);
        // Only the end of the last upgrade ends this, however long it takes.
        while !done.load(Ordering::Relaxed) {
            n += 1;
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
            all.written.push(key);
            if all.open.len() >= OPEN {
                let (name, key) = all.open[0].clone();
                let kill = Command::SessionKill {
                    operation: operation(100, client, close),
                    session: key,
                };
                let Ok((outcome, _)) = org::request(&mut conn, 2, kill).await else {
                    continue;
                };
                let was_there = matches!(
                    outcome,
                    OrgOutcome::Committed(receipt) if receipt.members != Some(0)
                );
                close += 1;
                all.open.pop_front();
                if was_there {
                    all.closed += 1;
                } else {
                    all.lost.push(name);
                }
            }
            let name = format!("busy-{client}-{session}");
            let create = Command::SessionCreate {
                operation: operation(1, client, session),
                name: name.clone(),
                lifetime: SessionLifetime::Persistent,
                attrs: Vec::new(),
                launch: Some(Box::new(LaunchSpec::new(vec!["/bin/cat".to_owned()]))),
            };
            let Ok((outcome, _)) = org::request(&mut conn, 3, create).await else {
                continue;
            };
            session += 1;
            if let OrgOutcome::Committed(receipt) = outcome
                && let Some(key) = receipt.session
            {
                all.open.push_back((name, key));
                count.fetch_add(1, Ordering::Relaxed);
            }
            link = Some(conn);
        }
    });
    all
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
