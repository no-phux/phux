//! Closes waiting out their Undo Close grace while the server upgrades
//! (`phux-server/src/runtime/undo_close.rs`).

use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;
use phux_client::org;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::common::{self, ServerGuard};

/// The new server goes on with a close: its pane ends when the grace does, not
/// before.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_closed_pane_ends_with_its_grace_across_an_upgrade() {
    const GRACE: Duration = Duration::from_secs(20);
    let server = start();
    let pane = server.spawn_pane(std::path::Path::new("/bin/cat"));
    let closed = Instant::now();
    hold(&server, pane, GRACE, false);
    server.upgrade();
    while closed.elapsed() + Duration::from_secs(2) < GRACE {
        let ran = runs(&server, pane);
        // Asking takes time too.
        let early = closed.elapsed() < GRACE;
        assert!(
            ran || !early,
            "it ended {:?} after the close",
            closed.elapsed()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        common::eventually(GRACE, || !runs(&server, pane)),
        "the closed pane ends with its grace"
    );
}

/// Undo Close works on after an upgrade, and the pane stays for good.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_close_is_undone_after_an_upgrade() {
    const GRACE: Duration = Duration::from_secs(15);
    let server = start();
    let pane = new_session(&server, "kept");
    let before = layout(&server, pane);
    assert_ne!(before, "[]", "it is in a layout");
    let closed = Instant::now();
    hold(&server, pane, GRACE, false);
    let without = layout(&server, pane);
    assert_ne!(without, before, "the close takes it out");
    server.upgrade();
    assert_eq!(
        layout(&server, pane),
        without,
        "the upgrade changes nothing"
    );
    let undone = ask(&server, Command::ReopenClosed { ids: Vec::new() });
    assert!(
        matches!(&undone, CommandResult::OkWith(CommandValue::ResourceId(shown)) if *shown == ResourceId::local(pane)),
        "{undone:?}"
    );
    assert_eq!(layout(&server, pane), before, "it is back where it was");
    std::thread::sleep((GRACE + Duration::from_secs(3)).saturating_sub(closed.elapsed()));
    assert!(runs(&server, pane), "no old timer ends it");
}

/// A closed session ends after the upgrade too, with everything in it.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_closed_session_ends_with_its_grace_across_an_upgrade() {
    const GRACE: Duration = Duration::from_secs(10);
    let server = start();
    let pane = new_session(&server, "doomed");
    let sessions = || server.run(&["ls"]).1;
    assert!(sessions().contains("doomed"));
    hold(&server, pane, GRACE, true);
    server.upgrade();
    assert!(runs(&server, pane), "the upgrade carries it");
    assert!(
        common::eventually(GRACE * 2, || !runs(&server, pane)
            && !sessions().contains("doomed")),
        "the session ends with its grace: {}",
        sessions()
    );
}

/// A close whose grace runs out while the new binary is being checked removes
/// a pane the handoff already names. The upgrade is called off with every
/// other pane still running, and a retry goes through.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn a_close_that_runs_out_during_an_upgrade_stops_no_server() {
    let server = start();
    let kept = server.spawn_pane(std::path::Path::new("/bin/cat"));
    let closed = server.spawn_pane(std::path::Path::new("/bin/cat"));
    hold(&server, closed, Duration::from_millis(200), false);
    let (code, _, stderr) = server.run(&["upgrade"]);
    assert!(
        code == 0 || stderr.contains("retry the upgrade"),
        "{code} {stderr}"
    );
    server.upgrade();
    assert!(runs(&server, kept), "the other panes survive");
    assert!(!runs(&server, closed), "the closed one is gone");
}

fn start() -> ServerGuard {
    ServerGuard::builder("heldupg")
        .seed_command("exec sleep 600")
        .start()
}

/// A session with one pane in one tab. Returns the pane.
fn new_session(server: &ServerGuard, name: &str) -> u32 {
    let (code, made, stderr) = server.run(&["new", "--json", "-s", name]);
    assert_eq!(code, 0, "{stderr}");
    let made: serde_json::Value = serde_json::from_str(&made).expect("json");
    let pane = made["terminal_id"].as_u64().expect("a terminal id");
    u32::try_from(pane).expect("it fits")
}

/// Whether the server still has `pane`. `phux ls` leaves a held one out.
fn runs(server: &ServerGuard, pane: u32) -> bool {
    server.run(&["snapshot", &format!("@{pane}")]).0 == 0
}

/// Close `pane` the way a client's Close does, leaving `grace` to undo it.
fn hold(server: &ServerGuard, pane: u32, grace: Duration, end_session: bool) {
    let hold = Command::HoldClose {
        ids: vec![ResourceId::local(pane)],
        grace_ms: u32::try_from(grace.as_millis()).unwrap(),
        end_session,
    };
    let answer = ask(server, hold);
    assert!(matches!(answer, CommandResult::Ok), "{answer:?}");
}

fn ask(server: &ServerGuard, command: Command) -> CommandResult {
    common::runtime().block_on(async {
        let mut conn = Connection::connect(&server.socket).await.unwrap();
        let reply = conn.request(1, command).await.unwrap();
        reply.into_result_ignoring_interleaved()
    })
}

/// The layout of the session `pane` is in.
fn layout(server: &ServerGuard, pane: u32) -> String {
    common::runtime().block_on(async {
        let org = org::fetch_from_socket(&server.socket).await.unwrap();
        let pane = org.resource_by_live(&ResourceId::local(pane)).unwrap();
        let session = org.session(&pane.session).unwrap();
        let mut conn = Connection::connect(&server.socket).await.unwrap();
        let layout = org::arrangement(&mut conn, 1, session.arrangement.unwrap()).await;
        format!("{:?}", layout.unwrap().document.groups)
    })
}
