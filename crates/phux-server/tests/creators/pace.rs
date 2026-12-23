//! How often one creator may make the server write.

use phux_core::Stamp;
use phux_creator_kit::Core;
use phux_server::creators::{BURST, Line};
use serde_json::{Value, json};

use crate::core::{Reg, Server, run};
use crate::puppet::Puppet;

/// Credit comes back as fast as the disk takes it, so it is no limit on how
/// often one creator makes the server write.
#[test]
fn a_creator_that_only_writes_leaves_room_for_the_others() {
    run(async {
        let server = Server::new();
        let mut busy = Puppet::new(&server, "busy.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        busy.announce("t", &json!({})).await;
        // It was quiet for a while.
        server.skip_to(phux_core::Stamp(1_000_000));
        let before = server.commits.get();
        // The server reads on only when it takes more, so this waits there.
        server.by_hand.set(true);
        let id = busy.id;
        let takes_more = |server: &Server| server.see(|registry| registry.takes_more(id));
        let mut writes = 0;
        let mut waiting = 0;
        // A few lines were on their way already when the server stopped
        // reading.
        while waiting < 20 {
            let announce =
                json!({"external": "t", "flavor": "thing", "name": format!("n{writes}")});
            let line = json!({
                "type": "block_announce", "generation": busy.generation, "announce": announce,
            });
            server.with(|registry, now| registry.hear_line(id, &line.to_string(), now));
            writes += 1;
            waiting += u64::from(!takes_more(&server));
            assert!(writes < 3 * BURST, "nothing stops it");
            if writes % 100 == 0 {
                // It reads what it is told.
                busy.heard().await;
            }
        }
        let done = server.commits.get() - before;
        // The clock of the test goes on by a millisecond with every call.
        assert!((BURST..writes).contains(&done), "{done} of {writes}");
        assert!(!takes_more(&server));
        // The other one is heard at once.
        assert!(server.see(|registry| registry.takes_more(other.id)));
        let commits = server.commits.get();
        other.announce("t", &json!({})).await;
        assert_eq!(server.commits.get(), commits + 1);
        // Later, all of it is taken, in order.
        while let Some(at) = server.with(|registry, now| registry.wakes_at(now)) {
            server.skip_to(at);
            server.with(phux_server::creators::Registry::retry);
            busy.heard().await;
        }
        assert!(takes_more(&server));
        assert_eq!(server.commits.get(), before + writes + 1);
        let model = Core::model(&server);
        let last = format!("n{}", writes - 1);
        assert!(
            model
                .blocks()
                .any(|block| block.name.as_ref() == Some(&last))
        );
    });
}

/// Connect to a registry and register. Whether that was taken at once.
fn come(registry: &mut Reg, name: &str, proof: &Value, now: Stamp) -> bool {
    let (peer, _outgoing) = Line::new();
    let id = registry.connect(&name.parse().unwrap(), Box::new(peer));
    let register = json!({
        "type": "creator_register",
        "declaration": crate::puppet::declaration(name),
        "proof": proof,
    });
    registry.hear_line(id, &register.to_string(), now);
    registry.takes_more(id)
}

/// Coming back, or coming twice, earns nobody another burst.
#[test]
fn all_connections_of_a_creator_share_one_pace() {
    run(async {
        let server = Server::new();
        server.skip_to(Stamp(1_000_000));
        server.by_hand.set(true);
        let mut busy = Puppet::new(&server, "busy.app").await;
        busy.announce("t", &json!({})).await;
        let (id, generation) = (busy.id, busy.generation.clone());
        let mut written = 0;
        while server.see(|registry| registry.takes_more(id)) {
            assert!(written < 3 * BURST, "nothing stops it");
            // All of a round happens at one moment.
            server.with(|registry, now| {
                for _ in 0..100 {
                    let name = format!("n{written}");
                    let announce = json!({"external": "t", "flavor": "thing", "name": name});
                    let line = json!({
                        "type": "block_announce", "generation": generation, "announce": announce,
                    });
                    registry.hear_line(id, &line.to_string(), now);
                    written += 1;
                    if registry.takes_more(id) {
                        continue;
                    }
                    // Neither a second one nor the same one again is
                    // registered now, and another creator is.
                    registry.retry(now);
                    assert!(!come(registry, "busy.app", &Value::Null, now));
                    assert!(!come(registry, "busy.app", &busy.ready["proof"], now));
                    assert!(come(registry, "acme.app", &Value::Null, now));
                    return;
                }
            });
            busy.heard().await;
        }
    });
}

/// Registering is a write too, and one that reconnects without end makes many.
#[test]
fn registering_over_and_over_has_to_wait() {
    run(async {
        let server = Server::new();
        server.skip_to(Stamp(1_000_000));
        server.by_hand.set(true);
        server.with(|registry, now| {
            let mut times = 0;
            while come(registry, "busy.app", &Value::Null, now) {
                times += 1;
                assert!(times < 2 * BURST, "nothing stops it");
            }
            // A whole burst, and the one that goes over it.
            assert_eq!(times, BURST + 1);
        });
    });
}
