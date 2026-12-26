//! Every request in its written form. Another lane mirrors these names on
//! the wire, so each is spelled out here.

use std::collections::BTreeSet;

use phux_core::block::{
    Block, LayoutNode, NewBlock, NewStack, NewTab, OnEnd, Op, PlaceAt, Reach, Role, StartNow,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::records::returns;
use crate::support::{FAR, HOST, block, block_key, session_key, tab_key};

pub fn new_block() -> NewBlock {
    let Block { made_by, .. } = block(1);
    NewBlock {
        key: None,
        made_by: made_by.known,
        name: None,
        options_digest: [0; 32],
        on_end: OnEnd::Keep,
        bound_to: None,
        runs_in: None,
        acts_for: None,
        reach: Reach::Granted,
        external: None,
        borrow: false,
        start: StartNow::Yes,
    }
}

pub fn new_leaf() -> LayoutNode<NewStack> {
    LayoutNode::Leaf(NewStack {
        blocks: vec![new_block()],
        front: 0,
    })
}

pub const fn tab_of(layout: LayoutNode<NewStack>) -> Op {
    Op::TabOpen {
        session: session_key(1),
        index: None,
        tab: NewTab {
            name: None,
            locked: false,
            layout,
        },
    }
}

/// 32 times the byte 7.
const DIGEST: &str = "a4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq";

fn new_block_json() -> Value {
    json!({
        "key": block_key(7),
        "made_by": {"creator": "acme.board", "flavor": "wide", "from": "acme", "base": "plain"},
        "name": "notes",
        "options_digest": DIGEST,
        "on_end": "remove",
        "bound_to": block_key(1),
        "runs_in": {"host": FAR, "block": block_key(2)},
        "acts_for": "shared",
        "reach": "owner_only",
        "external": "s-1",
        "borrow": true,
        "start": "already_running",
    })
}

/// The tags `T` accepts, from its own complaint about one it doesn't.
fn tags<T: DeserializeOwned>() -> BTreeSet<String> {
    let complaint = serde_json::from_value::<T>(json!({"?": null}))
        .err()
        .unwrap();
    let complaint = complaint.to_string();
    let named = complaint.split('`').skip(1).step_by(2).skip(1);
    named.map(str::to_owned).collect()
}

/// Each value reads and comes back the same, and together they use every
/// tag of `T`.
fn all<T: DeserializeOwned + serde::Serialize>(values: &[Value]) {
    let mut seen = BTreeSet::new();
    for value in values {
        returns::<T>(value);
        seen.extend(value.as_object().unwrap().keys().cloned());
    }
    assert_eq!(seen, tags::<T>());
}

#[test]
fn every_place_is_written_as_its_name_and_fields() {
    let (session, block) = (session_key(1), block_key(1));
    all::<PlaceAt>(&[
        json!({"new_tab": {"session": session, "index": 2, "name": "build"}}),
        json!({"beside": {"block": block, "side": "left", "share": 3000}}),
        json!({"stack": {"with": block}}),
        json!({"edge": {"tab": tab_key(1), "side": "below", "share": null}}),
        json!({"instead_of": {"block": block}}),
        json!({"detached": {"session": session, "why": {"popup": {"client": "c"}}}}),
    ]);
}

#[test]
fn every_request_is_written_as_its_name_and_fields() {
    let (session, tab, block) = (session_key(1), tab_key(1), block_key(1));
    let at = json!({"beside": {"block": block, "side": "above", "share": null}});
    let attrs = json!({
        "project": null, "directory": "/tmp", "host_label": null, "repository": null,
    });
    let new_tab = json!({
        "name": "build",
        "locked": true,
        "layout": {"split": {
            "axis": "column", "share": 2500,
            "first": {"leaf": {"blocks": [new_block_json()], "front": 0}},
            "second": {"leaf": {
                "blocks": [new_block_json(), new_block_json()], "front": 1,
            }},
        }},
    });
    let make = json!({
        "name": "work", "lifetime": "ephemeral", "attrs": attrs, "tabs": [new_tab],
    });
    let proc = json!({"pid": 1, "pgid": 2, "start_raw": 3, "boot_id": vec![4; 16]});
    all::<Op>(&[
        json!({"session_create": make}),
        json!({"session_ensure": make}),
        json!({"session_rename": {"session": session, "name": "play"}}),
        json!({"session_set_lifetime": {"session": session, "lifetime": "persistent"}}),
        json!({"session_set_project": {"session": session, "project": "phux"}}),
        json!({"session_move": {"session": session, "before": null}}),
        json!({"session_accept": {"session": session, "expected": 3}}),
        json!({"session_await": {"session": session}}),
        json!({"tab_open": {"session": session, "index": 0, "tab": new_tab}}),
        json!({"tab_rename": {"tab": tab, "name": null}}),
        json!({"tab_lock": {"tab": tab, "locked": true}}),
        json!({"tab_move": {"tab": tab, "to": session, "index": 1}}),
        json!({"open": {"block": new_block_json(), "at": at, "on": FAR}}),
        json!({"open": {"block": new_block_json(), "at": at, "on": null}}),
        json!({"place": {"block": block, "at": at}}),
        json!({"swap": {"a": block, "b": block_key(2)}}),
        json!({"set_divider": {"between": [block, block_key(2)], "share": 1}}),
        json!({"set_front": {"block": block}}),
        json!({"block_rename": {"block": block, "name": "a"}}),
        json!({"block_rename": {"block": block, "name": "a", "apart": {"had": "b"}}}),
        json!({"block_tag": {"block": block, "add": ["build"], "remove": ["old"]}}),
        json!({"set_reach": {"block": block, "reach": "granted"}}),
        json!({"set_acts_for": {"block": block, "acts_for": "unknown"}}),
        json!({"set_acts_for": {"block": block, "acts_for": {"one": {
            "party": {"principal": "owner"}, "label": "Anna",
        }}}}),
        json!({"rebind": {
            "block": block, "bound_to": null, "runs_in": {"host": HOST, "block": block_key(2)},
        }}),
        json!({"close": {
            "target": {"tab": tab}, "undo_for_ms": 5000, "only_if_empty": false, "force": true,
        }}),
        json!({"undo_close": {"close": null}}),
        json!({"close_expired": {"close": session_key(5)}}),
        json!({"owed_settled": {"host": FAR, "block": block, "close": session_key(5)}}),
        json!({"set_facts": {"block": block, "facts": {
            "placeable": true, "needs_binding": false, "can_be_bound_to": false,
            "can_run_again": false, "controllable": true, "ends_with": "creator",
            "holds_server": false, "converses": false,
        }}}),
        json!({"stop_run": {"block": block, "run": 1, "force": false}}),
        json!({"run_again": {"block": block, "expected": 2, "options_digest": DIGEST}}),
        json!({"undo": {"original": session_key(5)}}),
        json!({"run_started": {"block": block, "run": 1, "generation": 2, "proc": proc}}),
        json!({"run_resumed": {"block": block, "run": 1, "generation": 3, "proc": null}}),
        json!({"run_ended": {"block": block, "run": 1, "outcome": {"exited": {"code": 0}}}}),
        json!({"run_lost": {"block": block, "run": 1}}),
        json!({"run_saved": {"block": block, "run": 1, "digest": DIGEST}}),
        json!({"withdraw": {"block": block, "why": "archived"}}),
        json!({"withdraw": {"block": block, "why": {"ended": {"outcome": {"finished": {"ok": true}}}}}}),
        json!({"hand_over": {"block": block, "run": 1, "generation": 2}}),
        json!({"forget_ids": {"at_most": 100}}),
        json!({"start_again": {"block": block, "run": 1, "generation": 2}}),
        json!({"session_arrange": {
            "session": session, "seen": [[tab, 3]],
            "tabs": [{"key": tab, "name": null, "layout": {"leaf": {
                "blocks": [block], "front": 0,
            }}}],
            "remote": [{
                "key": block,
                "made_by": {"creator": "a.b", "flavor": "c", "from": null, "base": null},
                "host_name": "far", "old_id": 7,
            }],
        }}),
    ]);
}

#[test]
fn a_request_cannot_say_what_only_the_server_knows() {
    let plain = serde_json::to_value(new_block()).unwrap();
    for field in ["facts", "started_by", "chosen"] {
        assert_eq!(plain.get(field), None);
        let mut claimed = plain.clone();
        claimed[field] = json!({"placeable": false});
        let read: NewBlock = serde_json::from_value(claimed).unwrap();
        assert_eq!(read, new_block(), "{field} has no effect");
    }
    let proof = json!({"one": {"party": "unknown", "label": null, "evidence": "issued"}});
    let role: Role = serde_json::from_value(proof).unwrap();
    let plain = json!({"one": {"party": "unknown", "label": null}});
    assert_eq!(serde_json::to_value(role).unwrap(), plain);
}

#[test]
fn no_one_can_ask_to_run_a_block_on_an_unmatched_host() {
    let on = json!({"unmatched": {"host_name": "a", "old_id": 1}});
    let at = json!({"stack": {"with": block_key(1)}});
    let open = json!({"open": {"block": new_block_json(), "at": at, "on": on}});
    assert!(serde_json::from_value::<Op>(open).is_err());
}
