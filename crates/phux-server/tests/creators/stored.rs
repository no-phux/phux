//! Every report once and in order, also when it can't be stored.

use phux_core::block::CreatorName;
use phux_core::block::Facts;
use phux_core::block::Op;
use phux_core::block::RunState;
use phux_creator_kit::Core;
use phux_creator_kit::Restart;
use phux_server::org_store::v2::Store;
use serde_json::Value;
use serde_json::json;

use crate::core::Server;
use crate::core::run;
use crate::puppet::Puppet;
use crate::puppet::declaration;
use crate::puppet::key;
use crate::puppet::settle;
use crate::puppet::state;
use crate::puppet::types;

#[test]
fn a_registration_is_stored_before_the_creator_hears_it() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::silent(&server, "evil.app");
        server.works.set(Some(0));
        puppet.register("evil.app", Value::Null).await;
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        assert!(server.see(phux_server::creators::Registry::is_stalled));
        server.works.set(None);
        server.with(phux_server::creators::Registry::retry);
        puppet.ready().await;
        // A crash right now leaves it: a copy of the files knows it.
        let copy = tempfile::tempdir().unwrap();
        for end in ["", "-wal"] {
            let name = format!("v2.sqlite3{end}");
            std::fs::copy(server.dir().join(&name), copy.path().join(&name)).unwrap();
        }
        let kept = Store::open(&copy.path().join("v2.sqlite3"), server.now()).unwrap();
        let name: CreatorName = "evil.app".parse().unwrap();
        let creator = kept.store.creator(&name).unwrap().unwrap();
        assert_eq!(json!(creator.generation), puppet.generation);
        assert_eq!(kept.store.registrations(&name).unwrap().len(), 1);
    });
}

#[test]
fn each_creator_report_reaches_the_model_exactly_once_and_in_order() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let block = key(&at);

        // The store fails on the first of three. Nothing behind it goes
        // ahead, though it needs no store, and no credit comes back.
        server.works.set(Some(0));
        let commits = server.commits.get();
        puppet.about(&at, "block_lost", &json!({})).await;
        puppet.about(&at, "run_resumed", &json!({})).await;
        puppet
            .about(&at, "block_status", &json!({"note": "after"}))
            .await;
        for _ in 0..3 {
            settle().await;
            server.with(phux_server::creators::Registry::retry);
            assert_eq!(state(&server, block), Some(RunState::Running));
            assert_eq!(server.see(|registry| registry.status(block).note), None);
        }
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        // It works once: the first is stored, the second waits.
        server.works.set(Some(1));
        server.with(phux_server::creators::Registry::retry);
        assert_eq!(state(&server, block), Some(RunState::Lost));
        assert_eq!(server.see(|registry| registry.status(block).note), None);
        server.works.set(None);
        server.with(phux_server::creators::Registry::retry);
        assert_eq!(state(&server, block), Some(RunState::Running));
        let note = server.see(|registry| registry.status(block).note);
        assert_eq!(note.as_deref(), Some("after"));
        assert_eq!(server.commits.get(), commits + 2, "each once");
        assert_eq!(types(&puppet.heard().await), ["run_answered"]);

        // Said again, none of it changes a record.
        let before = Core::model(&server);
        puppet.about(&at, "run_resumed", &json!({})).await;
        puppet.about(&at, "block_started", &json!({})).await;
        puppet.announce("t", &json!({})).await;
        assert_eq!(server.commits.get(), commits + 2);
        assert_eq!(Core::model(&server), before);
        puppet.about(&at, "block_lost", &json!({})).await;
        puppet.about(&at, "block_lost", &json!({})).await;
        settle().await;
        assert_eq!(server.commits.get(), commits + 3, "lost once");
        assert_eq!(puppet.heard().await, Vec::<Value>::new(), "nor refused");

        // Facts come with every registration, and count when they are new.
        let mut again = puppet.again(&server, "evil.app").await;
        let commits = server.commits.get();
        again = again.again(&server, "evil.app").await;
        assert_eq!(server.commits.get(), commits);
        let mut other = declaration("evil.app");
        other["flavors"][0]["facts"]["ends_with"] = json!("creator");
        let mut last = Puppet::silent(&server, "evil.app");
        last.register_as(&other, again.ready["proof"].clone()).await;
        last.ready().await;
        assert_eq!(server.commits.get(), commits + 1);
    });
}

/// The end is said, and the server dies before it is stored. What was in the
/// queue goes with the connection, and the creator says it again.
#[test]
fn an_end_that_was_not_stored_is_taken_when_it_is_said_again() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        server.works.set(Some(0));
        let ended = json!({"outcome": {"exited": {"code": 3}}});
        puppet.about(&at, "block_ended", &ended).await;
        settle().await;
        server.works.set(None);
        Core::restart(&server, Restart::Cold).await.unwrap();
        let back = puppet.again(&server, "evil.app");
        let mut back = back.await;
        assert_eq!(back.ready["runs"][0]["state"], "running");
        back.about(&at, "run_resumed", &json!({})).await;
        assert!(back.hear("run_answered").await["answer"]["kept"].is_object());
        back.about(&at, "block_ended", &ended).await;
        settle().await;
        let run = serde_json::from_value(at["run"].clone()).unwrap();
        let ended = Core::ended(&server, key(&at), run);
        assert_eq!(ended, Some(phux_core::block::Outcome::Exited { code: 3 }));
    });
}

/// What the old connection said comes before the new one, even when it could
/// not be stored at first.
#[test]
fn a_successor_waits_for_what_came_before_it() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        server.works.set(Some(0));
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        puppet.about(&at, "block_ended", &ended).await;
        settle().await;
        let mut next = Puppet::silent(&server, "evil.app");
        next.register("evil.app", puppet.ready["proof"].clone())
            .await;
        assert_eq!(next.heard().await, Vec::<Value>::new());
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        server.works.set(None);
        server.with(phux_server::creators::Registry::retry);
        next.ready().await;
        assert_eq!(next.ready["runs"], json!([]), "it had ended");
        assert_eq!(types(&puppet.heard().await), ["creator_replaced"]);
        assert!(puppet.is_cut().await);
    });
}

/// The store works again, and nobody has told the registry so.
#[test]
fn a_successor_takes_what_came_before_it_with_it() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        server.works.set(Some(0));
        let ended = json!({"outcome": {"exited": {"code": 0}}});
        puppet.about(&at, "block_ended", &ended).await;
        settle().await;
        server.works.set(None);
        let next = puppet.again(&server, "evil.app").await;
        assert_eq!(next.ready["runs"], json!([]), "it had ended");
    });
}

/// A block in a tab can't become one that is never placed. The old facts
/// stand until it leaves the tab.
#[test]
fn facts_that_do_not_fit_wait_until_they_do() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        Core::place(&server, key(&at)).unwrap();
        let mut other = declaration("evil.app");
        other["flavors"][0]["facts"]["placeable"] = json!(false);
        let mut next = Puppet::silent(&server, "evil.app");
        next.register_as(&other, puppet.ready["proof"].clone())
            .await;
        next.ready().await;
        let facts =
            |server: &Server| -> Facts { Core::model(server).block(key(&at)).unwrap().facts.known };
        assert!(facts(&server).placeable);
        let detach = Op::Place {
            block: key(&at),
            at: crate::core::nowhere(),
        };
        server.ask_with(detach, Vec::new(), None).unwrap();
        assert!(!facts(&server).placeable);
    });
}
