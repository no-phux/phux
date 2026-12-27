//! A block as JSON.

use phux_client::blocks::{Placed, row};
use phux_client_core::blocks::{BlockRead, Live, Read, SessionView, Status};
use phux_core::block::{Block, BlockKey, LayoutNode, Session, Stack, Tab, TabKey};
use phux_core::{InstanceId, SessionKey};
use phux_protocol::v2::words::{Place, Target};
use serde_json::{Value, json};

const SESSION: SessionKey = SessionKey::from_bytes([1; 16]);
const TAB: TabKey = TabKey::from_bytes([2; 16]);

const fn key(n: u8) -> BlockKey {
    BlockKey::from_bytes([n; 16])
}

/// A stored block, as a newer build may have written it.
fn block(n: u8, change: &Value) -> Block {
    let mut stored = json!({
        "key": key(n), "alias": n, "session": SESSION, "home": "here",
        "facts": {"placeable": true, "needs_binding": false, "can_be_bound_to": true,
            "can_run_again": false, "controllable": false, "ends_with": "itself",
            "holds_server": false, "converses": true},
        "made_by": {"creator": "acme.new-thing", "flavor": "odd-one", "from": null},
        "name": null, "detached": null, "bound_to": null, "runs_in": null,
        "started_by": {"party": {"principal": "owner"}, "evidence": "issued", "label": null},
        "acts_for": "unknown", "reach": "granted", "created": 1, "on_end": "keep", "run": null,
        "external": null, "revision": 1,
    });
    for (name, value) in change.as_object().unwrap() {
        stored[name] = value.clone();
    }
    serde_json::from_value(stored).unwrap()
}

/// A session whose one tab holds blocks 3 and 4 in one spot, and `loose`.
fn view(three: &Value, loose: Vec<Block>) -> SessionView {
    let stack = Stack::new(vec![key(3), key(4)], 1).unwrap();
    let session: Session = serde_json::from_value(json!({
        "key": SESSION, "name": "work", "lifetime": "persistent", "tabs": [TAB], "view": 0,
        "attrs": {}, "created": 1, "revision": 1,
    }))
    .unwrap();
    let tab: Tab = serde_json::from_value(json!({
        "key": TAB, "session": SESSION, "name": null,
        "layout": serde_json::to_value(LayoutNode::Leaf(stack)).unwrap(), "revision": 1,
    }))
    .unwrap();
    let status: Status = serde_json::from_value(json!({
        "title": "Sprint 12", "activity": "working", "directory": null, "progress": null,
        "note": "two left",
    }))
    .unwrap();
    let live = Live {
        status: Some(status),
        ..Live::default()
    };
    // Block 4 has no record: this caller may not see it.
    let blocks = std::iter::once(block(3, three)).chain(loose);
    let read = |block| BlockRead {
        block,
        live: live.clone(),
    };
    SessionView::new(Read {
        host: phux_core::block::HostKey::from_bytes([9; 16]),
        server: InstanceId::from_bytes([8; 16]),
        view: 0,
        live: 0,
        session,
        tabs: vec![tab],
        blocks: blocks.map(read).collect(),
        closes: Vec::new(),
        left: Vec::new(),
    })
}

fn json_of(view: &SessionView, n: u8) -> Value {
    serde_json::to_value(row(view, key(n))).unwrap()
}

fn runs(state: &str, outcome: &Value) -> Value {
    let ended = (!outcome.is_null()).then_some(5);
    json!({"id": 1, "server": InstanceId::from_bytes([8; 16]), "generation": 1, "state": state,
        "started": 1, "ended": ended, "outcome": outcome, "proc": null})
}

#[test]
fn a_row_from_an_unknown_creator_keeps_every_field() {
    let view = view(&json!({"run": runs("running", &Value::Null)}), Vec::new());
    assert_eq!(
        json_of(&view, 3),
        json!({
            "id": key(3), "at": "@3", "host": key(9),
            "creator": "acme.new-thing", "flavor": "odd-one",
            "name": null, "title": "Sprint 12",
            "program": null, "directory": null,
            "state": "running", "activity": "working", "outcome": null, "note": "two left",
            "notices": "on",
            "converses": true, "needs_you": false,
            "session": SESSION, "place": {"kind": "tab", "tab": TAB, "behind": true},
            "runs_in": null,
            "started_by": {"kind": "owner", "block": null, "name": null, "evidence": "issued"},
            "acts_for": {"kind": "unknown", "block": null, "name": null, "evidence": null},
        })
    );
    // One this caller may not see has the same fields.
    let hidden = json_of(&view, 4);
    let fields = |row: &Value| row.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(fields(&hidden), fields(&json_of(&view, 3)));
    assert_eq!(
        (&hidden["state"], &hidden["creator"]),
        (&json!("no_access"), &Value::Null)
    );
    assert_eq!(
        hidden["place"],
        json!({"kind": "tab", "tab": TAB, "behind": false})
    );
}

#[test]
fn a_block_in_no_tab_says_why_in_the_words_it_was_stored_with() {
    let loose = |n, why: Value| {
        let detached = json!({"why": why, "since": 1});
        block(n, &json!({"detached": detached}))
    };
    let popup = json!({"popup": {"client": "4"}});
    let view = view(
        &json!({}),
        vec![
            loose(5, json!("hidden")),
            loose(6, json!({"shown_with": {"block": key(3)}})),
            loose(7, popup),
            loose(8, json!("on_holiday")),
            loose(9, json!({"in_orbit": {"at": 400}})),
        ],
    );
    let place = |n| json_of(&view, n)["place"].clone();
    let of =
        |reason: &str, with: Value| json!({"kind": "detached", "reason": reason, "with": with});
    assert_eq!(place(5), of("hidden", Value::Null));
    assert_eq!(place(6), of("shown_with", json!(key(3))));
    assert_eq!(place(7), of("popup", Value::Null));
    assert_eq!(place(8), of("on_holiday", Value::Null));
    assert_eq!(place(9), of("in_orbit", Value::Null));
}

