//! How much one creator may say, and what happens to one that says more.

use phux_core::block::RunState;
use phux_creator_kit::Core;
use phux_creator_kit::Restart;
use phux_server::creators::BAD_LINES;
use phux_server::creators::MAX_IDS;
use phux_server::creators::MAX_SAVED_TOTAL;
use serde_json::Value;
use serde_json::json;

use crate::core::Server;
use crate::core::run;
use crate::puppet::Puppet;
use crate::puppet::key;
use crate::puppet::settle;
use crate::puppet::state;
use crate::puppet::types;

#[test]
fn a_creator_that_stops_reading_slows_nobody() {
    run(async {
        let server = Server::new();
        let mut deaf = Puppet::new(&server, "deaf.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        let at = deaf.announce("t", &json!({})).await;
        let fine = other.announce("t", &json!({})).await;
        let block = key(&at);
        let size = phux_resource::creator::Size {
            width: 80,
            height: 24,
            unit: phux_resource::creator::SizeUnit::Cells,
            cell: None,
        };
        let mut sent = 0;
        while server.see(|registry| registry.is_connected(deaf.id)) {
            Core::resize(&server, block, size);
            Core::resize(&server, key(&fine), size);
            sent += 1;
            assert!(sent < 2_000, "it is never given up");
            tokio::task::yield_now().await;
            // The other one reads.
            while other.end.recv.try_recv().is_ok() {}
        }
        assert!(server.see(|registry| registry.is_connected(other.id)));
        // Its block stays as it was, and a call says that nobody is there.
        assert_eq!(state(&server, block), Some(RunState::Running));
        assert_eq!(
            state(&server, key(&fine)),
            Some(RunState::Running),
            "{sent} sent"
        );
        // It can come back.
        let back = deaf.again(&server, "deaf.app").await;
        assert_eq!(back.ready["runs"].as_array().unwrap().len(), 1);
    });
}

#[test]
fn a_program_that_talks_nonsense_is_refused_and_then_cut() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        for n in 1..BAD_LINES {
            let line = if n % 2 == 0 {
                "{"
            } else {
                r#"{"type":"list_done","generation":1,"token":"x"}"#
            };
            puppet.end.send.send(line.to_owned()).await.unwrap();
        }
        let heard = puppet.heard().await;
        assert_eq!(heard.len(), BAD_LINES as usize - 1);
        assert!(heard.iter().all(|said| said["type"] == "refused"));
        puppet.announce("t", &json!({})).await;
        puppet.end.send.send("]".to_owned()).await.unwrap();
        assert_eq!(puppet.hear("creator_refused").await["code"], "other");
        assert!(puppet.is_cut().await);
    });
}

#[test]
fn what_is_not_paid_for_ends_the_connection_unread() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let credit = puppet.ready["limits"]["credit"].as_u64().unwrap();
        // While nothing can be stored nothing is given back.
        server.works.set(Some(0));
        let bytes = "A".repeat(1_000_000);
        let keep = json!({"saved": {"format": "x/1", "bytes": bytes}});
        let mut sent = 0;
        while sent + 1_100_000 < credit {
            puppet.about(&at, "block_keep", &keep).await;
            sent += 1_000_000;
        }
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        assert!(server.see(|registry| registry.is_connected(puppet.id)));
        for _ in 0..2 {
            if puppet.end.send.is_closed() {
                break;
            }
            puppet.about(&at, "block_keep", &keep).await;
            settle().await;
        }
        assert_eq!(puppet.hear("creator_refused").await["code"], "credit");
        server.works.set(None);
        assert_eq!(state(&server, key(&at)), Some(RunState::Running));
    });
}

