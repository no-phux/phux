//! Things a creator had before, and how they leave.

use phux_core::block::Op;
use phux_core::block::RunState;
use phux_creator_kit::Core;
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
fn a_private_name_is_found_nowhere_afterwards() {
    run(async {
        let name = "Alices taxes 4711";
        for is_there in [true, false] {
            let server = Server::new();
            let mut puppet = Puppet::new(&server, "evil.app").await;
            let more = json!({"name": name, "status": {"note": name}});
            let at = puppet.announce("t", &more).await;
            let bytes = "QWxpY2VzIHRheGVzIDQ3MTE="; // the name
            let record = json!({
                "output": "log",
                "item": {"record": {"kind": "said", "source_seq": 1, "body": bytes}},
            });
            puppet.about(&at, "block_output", &record).await;
            let keep = json!({"saved": {"format": "x/1", "bytes": bytes}});
            puppet.about(&at, "block_keep", &keep).await;
            let ask = json!({
                "id": "q", "revision": 1, "title": name, "form": "confirm", "answerable": true,
            });
            puppet.about(&at, "block_ask", &ask).await;
            settle().await;
            // A person's own request repeats it too.
            let rename = Op::BlockRename {
                block: key(&at),
                name: Some(name.to_owned()),
                apart: None,
            };
            server.ask_with(rename, Vec::new(), None).unwrap();
            assert!(server.written().contains(name));
            if !is_there {
                Core::close(&server, key(&at)).unwrap();
                puppet = puppet.again(&server, "evil.app").await;
            }
            let private = json!({
                "type": "block_withdraw_external", "external": "t", "why": "not_shared",
            });
            puppet.say(&private).await;
            let heard = puppet.heard().await;
            assert!(!types(&heard).contains(&"refused"), "{heard:?}");
            let written = server.written();
            assert!(!written.contains(name), "there: {is_there}");
            assert!(!written.contains(bytes));
            let debug = server.see(|registry| format!("{registry:?}"));
            assert!(!debug.contains(name), "in memory, there: {is_there}");
            let told = server.see(|registry| registry.around().news.clone());
            let forget = format!("forget {}", key(&at));
            assert_eq!(told.iter().filter(|news| **news == forget).count(), 1);
        }
    });
}

#[test]
fn what_was_closed_here_comes_back_only_for_a_person() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({"name": "One"})).await;
        Core::close(&server, key(&at)).unwrap();
        puppet.hear("block_closed").await;
        let archived = json!({"why": "archived"});
        puppet.about(&at, "block_withdraw", &archived).await;
        let claim = |kind: &str| {
            json!({"again": {"party": {"outside": {
                "creator": "evil.app", "id": "u", "kind": kind,
            }}}, "name": "Two"})
        };
        for asks in [json!({}), claim("agent"), claim("program")] {
            let answer = puppet.announced("t", &asks).await;
            assert!(answer["ok"]["closed_here"].is_object(), "{asks}: {answer}");
        }
        let back = puppet.announce("t", &claim("person")).await;
        assert_eq!(back["block"], at["block"], "the same thing");
        assert_ne!(back["run"], at["run"]);
        let model = Core::model(&server);
        let block = model.block(key(&at)).unwrap();
        assert_eq!(block.name.as_deref(), Some("Two"));
        assert_eq!(state(&server, key(&at)), Some(RunState::Running));
        // Now it is as any other.
        puppet.announce("t", &json!({"name": "Three"})).await;
        let model = Core::model(&server);
        assert_eq!(
            model.block(key(&at)).unwrap().name.as_deref(),
            Some("Three")
        );
    });
}

#[test]
fn announcing_again_changes_only_what_it_says() {
    use phux_core::block::{ActsFor, Reach};
    use phux_resource::creator::Activity;
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let full = json!({
            "name": "One", "reach": "granted", "acts_for": "shared",
            "status": {"activity": "working"},
        });
        let at = puppet.announce("t", &full).await;
        let row = |server: &Server| Core::model(server).block(key(&at)).unwrap().clone();
        let activity = |server: &Server| server.see(|r| r.status(key(&at)).activity);
        for (more, name) in [(json!({"name": "Two"}), "Two"), (json!({}), "Two")] {
            puppet.announce("t", &more).await;
            let now = row(&server);
            assert_eq!(now.name.as_deref(), Some(name));
            assert_eq!(now.reach, Reach::Granted);
            assert_eq!(now.acts_for, ActsFor::Shared.into());
            assert_eq!(activity(&server), Activity::Working);
        }
        let clear = json!({"clear": ["name", "status", "acts_for", "reach", "halo"]});
        puppet.announce("t", &clear).await;
        let now = row(&server);
        assert_eq!((now.name, now.reach), (None, Reach::OwnerOnly));
        assert_eq!(now.acts_for, ActsFor::Unknown.into());
        assert_eq!(activity(&server), Activity::Unknown);
        // What a person chose stays, whatever it says.
        let rename = Op::BlockRename {
            block: key(&at),
            name: Some("Mine".to_owned()),
            apart: None,
        };
        server.ask_with(rename, Vec::new(), None).unwrap();
        puppet.announce("t", &json!({"name": "Three"})).await;
        puppet.announce("t", &json!({"clear": ["name"]})).await;
        assert_eq!(row(&server).name.as_deref(), Some("Mine"));
    });
}

#[test]
fn a_settled_question_is_asked_again_under_a_higher_revision_alone() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "evil.app").await;
        let at = puppet.announce("t", &json!({})).await;
        let ask = |revision: u64, title: &str| {
            json!({
                "id": "q", "revision": revision, "title": title, "form": "confirm",
                "answerable": true,
            })
        };
        let open = |server: &Server| server.see(|registry| registry.asks(key(&at)).len());
        puppet.about(&at, "block_ask", &ask(1, "?")).await;
        puppet.about(&at, "block_ask", &ask(1, "?")).await;
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        // Changed, it needs a new revision.
        puppet.about(&at, "block_ask", &ask(1, "!")).await;
        assert_eq!(types(&puppet.heard().await), ["refused"]);
        puppet.about(&at, "block_ask", &ask(2, "!")).await;
        puppet.about(&at, "block_unask", &json!({"ask": "q"})).await;
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        assert_eq!(open(&server), 0);
        for old in [1, 2] {
            puppet.about(&at, "block_ask", &ask(old, "?")).await;
            assert_eq!(types(&puppet.heard().await), ["refused"]);
        }
        assert_eq!(open(&server), 0);
        puppet.about(&at, "block_ask", &ask(3, "?")).await;
        assert_eq!(puppet.heard().await, Vec::<Value>::new());
        assert_eq!(open(&server), 1);
    });
}
