//! Real-server proof that a browsing client (`attach: None`, as Rune connects)
//! is counted as an attached client once it selects a session, both on first
//! launch and after a server restart.

use std::time::{Duration, Instant};

use phux_client_runtime::control::{ControlOptions, SessionRecovery, Status};
use phux_client_runtime::reconnect::Ladder;
use phux_client_runtime::{Client, ClientOptions, ConnectOptions, Runtime, Target};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, FrameKind, StateScope,
};
use phux_server_testkit::{recv_until, run_local, send_frame, wait_for_socket};
use tempfile::TempDir;

const DEADLINE: Duration = Duration::from_secs(20);

async fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    phux_server_testkit::eventually(what, DEADLINE, Duration::from_millis(10), || {
        ready().then_some(())
    })
    .await;
}

async fn wait_for_status(client: &Client, status: Status) {
    let mut idle = Instant::now();
    let mut seen = client.status();
    loop {
        let now = client.status();
        if now == status {
            return;
        }
        if now != seen {
            seen = now;
            idle = Instant::now();
        }
        assert!(idle.elapsed() < DEADLINE, "timed out awaiting {status:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn spawn_durable_server(
    socket: &std::path::Path,
    dir: &std::path::Path,
) -> phux_server_testkit::ServerHandles {
    let store = dir.join("org.v1.sqlite3");
    phux_server_testkit::spawn_server_with(socket.to_path_buf(), Some("main"), move |config| {
        config.org_store = phux_server::OrgStoreLocation::Path(store);
    })
}

async fn query_attached_clients(socket: &std::path::Path, session: &str) -> u16 {
    let mut stream = wait_for_socket(socket, DEADLINE).await;
    send_frame(
        &mut stream,
        &FrameKind::Command {
            request_id: 1,
            command: Command::GetState {
                scope: StateScope::Server,
            },
        },
    )
    .await;
    recv_until(&mut stream, |_, frame| match frame {
        FrameKind::CommandResult {
            request_id: 1,
            result: CommandResult::OkWith(CommandValue::State(snapshot)),
        } => snapshot
            .sessions
            .iter()
            .find(|row| row.name == session)
            .map(|row| row.attached_client_count),
        _ => None,
    })
    .await
}

fn rune_like_options() -> ClientOptions {
    ClientOptions {
        control: ControlOptions {
            client_name: "phux-rune-e2e".to_owned(),
            attach: None,
            viewport: (0, 0),
            session_recovery: SessionRecovery::CallerValidated,
            ..ControlOptions::default()
        },
        connect: ConnectOptions {
            ladder: Ladder::AGENT_VERB,
            ..ConnectOptions::default()
        },
    }
}

#[test]
fn browsing_client_is_counted_as_attached_after_selecting_a_session_and_after_restart() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_durable_server(&socket, tmp.path());

        let client =
            Runtime::connect(Target::uds(&socket), rune_like_options()).expect("connect browsing");
        wait_for_status(&client, Status::Attached).await;
        wait_until("main session listed", || {
            client
                .topology()
                .is_some_and(|topology| topology.session_named("main").is_some())
        })
        .await;

        assert_eq!(
            query_attached_clients(&socket, "main").await,
            0,
            "browsing alone must not count as attached"
        );

        let epoch = client.connection_epoch();
        client.attach_session(AttachTarget::ByName("main".to_owned()));
        wait_until("server session attach completes", || {
            client.with_control(|control| control.attached_session().is_some())
        })
        .await;
        assert_eq!(
            client.connection_epoch(),
            epoch,
            "promoting a browsing connection must not redial"
        );
        assert_eq!(
            query_attached_clients(&socket, "main").await,
            1,
            "server must count the client once it selects a session"
        );

        // Restart the server: CallerValidated reconnects as browsing again, and
        // re-selecting the session re-anchors the server-side attach.
        drop(shutdown);
        server.await.unwrap().unwrap();
        wait_for_status(&client, Status::Connecting).await;

        let (shutdown, server) = spawn_durable_server(&socket, tmp.path());
        wait_until("reconnected browsing inventory", || {
            client.connection_epoch() > epoch
                && client.status() == Status::Attached
                && client
                    .topology()
                    .is_some_and(|topology| topology.session_named("main").is_some())
        })
        .await;
        assert_eq!(
            client.with_control(|control| control.attached_session()),
            None
        );

        let next_epoch = client.connection_epoch();
        client.attach_session(AttachTarget::ByName("main".to_owned()));
        wait_until("post-restart session attach completes", || {
            client.with_control(|control| control.attached_session().is_some())
        })
        .await;
        assert_eq!(client.connection_epoch(), next_epoch);
        assert_eq!(
            query_attached_clients(&socket, "main").await,
            1,
            "server must count the client again after restart"
        );

        client.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}

/// Make session `name` running `argv` from a raw socket, then leave it.
async fn create_session(socket: &std::path::Path, name: &str, argv: &[&str]) {
    let mut stream = wait_for_socket(socket, DEADLINE).await;
    send_frame(
        &mut stream,
        &FrameKind::Attach {
            attach_id: 1,
            target: AttachTarget::CreateIfMissing {
                name: name.to_owned(),
                command: Some(argv.iter().map(|arg| (*arg).to_owned()).collect()),
                cwd: None,
            },
            viewport: phux_protocol::wire::frame::ViewportInfo::new(80, 24),
            request_scrollback: false,
            scrollback_limit_lines: 0,
            role_policy: None,
        },
    )
    .await;
    recv_until(&mut stream, |_, frame| {
        matches!(frame, FrameKind::Attached { .. }).then_some(())
    })
    .await;
}

/// The server ends a client's event subscription with its attach, and a
/// killed session ends the attach but keeps the socket. A phone showing a
/// session that is killed must still hear about sessions that end after it:
/// it once kept listing them for good and re-sent `ATTACH` for one every
/// frame (bead phux-4hqmt.8).
#[test]
fn a_session_ending_after_the_attached_one_leaves_the_topology() {
    run_local(async {
        let tmp = TempDir::new().unwrap();
        let socket = tmp.path().join("phux.sock");
        let (shutdown, server) = spawn_durable_server(&socket, tmp.path());
        create_session(&socket, "shown", &["sh"]).await;
        create_session(&socket, "next", &["sh"]).await;

        let client =
            Runtime::connect(Target::uds(&socket), rune_like_options()).expect("connect browsing");
        wait_for_status(&client, Status::Attached).await;
        let id = |name: &str| {
            client
                .topology()
                .and_then(|topology| topology.session_named(name).map(|session| session.id))
        };
        wait_until("both sessions listed", || {
            id("shown").is_some() && id("next").is_some()
        })
        .await;
        let (shown, next) = (id("shown").unwrap(), id("next").unwrap());
        client.attach_session(AttachTarget::ById(phux_protocol::ids::SessionId::new(
            shown,
        )));
        wait_until("attached to the shown session", || {
            client.with_control(|control| control.attached_session()) == Some(shown)
        })
        .await;

        // Elsewhere (`phux kill`), the shown session goes, then the other.
        let killer =
            Runtime::connect(Target::uds(&socket), rune_like_options()).expect("connect killer");
        wait_for_status(&killer, Status::Attached).await;
        let kill = |name: &str| {
            let key = killer
                .topology()
                .and_then(|t| t.session_named(name).and_then(|s| s.key))
                .expect("keyed session");
            killer
                .with_control(|control| control.kill_session(key))
                .expect("kill");
        };
        kill("shown");
        wait_until("the shown session leaves", || {
            client
                .topology()
                .is_some_and(|t| t.session(shown).is_none())
        })
        .await;
        kill("next");
        let gone = Instant::now() + Duration::from_secs(3);
        while client.topology().is_some_and(|t| t.session(next).is_some()) {
            assert!(
                Instant::now() < gone,
                "the later-ended session is still listed"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        client.close();
        killer.close();
        drop(shutdown);
        server.await.unwrap().unwrap();
    });
}
