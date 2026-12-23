//! Layout edits against a real server: a save keeps what another client
//! added meanwhile, a tab target reaches the panes stacked behind others,
//! and an edit gives no tab a name nobody chose.

use phux_client::attach::connection::Connection;
use phux_client::layout::wire::wire_leaves;
use phux_client::layout_ops::LayoutOps;
use phux_protocol::ids::ResourceId;

use crate::common::{ServerGuard, await_value, runtime, session_id};

const SESSION: &str = "work";

fn start() -> ServerGuard {
    ServerGuard::builder("layout-edits")
        .session(SESSION)
        .seed_command("exec sleep 600")
        .start()
}

/// The panes `phux ls` lists, as numbers, sorted.
fn running(server: &ServerGuard) -> Vec<u32> {
    let listing = server.json(&["ls", "--json"]);
    let mut ids: Vec<u32> = listing["terminals"]
        .as_array()
        .expect("terminals")
        .iter()
        .map(|id| id.as_str().expect("a selector").trim_start_matches('@'))
        .map(|id| id.parse().expect("a pane number"))
        .collect();
    ids.sort_unstable();
    ids
}

fn spawn(server: &ServerGuard, args: &[&str]) -> u32 {
    let all = [args, &["--json", "--", "/bin/sleep", "600"]].concat();
    let made = server.json(&all);
    u32::try_from(made["terminal_id"].as_u64().expect("terminal id")).expect("u32")
}

/// Two clients read the same layout; one adds a tab, the other then saves an
/// edit of a different tab. Both edits are in the stored layout.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn peer_edit_between_read_and_write_is_kept() {
    let server = start();
    runtime().block_on(async {
        let mut conn = Connection::connect(&server.socket).await.expect("connect");
        let session = session_id(&mut conn, SESSION).await;
        let mut ops = LayoutOps::new(&mut conn, session, 1);
        let read = ops.read().await.expect("read");
        let mut mine = read.clone();
        // The peer adds its tab after this client's read, before its write.
        let added = ResourceId::local(spawn(&server, &["spawn", "--session", SESSION]));
        "mine".clone_into(&mut mine.groups[0].name);
        ops.save(&read, &mine).await.expect("write");
        let stored = ops.read().await.expect("read back");
        assert_eq!(stored.groups[0].name, "mine");
        assert_eq!(stored.group_of(&added), Some(1), "the peer's tab is kept");
    });
}

/// `phux kill SESSION:N` ends every pane of the tab, those hidden behind the
/// one its stack shows too.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn closing_a_tab_closes_stacked_panes() {
    let server = start();
    let shown = running(&server)[0];
    let hidden = spawn(&server, &["spawn", "--target", &format!("@{shown}")]);
    server.success(&[
        "slot",
        "add",
        &format!("@{hidden}"),
        "--to",
        &format!("@{shown}"),
    ]);
    let kept = spawn(&server, &["spawn", "--session", SESSION]);
    server.success(&["kill", "--yes", "work:0"]);
    await_value(
        "only the other tab's pane to be left",
        std::time::Duration::from_secs(10),
        || running(&server),
        |ids| *ids == [kept],
    );
}

/// Killing a locked tab ends nothing, stacked panes included. A verb that
/// takes one pane still takes a tab showing one, whatever is behind it.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn killing_a_locked_tab_closes_nothing() {
    let server = start();
    let shown = format!("@{}", running(&server)[0]);
    let hidden = format!("@{}", spawn(&server, &["spawn", "--target", &shown]));
    server.success(&["slot", "add", &hidden, "--to", &shown]);
    server.success(&["slot", "next", "work:0"]);
    let (code, _, stderr) = server.run(&["kill", "work:0"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("2 panes, 1 of them stacked"), "{stderr}");
    server.success(&["lock", "work:0"]);
    let before = running(&server);
    let (code, _, stderr) = server.run(&["kill", "--yes", "work:0"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("locked"), "{stderr}");
    assert_eq!(running(&server), before);
    server.success(&["unlock", "work:0"]);
    server.success(&["kill", "--yes", "work:0"]);
}

/// Closing the only tab of a persistent session, a stack here, leaves the
/// session empty rather than ending it.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn closing_the_only_tab_keeps_a_persistent_session() {
    let server = start();
    let before = running(&server);
    server.json(&["new", "-s", "keep", "--empty", "--json"]);
    let shown = format!("@{}", spawn(&server, &["spawn", "--session", "keep"]));
    let hidden = format!("@{}", spawn(&server, &["spawn", "--target", &shown]));
    server.success(&["slot", "add", &hidden, "--to", &shown]);
    server.success(&["kill", "--yes", "keep:0"]);
    await_value(
        "both panes of the tab to end",
        std::time::Duration::from_secs(10),
        || running(&server),
        |ids| *ids == before,
    );
    let listing = server.json(&["ls", "--json"]);
    let kept = (listing["sessions"].as_array().expect("sessions").iter())
        .any(|session| session["name"] == "keep");
    assert!(kept, "{listing}");
}

/// A tab nobody named stays unnamed through another client's edits.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn a_layout_edit_leaves_an_unnamed_tab_unnamed() {
    let server = start();
    let seed = running(&server)[0];
    let stored = || {
        runtime().block_on(async {
            let mut conn = Connection::connect(&server.socket).await.expect("connect");
            let session = session_id(&mut conn, SESSION).await;
            let read = LayoutOps::new(&mut conn, session, 1)
                .read_arrangement()
                .await;
            let group = read.expect("read").stored.document.groups.remove(0);
            (group.name, wire_leaves(&group.tree).len())
        })
    };
    assert_eq!(stored(), (None, 1));
    let beside = spawn(&server, &["spawn", "--target", &format!("@{seed}")]);
    server.success(&["swap-pane", &format!("@{seed}"), &format!("@{beside}")]);
    assert_eq!(stored(), (None, 2));
}

/// `phux tag SESSION:N` tags the panes of that tab only.
#[test]
#[ignore = "spawns a real server; runs in the e2e lane"]
fn tagging_a_tab_does_not_tag_the_session() {
    let server = start();
    let seed = running(&server)[0];
    let other = spawn(&server, &["spawn", "--session", SESSION]);
    server.success(&["tag", "add", "work:0", "mine"]);
    let tags =
        |id: u32| server.json(&["resource", "show", &format!("@{id}"), "--json"])["tags"].clone();
    assert_eq!(tags(seed), serde_json::json!(["mine"]));
    assert_eq!(tags(other), serde_json::json!([]));
}
