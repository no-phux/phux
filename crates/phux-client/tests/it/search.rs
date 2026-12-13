//! `phux search` against a production server: a word deep in one pane's
//! history is found, and a key scoped to other panes finds nothing there.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_client::search::search;
use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{FrameKind, SpawnResult};
use phux_server::policy::ConnectionGrant;
use phux_server::policy::testing::{FnPolicy, parse_scopes, scoped_grant};
use phux_server::{DEFAULT_GROUP_ID, ServerRuntime};
use tokio::time::{Instant, sleep};

const NEEDLE: &str = "needle-7f3a";
const DEADLINE: Duration = Duration::from_secs(30);

/// Spawn an unplaced pane running `script`; its id.
async fn spawn(socket: &Path, script: &str) -> ResourceId {
    let frame = FrameKind::SpawnResource {
        request_id: 1,
        group: DEFAULT_GROUP_ID,
        command: Some(vec!["/bin/sh".into(), "-c".into(), script.into()]),
        cwd: None,
        env: None,
        term: None,
        satellite: None,
        owner_terminal: None,
        agent_session: None,
        initial_size: Some((80, 24)),
        resource: None,
    };
    match phux_client::spawn::spawn_on(socket, &frame).await {
        Ok((SpawnResult::Ok(id), _)) => id,
        other => panic!("spawn failed: {other:?}"),
    }
}

/// Wait until `pane`'s screen shows `text`.
async fn shows(socket: &Path, pane: &ResourceId, text: &str) {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let screen = phux_client::snapshot::get_screen(socket, pane.clone()).await;
        if screen.is_ok_and(|screen| screen.lines.iter().any(|line| line.contains(text))) {
            return;
        }
        assert!(Instant::now() < deadline, "{pane:?} never showed {text}");
        sleep(Duration::from_millis(20)).await;
    }
}

async fn found(socket: &Path) -> Vec<phux_client::search::Hit> {
    let mut conn = Connection::connect(socket).await.expect("connect");
    search(&mut conn, NEEDLE, 50).await.expect("search")
}

fn run_local(future: impl std::future::Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("current-thread runtime");
    tokio::task::LocalSet::new().block_on(&runtime, future);
}

#[test]
fn a_deep_word_is_found_and_a_scoped_key_sees_only_its_panes() {
    run_local(async {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("server.sock");
        // Owner while the panes are set up; a test flips in a scoped grant.
        let scopes: Arc<Mutex<Option<String>>> = Arc::default();
        let current = Arc::clone(&scopes);
        let mut config = super::support::seeded_config(socket.clone(), "search");
        config.policy_engine = Some(Arc::new(FnPolicy::new(move |_, credential| {
            let observe = current.lock().unwrap().clone();
            observe.map_or_else(
                || Ok(ConnectionGrant::owner()),
                |observe| scoped_grant(&parse_scopes(&["inventory@global", &observe]), credential),
            )
        })));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let server = tokio::task::spawn_local(async move {
            ServerRuntime::new(config, Arc::new(phux_terminal::TerminalEngine))
                .run_async(async move {
                    let _ = stopped.await;
                })
                .await
        });
        let deadline = Instant::now() + DEADLINE;
        while tokio::net::UnixStream::connect(&socket).await.is_err() {
            assert!(Instant::now() < deadline, "server socket did not appear");
            sleep(Duration::from_millis(5)).await;
        }

        let quiet = spawn(&socket, "seq 1 3000; echo filler-done; exec sleep 600").await;
        let deep = spawn(
            &socket,
            &format!("echo {NEEDLE}; seq 1 5000; echo deep-done; exec sleep 600"),
        )
        .await;
        let other = spawn(&socket, "seq 1 2000; echo other-done; exec sleep 600").await;
        shows(&socket, &quiet, "filler-done").await;
        shows(&socket, &deep, "deep-done").await;
        shows(&socket, &other, "other-done").await;

        let hits = found(&socket).await;
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = &hits[0];
        assert_eq!(hit.pane, phux_client::selector::format_terminal_id(&deep));
        assert_eq!(hit.text, NEEDLE);
        assert_eq!(hit.nth, 0);
        assert!(hit.lines_up >= 5000, "{hit:?}");

        // Every pane is listed to the key; it may read only one of them.
        let local = |id: &ResourceId| id.local_id().expect("a local pane");
        *scopes.lock().unwrap() = Some(format!("observe@terminal:{}", local(&quiet)));
        assert_eq!(found(&socket).await, Vec::new(), "a pane it can't observe");
        *scopes.lock().unwrap() = Some(format!("observe@terminal:{}", local(&deep)));
        assert_eq!(found(&socket).await.len(), 1, "the pane it may observe");

        let _ = stop.send(());
        let _ = tokio::time::timeout(DEADLINE, server).await;
    });
}
