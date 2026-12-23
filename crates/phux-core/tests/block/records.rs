//! Stored records: what a build that does not understand something gives
//! back.

use phux_core::block::{
    ActsFor, Block, Evidence, External, Home, Kept, Opaque, Open, Outcome, Owed, Party,
    PendingClose, PendingStop, Session, Stack, Tab, Why, unknown_needs,
};
use phux_core::{Attrs, Stamp};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::support::{FAR, HOST, block_key, session_key};

/// Read `value` as a `T` and write it back unchanged.
pub fn returns<T: DeserializeOwned + Serialize>(value: &Value) -> T {
    let text = value.to_string();
    let read: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(serde_json::to_value(&read).unwrap(), *value);
    read
}

fn attribution() -> Value {
    json!({
        "party": {"outside": {"creator": "pi.roam", "id": "u-1", "kind": "person"}},
        "evidence": {"vouched": {"by": "pi.roam"}},
        "label": "Anna",
        "later": {"deep": [1]},
    })
}

/// A block from a later build: something unknown at every depth.
fn later_block() -> Value {
    json!({
        "key": block_key(1),
        "alias": 7,
        "session": session_key(1),
        "home": {"on": FAR},
        "borrowed": true,
        "facts": {
            "placeable": true, "needs_binding": false, "can_be_bound_to": false,
            "can_run_again": false, "controllable": false, "ends_with": "itself",
            "holds_server": false, "converses": false, "later": true,
        },
        "made_by": {"creator": "future.thing", "flavor": "new-kind", "from": "acme",
            "base": "plain", "later": 1},
        "name": null,
        "detached": {"why": {"in_a_dock": {"edge": "top"}}, "since": 5, "later": "x"},
        "bound_to": null,
        "runs_in": {"host": HOST, "block": block_key(2)},
        "started_by": attribution(),
        "chosen": {"name": true, "reach": false, "later": 1},
        "acts_for": {"one": attribution()},
        "reach": "owner_only",
        "created": 3,
        "on_end": "keep",
        "run": {
            "id": 2, "server": session_key(9), "generation": 4, "state": "ended",
            "started": 3, "ended": 4, "outcome": {"evaporated": 9},
            "proc": {"pid": 1, "pgid": 1, "start_raw": 9, "boot_id": vec![0; 16], "later": 1},
            "stop": null, "later": null,
        },
        "external": "their id",
        "needs": ["later"],
        "revision": 12,
        "later": {"any": [1, {"thing": null}]},
        "needs_a_field_like_a_known_one": 1,
    })
}

#[test]
fn a_block_from_a_later_build_comes_back_whole() {
    let block: Block = returns(&later_block());
    assert_eq!(block.made_by.creator.as_str(), "future.thing");
    assert_eq!(
        block
            .run
            .as_ref()
            .unwrap()
            .outcome
            .as_ref()
            .unwrap()
            .known(),
        None
    );
    let who = block.acts_for.known();
    assert!(matches!(who, Some(ActsFor::One(who)) if who.label.as_deref() == Some("Anna")));
    assert_eq!(unknown_needs(&block.needs).collect::<Vec<_>>(), ["later"]);
}

#[test]
fn changing_one_field_leaves_every_other_value_alone() {
    let mut expected = later_block();
    let mut block: Block = serde_json::from_value(expected.clone()).unwrap();
    block.name = Some("renamed".to_owned());
    block.revision = block.revision.next();
    block.run.as_mut().unwrap().ended = Some(Stamp(9));
    expected["name"] = json!("renamed");
    expected["revision"] = json!(13);
    expected["run"]["ended"] = json!(9);
    assert_eq!(serde_json::to_value(&block).unwrap(), expected);
}

#[test]
fn replacing_a_value_drops_what_was_said_about_the_old_one() {
    let mut block: Block = serde_json::from_value(later_block()).unwrap();
    let detached = crate::support::detached(Why::Hidden);
    block.detached = Some(detached.into());
    let written = serde_json::to_value(&block).unwrap();
    assert_eq!(written["detached"], json!({"why": "hidden", "since": 1}));
}

