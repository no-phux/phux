//! What a client asks over protocol 2, through the registry.

use phux_core::block::{BlockKey, FlavorName, NewBlock, Op, Opaque, RunState};
use phux_protocol::v2 as wire;
use phux_protocol::v2::server::Failure;
use phux_server::creators::{Apply, Opening};
use phux_server::edge2::{Asked, No, Viewer};
use serde_json::Value;

use crate::core::{Server, new_block, nowhere, owner, run};
use crate::puppet::{Puppet, declaration, settle, state};

const OPTIONS: &[u8] = b"what to start";

fn opens(change: impl FnOnce(&mut NewBlock)) -> wire::Op {
    let flavor: FlavorName = "job".parse().unwrap();
    let options = Opaque {
        format: "acme.app/1".into(),
        bytes: OPTIONS.into(),
    };
    let mut block = new_block(&"acme.app".parse().unwrap(), &flavor, &options);
    change(&mut block);
    let op = Op::Open {
        block: Box::new(block),
        at: nowhere(),
        on: None,
    };
    serde_json::from_value(serde_json::to_value(op).unwrap()).unwrap()
}

fn apply(server: &Server, id: u8, op: &wire::Op) -> Result<Asked, No> {
    let (caller, viewer) = (owner(), Viewer::owner());
    let ask = Apply {
        operation: wire::OperationId::from_bytes([id; 16]),
        op,
        options: vec![wire::Opaque::new("acme.app/1", OPTIONS)],
        runs: None,
        caller: &caller,
        viewer: &viewer,
        may: &|_, _| true,
        may_open: &|_, _| Ok(()),
        may_go: &|_, _| Ok(()),
        opening: Opening::default(),
    };
    server.with(|registry, now| registry.apply_for(ask, now))
}

fn blocks(server: &Server) -> Vec<BlockKey> {
    server.see(|registry| registry.model().blocks().map(|block| block.key).collect())
}

#[test]
fn a_request_is_stored_and_started_once_and_told_with_its_cause() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::new(&server, "acme.app").await;
        let op = opens(|_| {});
        let asked = apply(&server, 1, &op).unwrap();
        let block = asked.applied.reply.blocks[0].block;
        assert_eq!(state(&server, block), Some(RunState::Starting));
        assert_eq!(
            puppet.hear("block_start").await["start"]["block"]["block"],
            block.to_string()
        );
        let kept = server.with(|registry, _| registry.keep_mut().store.payload(block).unwrap());
        assert_eq!(&kept.unwrap().options.bytes[..], OPTIONS);
        server.see(|registry| {
            let (operation, op) = registry.around().asked.last().unwrap();
            assert!(matches!(op, Op::Open { .. }), "{op:?}");
            assert_eq!(operation.as_bytes(), &[1; 16]);
        });

        // Sent again, it is only answered again.
        let commits = server.commits.get();
        let again = apply(&server, 1, &op).unwrap();
        assert!(again.applied.replayed);
        assert_eq!(again.applied.reply, asked.applied.reply);
        settle().await;
        assert_eq!(server.commits.get(), commits);
        assert_eq!(blocks(&server), [block]);
        let heard = puppet.heard().await;
        assert!(heard.iter().all(|said| said["type"] != "block_start"));
    });
}

#[test]
fn what_only_the_registry_knows_is_refused_and_leaves_nothing() {
    run(async {
        let server = Server::new();
        let mut puppet = Puppet::silent(&server, "acme.app");
        let mut declared = declaration("acme.app");
        declared["flavors"][0]["opens"] = Value::Bool(false);
        puppet.register_as(&declared, Value::Null).await;
        puppet.ready().await;
        puppet.list_done().await;
        let no_flavor = opens(|new| new.made_by.flavor = "other".parse().unwrap());
        let theirs = opens(|new| new.external = Some("ticket-1".parse().unwrap()));
        let begins_there = opens(|new| new.made_by.flavor = "thing".parse().unwrap());
        for (id, op, reason) in [
            (1, no_flavor, "no_flavor"),
            (2, theirs, "foreign_id"),
            (4, begins_there, "never_opened"),
        ] {
            let no = apply(&server, id, &op).unwrap_err();
            assert_eq!(no.refusal.reason, reason);
            assert_eq!(no.outcome, Failure::Refused);
        }
        // One that can't be stored did not happen either, and works later.
        server.works.set(Some(0));
        let op = opens(|_| {});
        let no = apply(&server, 3, &op).unwrap_err();
        assert_eq!(no.refusal.reason, "not_stored");
        assert_eq!(blocks(&server), []);
        server.works.set(None);
        assert!(!apply(&server, 3, &op).unwrap().applied.replayed);
    });
}
