//! Closes waiting out their Undo Close grace while the server upgrades
//! (`phux-server/src/runtime/undo_close.rs`).

use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{Command, CommandResult};

use crate::common::{self, ServerGuard};

/// The upgrade forgets the close, so the pane runs on in no tab. Expected to
/// fail until the deadline is stored with the pane; then delete
/// `#[should_panic]`.
#[test]
#[ignore = "spawns a real phux server + performs a real in-place re-exec; run via `just e2e`."]
#[should_panic(expected = "the closed pane ends with its grace")]
fn a_closed_pane_ends_with_its_grace_across_an_upgrade() {
    const GRACE: Duration = Duration::from_secs(10);
    let server = start();
    let pane = server.spawn_pane(std::path::Path::new("/bin/cat"));
    hold(&server, pane, GRACE);
    server.upgrade();
    assert!(runs(&server, pane), "the upgrade carries the held pane");
    assert!(
        common::eventually(GRACE + Duration::from_secs(5), || !runs(&server, pane)),
        "the closed pane ends with its grace"
    );
}

fn start() -> ServerGuard {
    ServerGuard::builder("heldupg")
        .seed_command("exec sleep 600")
        .start()
}

/// Whether the server still has `pane`. `phux ls` leaves a held one out.
fn runs(server: &ServerGuard, pane: u32) -> bool {
    server.run(&["snapshot", &format!("@{pane}")]).0 == 0
}

/// Close `pane` the way a client's Close does, leaving `grace` to undo it.
fn hold(server: &ServerGuard, pane: u32, grace: Duration) {
    let hold = Command::HoldClose {
        ids: vec![ResourceId::local(pane)],
        grace_ms: u32::try_from(grace.as_millis()).unwrap(),
        end_session: false,
    };
    let answer = common::runtime().block_on(async {
        let mut conn = Connection::connect(&server.socket).await.unwrap();
        let reply = conn.request(1, hold).await.unwrap();
        reply.into_result_ignoring_interleaved()
    });
    assert!(matches!(answer, CommandResult::Ok), "{answer:?}");
}