#[test]
fn every_other_row_comes_back_whole() {
    let tab: Tab = returns(&json!({
        "key": session_key(4),
        "session": session_key(1),
        "name": "build",
        "locked": true,
        "layout": {"split": {
            "axis": "row", "share": 2500, "later": "split",
            "first": {"leaf": {"blocks": [block_key(1), block_key(2)], "front": 1, "later": 2}},
            "second": {"leaf": {"blocks": [block_key(3)], "front": 0}},
        }},
        "needs": [],
        "revision": 1,
        "later": 1,
    }));
    assert_eq!(
        tab.layout.stack_of(block_key(1)).unwrap().extra()["later"],
        2
    );
    returns::<Session>(&json!({
        "key": session_key(1), "name": "a", "lifetime": "ephemeral", "awaiting": true,
        "tabs": [], "view": 3, "created": 1, "needs": ["x"], "revision": 1, "later": 1,
        "attrs": {
            "project": null, "directory": "/tmp", "host_label": null, "later": 1,
            "repository": {
                "id": "a", "name": "a", "checkout": "/a", "branch": null,
                "linked_worktree": false, "host": null, "later": [1],
            },
        },
    }));
    returns::<PendingClose>(&json!({
        "close": session_key(5), "by": attribution(), "target": {"tab": session_key(4)},
        "asked": 5, "until": 9, "force": true, "later": 1,
    }));
    returns::<External>(&json!({
        "creator": "pi.roam", "id": "s-1", "block": block_key(1), "closed": 4,
        "last_run": 7, "last_revision": 4,
            "left": 5, "unshared": true, "reach": "owner_only", "given": true, "later": 1,
    }));
    let old = json!({"creator": "pi.roam", "id": "s-1", "block": block_key(1), "closed": null});
    let old: External = serde_json::from_value(old).unwrap();
    assert_eq!(old.last_run, None);
    returns::<Owed>(&json!({
        "host": FAR, "block": block_key(1), "close": session_key(5), "since": 9,
        "force": true, "later": 1,
    }));
    returns::<PendingStop>(&json!({
        "block": block_key(1), "creator": "a.b", "ends_with": "server", "bound_to": block_key(2),
        "close": session_key(5), "since": 9, "force": false, "later": 1,
        "run": {
            "id": 2, "server": session_key(9), "generation": 4, "state": "stopping",
            "started": 3, "ended": null, "outcome": null, "proc": null,
            "stop": "force", "later": 1,
        },
    }));
}

#[test]
fn an_unknown_choice_is_kept_and_a_damaged_known_one_is_refused() {
    fn unknown<T: DeserializeOwned + Serialize>(value: &Value) {
        assert_eq!(returns::<Open<T>>(value).known().map(|_| ()), None);
    }
    fn damaged<T: DeserializeOwned + Serialize>(value: &Value) {
        assert!(
            serde_json::from_value::<Open<T>>(value.clone()).is_err(),
            "{value}"
        );
    }
    let later = [
        json!("later"),
        json!({"later": null}),
        json!({"later": {"a": 1}}),
    ];
    for value in &later {
        unknown::<Party>(value);
        unknown::<Evidence>(value);
        unknown::<ActsFor>(value);
        unknown::<Why>(value);
        unknown::<Outcome>(value);
    }
    damaged::<Why>(&json!("popup"));
    damaged::<Why>(&json!({"popup": {"client": 1}}));
    damaged::<Why>(&json!({"shown_with": {}}));
    damaged::<Outcome>(&json!({"exited": {"code": "0"}}));
    damaged::<Party>(&json!({"block": {"host": HOST}}));
    damaged::<ActsFor>(&json!({"one": null}));
    for neither in [
        json!(null),
        json!(1),
        json!([]),
        json!({}),
        json!({"a": 1, "b": 2}),
    ] {
        damaged::<Why>(&neither);
    }
}

#[test]
fn every_known_choice_reads_as_known() {
    fn known<T: DeserializeOwned + Serialize>(values: &[Value]) {
        for value in values {
            assert!(returns::<Open<T>>(value).known().is_some(), "{value}");
        }
    }
    known::<Why>(&[
        json!("not_placed"),
        json!("hidden"),
        json!("no_view"),
        json!({"shown_with": {"block": block_key(1)}}),
        json!({"popup": {"client": "c"}}),
        json!({"shown_on": {"host": FAR}}),
    ]);
    known::<Outcome>(&[
        json!({"exited": {"code": 1}}),
        json!({"signaled": {"signal": 9}}),
        json!({"finished": {"ok": true}}),
        json!({"not_started": {"stage": "s", "errno": null}}),
        json!("unobserved"),
    ]);
    known::<Party>(&[
        json!({"principal": "owner"}),
        json!({"principal": {"credential": "ci"}}),
        json!({"block": {"host": FAR, "block": block_key(1)}}),
        json!({"outside": {"creator": "a.b", "id": "1", "kind": "agent"}}),
        json!("unknown"),
    ]);
    known::<Evidence>(&[
        json!("issued"),
        json!("same_session"),
        json!({"vouched": {"by": "a.b"}}),
        json!({"relayed": {"by": FAR}}),
        json!("imported"),
        json!("unconfirmed"),
    ]);
    known::<ActsFor>(&[
        json!("unknown"),
        json!({"one": attribution()}),
        json!("shared"),
    ]);
}