#[test]
fn what_all_its_blocks_save_has_a_limit() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let mut other = Puppet::new(&server, "acme.app").await;
        // A megabyte each, as base64.
        let bytes = "AAAA".repeat(1024 * 1024 / 3);
        let keep = json!({"saved": {"format": "x/1", "bytes": bytes}});
        let blocks = MAX_SAVED_TOTAL / (1024 * 1024);
        let mut first = None;
        for n in 0..blocks {
            let at = puppet.announce(&format!("t{n}"), &json!({})).await;
            puppet.about(&at, "block_keep", &keep).await;
            let heard = puppet.heard().await;
            assert!(!types(&heard).contains(&"refused"), "{n}");
            first.get_or_insert(at);
        }
        let one_more = puppet.announce("more", &json!({})).await;
        puppet.about(&one_more, "block_keep", &keep).await;
        let refused = puppet.hear("refused").await;
        assert_eq!(refused["what"], "block_keep");
        assert_eq!(refused["block"], one_more["block"]);
        // In place of what it has it still can, and so can everyone else.
        puppet
            .about(&first.clone().unwrap(), "block_keep", &keep)
            .await;
        let theirs = other.announce("t", &json!({})).await;
        other.about(&theirs, "block_keep", &keep).await;
        assert!(!types(&puppet.heard().await).contains(&"refused"));
        assert_eq!(other.heard().await, Vec::<Value>::new());
        // It counts what is there and not what was.
        Core::restart(&server, Restart::Cold).await.unwrap();
        let mut puppet = puppet.again(&server, "evil.app").await;
        let at = puppet.announce("more", &json!({})).await;
        puppet.about(&at, "block_keep", &keep).await;
        assert_eq!(puppet.hear("refused").await["what"], "block_keep");
        let gone = json!({
            "type": "block_withdraw_external", "external": "t0", "why": "archived",
        });
        puppet.say(&gone).await;
        puppet.about(&at, "block_keep", &keep).await;
        assert!(!types(&puppet.heard().await).contains(&"refused"));
    });
}

/// An author plans with the number in the guide, and with what it says about
/// using an id again.
#[test]
fn the_guide_is_right_about_ids() {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let page = std::path::Path::new(&root).join("../../docs/creators.md");
    let page = std::fs::read_to_string(page).unwrap();
    assert_eq!(MAX_IDS, 16_384);
    assert!(page.contains("**16,384**"));
    run(async {
        let server = Server::with_ids("evil.app", MAX_IDS - 1);
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        let mut last = Value::Null;
        for _ in 0..3 {
            let at = puppet.announce("worker-3", &json!({})).await;
            assert_ne!(at["run"], last["run"]);
            assert!(last.is_null() || at["block"] == last["block"]);
            puppet.about(&at, "block_ended", &ended).await;
            last = at;
        }
        let refused = puppet.announced("another", &json!({})).await;
        let why = refused["failed"]["why"].as_str().unwrap();
        assert!(
            why.starts_with("it has used 16384 ids of its own;"),
            "{why}"
        );
    });
}

/// Every id leaves a record for good, or something a person closed could come
/// back under it.
#[test]
fn ids_are_bounded_and_none_is_forgotten() {
    run(async {
        let server = Server::with_ids("evil.app", MAX_IDS - 2);
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("closed", &json!({})).await;
        Core::close(&server, key(&at)).unwrap();
        let outcome = json!({"why": "archived"});
        puppet.about(&at, "block_withdraw", &outcome).await;
        puppet.announce("last", &json!({})).await;
        let refused = puppet.announced("one more", &json!({})).await;
        assert!(refused["failed"]["why"].as_str().unwrap().contains("ids"));
        // What it has it keeps, and an id from before still works.
        puppet.announce("last", &json!({"name": "new"})).await;
        puppet.announce("id-7", &json!({})).await;
        let closed = puppet.announced("closed", &json!({})).await;
        assert!(closed["ok"]["closed_here"].is_object());
        // Another creator has its own.
        let mut other = Puppet::new(&server, "acme.app").await;
        other.announce("one more", &json!({})).await;
    });
}
