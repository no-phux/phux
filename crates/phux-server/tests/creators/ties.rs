//! What a creator may tie its blocks to. Whoever types into one or calls it may
//! be behind what the creator says, and the server hears only the creator.

use phux_core::block::{BlockKey, Op};
use phux_core::{Attrs, SessionLifetime};
use phux_creator_kit::Core;
use serde_json::{Value, json};

use crate::core::{Server, run};
use crate::puppet::{Puppet, key, settle};

const NOT_NEAR: &str = "one of its creator's own";
const SHARED: &str = "others may reach";
const AWAY: &str = "in its own session";

fn bound(server: &Server, at: &Value) -> Option<BlockKey> {
    Core::model(server).block(key(at)).unwrap().bound_to
}

/// Why it was refused, if it was.
async fn rebind(puppet: &mut Puppet, at: &Value, ties: Value) -> Option<String> {
    puppet.heard().await;
    puppet.about(at, "block_rebind", &ties).await;
    settle().await;
    let heard = puppet.heard().await;
    let refused = heard.iter().find(|said| said["type"] == "refused");
    refused.map(|said| said["why"].as_str().unwrap().to_owned())
}

fn is_for(why: Option<String>, what: &str) {
    let why = why.expect("the tie was refused");
    assert!(why.contains(what), "{why:?}");
}

#[test]
fn a_creator_ties_its_blocks_only_to_its_own_and_to_where_it_runs() {
    run(async {
        let server = Server::new();
        let mut other = Puppet::new(&server, "other.app").await;
        let theirs = other.announce("t", &json!({})).await;
        let mut acme = Puppet::new(&server, "acme.app").await;
        let one = acme.announce("one", &json!({})).await;
        let two = acme.announce("two", &json!({})).await;
        let host = Core::model(&server).host();
        let seen_in = |at: &Value| json!({"host": host, "block": at["block"]});
        let nowhere = json!({"block": BlockKey::from_bytes([7; 16])});

        let mut whys = Vec::new();
        for to in [&theirs, &nowhere] {
            let mut ties = json!({"bound_to": to["block"]});
            whys.push(rebind(&mut acme, &one, ties.clone()).await);
            let answer = acme.announced("three", &ties).await;
            whys.push(answer["failed"]["why"].as_str().map(str::to_owned));
            ties = json!({"runs_in": seen_in(to)});
            whys.push(rebind(&mut acme, &one, ties).await);
        }
        // One that is not there is refused in the same words.
        assert!(whys.iter().all(|why| *why == whys[0]), "{whys:?}");
        is_for(whys.swap_remove(0), NOT_NEAR);
        assert_eq!(bound(&server, &one), None);

        let own = json!({"bound_to": two["block"]});
        assert_eq!(rebind(&mut acme, &one, own).await, None);
        assert_eq!(bound(&server, &one), Some(key(&two)));
        assert_eq!(rebind(&mut acme, &one, json!({})).await, None);
        assert_eq!(bound(&server, &one), None);

        server.with(|registry, _| registry.runs_in(acme.id, key(&theirs)));
        let within = json!({"bound_to": theirs["block"], "runs_in": seen_in(&theirs)});
        assert_eq!(rebind(&mut acme, &one, within.clone()).await, None);
        assert_eq!(bound(&server, &one), Some(key(&theirs)));
        let three = acme.announce("three", &within).await;
        assert_eq!(bound(&server, &three), Some(key(&theirs)));
    });
}

/// It keeps what it is tied to, and may let go of it.
#[test]
fn a_block_that_is_shared_gets_no_new_ties() {
    run(async {
        let server = Server::new();
        let mut acme = Puppet::new(&server, "acme.app").await;
        let two = acme.announce("two", &json!({})).await;
        let three = acme.announce("three", &json!({})).await;
        let to = |at: &Value| json!({"bound_to": at["block"]});
        let shared = json!({"reach": "granted", "bound_to": two["block"]});
        let one = acme.announce("one", &shared).await;

        is_for(rebind(&mut acme, &one, to(&three)).await, SHARED);
        assert_eq!(rebind(&mut acme, &one, to(&two)).await, None);
        assert_eq!(bound(&server, &one), Some(key(&two)));
        assert_eq!(rebind(&mut acme, &one, json!({})).await, None);
        assert_eq!(bound(&server, &one), None);
    });
}

/// All that is bound to it would go along, whosever that is.
#[test]
fn a_creator_takes_no_block_to_another_session() {
    run(async {
        let server = Server::new();
        let work = Op::SessionCreate {
            name: "work".to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            tabs: Vec::new(),
        };
        server.ask(work).unwrap();
        let mut acme = Puppet::new(&server, "acme.app").await;
        let one = acme.announce("one", &json!({})).await;
        let away = acme.announce("away", &json!({"session": "work"})).await;
        let session = |at: &Value| Core::model(&server).block(key(at)).unwrap().session;
        let before = session(&one);
        assert_ne!(before, session(&away));

        let to = json!({"bound_to": away["block"]});
        is_for(rebind(&mut acme, &one, to).await, AWAY);
        assert_eq!((session(&one), bound(&server, &one)), (before, None));
    });
}

#[test]
fn an_authorized_binding_names_one_pair_once() {
    run(async {
        let server = Server::new();
        let mut other = Puppet::new(&server, "other.app").await;
        let parent = other.announce("parent", &json!({})).await;
        let wrong = other.announce("wrong", &json!({})).await;
        let mut creator = Puppet::silent(&server, "private.app");
        let mut declaration = crate::puppet::declaration("private.app");
        declaration["flavors"][0]["methods"] = json!([{
            "name":"ends_with", "effect":"write", "timeout_ms":30000,
            "need":{"verbs":["input", "organize"]},
            "names":{"arg":"block", "need":{"verbs":["organize"]}, "ties":true}
        }]);
        creator.register_as(&declaration, Value::Null).await;
        creator.ready().await;
        creator.list_done().await;
        let one = creator.announce("one", &json!({"reach":"granted"})).await;
        let two = creator.announce("two", &json!({})).await;
        let to = |at: &Value| json!({"bound_to": at["block"]});
        let block = key(&parent);
        let alias = Core::model(&server).block(block).unwrap().alias;
        let method = phux_server::creators::Method {
            name: "ends_with".parse().unwrap(),
            args: phux_core::block::Opaque {
                format: "application/json".into(),
                bytes: json!({"block": block}).to_string().into(),
            },
            names: Some(phux_resource::creator::NamedBlock { block, alias }),
            from: crate::core::owner().attribution(),
            operation: Some(phux_core::OperationId::from_bytes([7; 16])),
        };
        let _waiting = server
            .with(|registry, _| registry.call(key(&one), method))
            .unwrap();
        is_for(rebind(&mut creator, &one, to(&wrong)).await, NOT_NEAR);
        is_for(rebind(&mut creator, &two, to(&parent)).await, NOT_NEAR);
        assert_eq!(rebind(&mut creator, &one, to(&parent)).await, None);
        assert_eq!(bound(&server, &one), Some(block));
        assert_eq!(rebind(&mut creator, &one, json!({})).await, None);
        is_for(rebind(&mut creator, &one, to(&parent)).await, NOT_NEAR);
    });
}