#[test]
fn a_known_choice_with_a_new_field_is_kept_rather_than_cut_down() {
    let value = json!({"popup": {"client": "c", "corner": "left"}});
    assert_eq!(returns::<Open<Why>>(&value), Open::Unknown(value));
}

#[test]
fn a_kept_value_keeps_fields_at_their_own_depth() {
    let value = json!({
        "project": "a", "directory": null, "host_label": null,
        "repository": {
            "id": "a", "name": "a", "checkout": "/a", "branch": null,
            "linked_worktree": false, "host": null, "later": 1,
        },
    });
    let mut attrs: Kept<Attrs> = returns(&value);
    attrs.project = None;
    attrs.repository = None;
    let written = serde_json::to_value(&attrs).unwrap();
    assert_eq!(
        (&written["project"], &written["repository"]),
        (&Value::Null, &Value::Null)
    );
}

#[test]
fn a_closed_shape_refuses_what_it_would_drop() {
    let reference = json!({"host": HOST, "block": block_key(1), "later": 1});
    assert!(serde_json::from_value::<phux_core::block::BlockRef>(reference).is_err());
    let home = json!({"unmatched": {"host_name": "a", "old_id": 1, "later": 1}});
    assert!(serde_json::from_value::<Home>(home).is_err());
    assert!(serde_json::from_value::<Home>(json!("later")).is_err());
}

#[test]
fn a_stack_is_never_empty_and_its_front_is_real() {
    let read = |blocks: &[u8], front: u32| {
        let blocks: Vec<_> = blocks.iter().map(|n| block_key(*n)).collect();
        serde_json::from_value::<Stack>(json!({"blocks": blocks, "front": front}))
    };
    assert!(read(&[1, 2], 1).is_ok());
    assert!(read(&[], 0).is_err());
    assert!(read(&[1, 2], 2).is_err());
    assert!(read(&[1], 70_000).is_err());
}

#[test]
fn options_never_print() {
    let options = Opaque {
        format: "terminal.launch/1".into(),
        bytes: b"TOKEN=hunter2".to_vec().into(),
    };
    assert_eq!(
        format!("{options:?}"),
        "Opaque(terminal.launch/1, 13 bytes)"
    );
}

#[test]
fn a_new_kind_of_person_or_device_does_not_cost_the_block() {
    let mut later = later_block();
    later["started_by"]["party"] = json!({"principal": {"device": "phone"}});
    later["acts_for"]["one"]["party"]["outside"]["kind"] = json!("service");
    let block: Block = returns(&later);
    let party = block.started_by.party.known();
    assert!(matches!(party, Some(Party::Principal(Open::Unknown(_)))));
    later["started_by"]["party"] = json!({"principal": {"credential": 1}});
    assert!(serde_json::from_value::<Block>(later).is_err(), "damaged");
}

#[test]
fn what_was_said_about_one_process_does_not_pass_to_the_next() {
    let mut block: Block = serde_json::from_value(later_block()).unwrap();
    let run = block.run.as_mut().unwrap();
    let next = run.proc.as_ref().unwrap().known;
    run.proc = Some(next.into());
    let written = serde_json::to_value(&block).unwrap();
    assert_eq!(written["run"]["proc"].get("later"), None);
}

#[test]
fn a_block_without_a_borrowed_mark_was_opened_from_here() {
    let mut row = later_block();
    row.as_object_mut().unwrap().remove("borrowed");
    assert!(!serde_json::from_value::<Block>(row).unwrap().borrowed);
}

#[test]
fn an_older_row_says_nothing_of_whether_it_converses() {
    let mut row = serde_json::to_value(crate::support::block(1)).unwrap();
    let facts = row["facts"].as_object_mut().unwrap();
    assert!(facts.remove("converses").is_some());
    let read: Block = serde_json::from_value(row.clone()).unwrap();
    assert!(!read.facts.converses);
    row["facts"]["converses"] = json!(true);
    let read: Block = serde_json::from_value(row).unwrap();
    assert!(read.facts.converses && read.facts.extra.is_empty());
}
