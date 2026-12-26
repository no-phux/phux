//! Closes waiting out their Undo Close grace while the server upgrades
//! (`phux-server/src/runtime/undo_close.rs`).

use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;
use phux_client::org;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::common::{self, ServerGuard};

/// The new server goes on with every close: a pane and a session end when their
/// grace does and not before, and Undo Close brings a pane back for good.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
fn closes_keep_their_grace_and_their_undo_across_an_upgrade() {
    let server = start();
    let begun = Instant::now();
    server.upgrade();
    // Long enough for this machine to upgrade and to ask, and no longer.
    let grace = begun.elapsed() * 5 + Duration::from_secs(2);

    let pane = server.spawn_pane(std::path::Path::new("/bin/cat"));
    let doomed = new_session(&server, "doomed");
    let undone = new_session(&server, "kept");
    let sessions = || server.run(&["ls"]).1;
    let before = layout(&server, undone);
    assert_ne!(before, "[]", "it is in a layout");
    assert!(sessions().contains("doomed"));
    let closed = Instant::now();
    hold(&server, pane, grace, false);
    hold(&server, doomed, grace, true);
    hold(&server, undone, grace, false);
    let without = layout(&server, undone);
    assert_ne!(without, before, "the close takes it out");

    server.upgrade();
    let after = layout(&server, undone);
    assert_eq!(after, without, "the upgrade changes nothing");
    let reopened = ask(&server, Command::ReopenClosed { ids: Vec::new() });
    assert!(
        matches!(&reopened, CommandResult::OkWith(CommandValue::ResourceId(shown)) if *shown == ResourceId::local(undone)),
        "{reopened:?}"
    );
    assert_eq!(layout(&server, undone), before, "it is back where it was");

    while closed.elapsed() < grace {
        let ran = runs(&server, pane) && runs(&server, doomed);
        // Asking takes time too.
        let early = closed.elapsed() < grace;
        assert!(ran || !early, "one ended after {:?}", closed.elapsed());
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        common::eventually(Duration::from_secs(20), || !runs(&server, pane)
            && !runs(&server, doomed)
            && !sessions().contains("doomed")),
        "the closed pane and session end with their grace: {}",
        sessions()
    );
    // Its timer began last, right after theirs.
    std::thread::sleep(Duration::from_secs(1));
    assert!(runs(&server, undone), "no old timer ends it");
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