#[test]
fn state_is_one_of_a_few_words_and_an_end_says_how() {
    let row = |change: &Value| json_of(&view(change, Vec::new()), 3);
    let none = Value::Null;
    assert_eq!(row(&json!({}))["state"], "not_started");
    for word in ["starting", "stopping", "lost"] {
        let row = row(&json!({"run": runs(word, &none)}));
        assert_eq!((&row["state"], &row["outcome"]), (&json!(word), &none));
    }
    let ended = |state: &str, outcome: &Value| {
        let row = row(&json!({"run": runs(state, outcome)}));
        assert_eq!(row["state"], "ended");
        row["outcome"].clone()
    };
    let how = |how: &str, ok: Value, code: Value, signal: Value| json!({"how": how, "ok": ok, "code": code, "signal": signal});
    let exited = |code: i32| json!({"exited": {"code": code}});
    assert_eq!(
        ended("ended", &exited(3)),
        how("exited", json!(false), json!(3), none.clone())
    );
    assert_eq!(
        ended("ended", &exited(0)),
        how("exited", json!(true), json!(0), none.clone())
    );
    let killed = ended("ended", &json!({"signaled": {"signal": 9}}));
    assert_eq!(
        killed,
        how("signaled", json!(false), none.clone(), json!(9))
    );
    for ok in [true, false] {
        let finished = ended("ended", &json!({"finished": {"ok": ok}}));
        assert_eq!(
            finished,
            how("finished", json!(ok), none.clone(), none.clone())
        );
    }
    let never = ended(
        "failed",
        &json!({"not_started": {"stage": "spawn", "errno": 2}}),
    );
    assert_eq!(
        never,
        how("not_started", json!(false), none.clone(), none.clone())
    );
    let nobody = ended("ended", &json!("unobserved"));
    assert_eq!(
        nobody,
        how("unobserved", none.clone(), none.clone(), none.clone())
    );
    let unknown = ended("ended", &json!({"evaporated": {"at": 100}}));
    assert_eq!(unknown, how("evaporated", none.clone(), none.clone(), none));
}

#[test]
fn a_block_on_another_host_is_named_with_that_host() {
    let elsewhere = json!({"home": {"on": key(7)}, "runs_in": {"host": key(7), "block": key(6)}});
    let row = json_of(&view(&elsewhere, Vec::new()), 3);
    assert_eq!(row["host"], json!(key(7)));
    assert_eq!(row["runs_in"], json!({"block": key(6), "host": key(7)}));
    let old = json!({"home": {"unmatched": {"host_name": "studio", "old_id": 4}}});
    let row = json_of(&view(&old, Vec::new()), 3);
    assert_eq!(
        (&row["host"], &row["state"]),
        (&Value::Null, &json!("unmatched"))
    );
}

#[test]
fn who_started_it_says_how_that_is_known() {
    let who = |party: &Value, evidence: &Value| {
        let who = json!({"party": party, "evidence": evidence, "label": "Anna"});
        let one = json!({"started_by": who, "acts_for": {"one": who}});
        let row = json_of(&view(&one, Vec::new()), 3);
        assert_eq!(row["started_by"], row["acts_for"]);
        assert_eq!(row["started_by"]["name"], "Anna");
        row["started_by"].clone()
    };
    let block = json!({"block": {"host": key(7), "block": key(6)}});
    let vouched = json!({"vouched": {"by": "acme.chat"}});
    let relayed = json!({"relayed": {"by": key(7)}});
    let newer = json!({"dreamt": {"of": 1}});
    for (evidence, word) in [
        (json!("issued"), "issued"),
        (json!("same_session"), "same_session"),
        // Its creator said so, and could say anything.
        (vouched, "vouched"),
        (relayed, "relayed"),
        (json!("imported"), "imported"),
        (json!("unconfirmed"), "unconfirmed"),
        (newer, "dreamt"),
    ] {
        let found = who(&block, &evidence);
        assert_eq!(
            (&found["kind"], &found["evidence"]),
            (&json!("block"), &json!(word))
        );
        assert_eq!(found["block"], json!({"block": key(6), "host": key(7)}));
    }
    let kind = |party: &Value| who(party, &json!("issued"))["kind"].clone();
    let outside =
        |kind: &str| json!({"outside": {"creator": "acme.chat", "id": "u", "kind": kind}});
    for (said, word) in [
        (outside("person"), "person"),
        (outside("agent"), "agent"),
        (outside("program"), "program"),
        (outside("robot"), "unknown"),
        (json!({"principal": "owner"}), "owner"),
        (json!({"principal": "system"}), "phux"),
        (json!({"principal": {"credential": "ci"}}), "credential"),
        (json!("unknown"), "unknown"),
    ] {
        assert_eq!(kind(&said), json!(word), "{said}");
    }
    let shared = json_of(&view(&json!({"acts_for": "shared"}), Vec::new()), 3);
    assert_eq!(shared["acts_for"]["kind"], "shared");
}

#[test]
fn an_answer_says_where_in_the_words_it_was_asked_with() {
    let side = phux_protocol::v2::Side::Right;
    let place = Place::Beside(side, Target::Asker.into());
    let placed = serde_json::to_value(Placed::new(&place, Some(key(3)))).unwrap();
    assert_eq!(placed, json!({"place": "right of self", "of": key(3)}));
}
