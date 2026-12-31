//! Stored rows and the requests that change them.

use phux_protocol::v2::{HostKey, InstanceId, OperationId};
use serde_json::{Value, json};

use super::{FAR, HOST, block, here, session, tab};

pub(super) const OPERATION: OperationId = OperationId::from_bytes([0x0F; 16]);
pub(super) const SERVER: InstanceId = InstanceId::from_bytes([0x51; 16]);

pub(super) fn who(party: &Value, evidence: &Value) -> Value {
    json!({ "party": party, "evidence": evidence, "label": "Anna" })
}

pub(super) fn owner() -> Value {
    who(&json!({"principal": "owner"}), &json!("issued"))
}

/// Every party and every way to know one.
pub(super) fn attributions() -> Vec<Value> {
    let outside = |kind| json!({"outside": {"creator": "acme.board", "id": "u-1", "kind": kind}});
    vec![
        owner(),
        who(
            &json!({"principal": {"credential": "phone"}}),
            &json!("same_session"),
        ),
        who(&json!({"principal": "system"}), &json!("imported")),
        who(&json!({"block": here(1)}), &json!({"relayed": {"by": FAR}})),
        who(
            &outside("person"),
            &json!({"vouched": {"by": "acme.board"}}),
        ),
        who(&outside("agent"), &json!("unconfirmed")),
        who(&outside("program"), &json!("unconfirmed")),
        who(&json!("unknown"), &json!("unconfirmed")),
    ]
}

pub(super) fn facts(ends_with: &str) -> Value {
    json!({
        "placeable": true, "needs_binding": false, "can_be_bound_to": true,
        "can_run_again": true, "controllable": true, "ends_with": ends_with,
        "holds_server": false, "converses": true,
    })
}

pub(super) fn made_by() -> Value {
    json!({"creator": "acme.board", "flavor": "wide", "from": "acme", "base": "plain"})
}

pub(super) fn proc() -> Value {
    json!({"pid": 7, "pgid": 7, "start_raw": 99, "boot_id": vec![3; 16]})
}

pub(super) fn outcomes() -> Vec<Value> {
    vec![
        json!({"exited": {"code": 1}}),
        json!({"signaled": {"signal": 9}}),
        json!({"finished": {"ok": true}}),
        json!({"not_started": {"stage": "open", "errno": 2}}),
        json!("unobserved"),
    ]
}

/// 32 times the byte 1.
const DIGEST: &str = "aeaqcaibaeaqcaibaeaqcaibaeaqcaibaeaqcaibaeaqcaibaeaq";

fn whys() -> Vec<Value> {
    vec![
        json!("not_placed"),
        json!("hidden"),
        json!("no_view"),
        json!({"shown_with": {"block": block(1)}}),
        json!({"popup": {"client": "4"}}),
        json!({"shown_on": {"host": FAR}}),
    ]
}

/// A block with every field set. The choices change with `n`, which goes
/// round all of them within [`BLOCKS`].
fn row(n: usize) -> Value {
    let pick = |of: Vec<Value>| of[n % of.len()].clone();
    let state = ["starting", "running", "stopping", "ended", "failed", "lost"][n % 6];
    let run = json!({
        "id": 2, "server": SERVER, "generation": 4, "state": state, "started": 3,
        "ended": 4, "outcome": pick(outcomes()), "proc": proc(),
        "stop": (["asking", "force"][n % 2]),
        "why": "there is no browser here",
    });
    let homes = vec![
        json!("here"),
        json!({"on": FAR}),
        json!({"unmatched": {"host_name": "studio", "old_id": 7}}),
    ];
    let acts_for = vec![json!("unknown"), json!({"one": owner()}), json!("shared")];
    json!({
        "key": block(1), "alias": 7, "session": session(1), "home": pick(homes),
        "borrowed": true, "facts": facts(["server", "creator", "itself"][n % 3]),
        "made_by": made_by(), "name": "tests",
        "detached": {"why": pick(whys()), "since": 5},
        "bound_to": block(2), "runs_in": here(2),
        "started_by": pick(attributions()), "acts_for": pick(acts_for),
        "reach": (["owner_only", "granted"][n % 2]), "created": 3,
        "chosen": {"name": true, "reach": true},
        "on_end": (["remove", "keep"][n % 2]), "run": run, "external": "their id",
        "needs": ["later"], "revision": 12, "tags": ["build", "ci"],
        "notices": (["unread_only", "off"][n % 2]),
    })
}

const BLOCKS: usize = 8;

pub(super) fn blocks() -> Vec<Value> {
    (0..BLOCKS).map(row).collect()
}

pub(super) fn a_session() -> Value {
    json!({
        "key": session(1), "name": "work", "lifetime": "persistent", "awaiting": true,
        "place": 4096, "notices": "off", "tabs": [tab(1), tab(2)], "view": 40, "created": 1, "needs": ["later"], "revision": 6,
        "attrs": {
            "project": "p", "directory": "/work", "host_label": "studio",
            "repository": {
                "id": "github.com/a/b", "name": "b", "checkout": "/work", "branch": "main",
                "linked_worktree": true, "host": "studio",
            },
            "mission_task": "0f", "project_link": "p",
        },
    })
}

pub(super) fn a_tab() -> Value {
    let leaf = |n| json!({"leaf": {"blocks": [block(n)], "front": 0}});
    let below = json!({"split": {
        "axis": "column", "share": 5000, "first": leaf(2), "second": leaf(3),
    }});
    json!({
        "key": tab(1), "session": session(1), "name": "build", "locked": true, "revision": 3,
        "needs": ["later"],
        "layout": {"split": {"axis": "row", "share": 2500, "first": leaf(1), "second": below}},
    })
}

pub(super) fn closes() -> Vec<Value> {
    let targets = [
        json!({"block": block(1)}),
        json!({"tab": tab(1)}),
        json!({"session": session(1)}),
    ];
    let close = |target| {
        json!({
            "close": OPERATION, "by": owner(), "target": target, "asked": 5, "until": 9,
            "force": true,
        })
    };
    targets.into_iter().map(close).collect()
}

pub(super) fn owed() -> Value {
    json!({"host": FAR, "block": block(1), "close": OPERATION, "since": 5, "force": true})
}

pub(super) fn stop() -> Value {
    let run = row(0)["run"].clone();
    json!({
        "block": block(1), "creator": "acme.board", "run": run, "ends_with": "itself",
        "bound_to": block(2), "close": OPERATION, "since": 5, "force": true,
    })
}

fn new_block(start: &str, acts_for: &Value) -> Value {
    json!({
        "key": block(9), "made_by": made_by(), "name": "tests", "options_digest": DIGEST,
        "on_end": "keep", "bound_to": block(1), "runs_in": here(1), "acts_for": acts_for,
        "reach": "granted", "external": "x", "borrow": true, "start": start,
        "notices": "unread_only",
    })
}

fn new_tab() -> Value {
    let stack =
        |start, acts_for| json!({"leaf": {"blocks": [new_block(start, &acts_for)], "front": 0}});
    let first = stack("yes", json!("unknown"));
    let who = json!({"party": {"principal": "owner"}, "label": "Anna"});
    let second = stack("later", json!({"one": who}));
    json!({
        "name": "build", "locked": true,
        "layout": {"split": {"axis": "row", "share": 5000, "first": first, "second": second}},
    })
}

fn places() -> Vec<Value> {
    let beside = |side| json!({"beside": {"block": block(1), "side": side, "share": 5000}});
    let mut places = vec![
        json!({"new_tab": {"session": session(1), "index": 1, "name": "n"}}),
        beside("left"),
        beside("right"),
        beside("above"),
        beside("below"),
        json!({"stack": {"with": block(1)}}),
        json!({"edge": {"tab": tab(1), "side": "right", "share": 2500}}),
        json!({"instead_of": {"block": block(1)}}),
    ];
    let away = |why| json!({"detached": {"session": session(1), "why": why}});
    places.extend(whys().into_iter().map(away));
    places
}

/// A new block that names its parent.
fn child_of(parent: &Value) -> Value {
    let mut child = new_block("yes", &json!("unknown"));
    child["parent"] = parent.clone();
    json!({"open": {"block": child, "at": places()[0], "on": null}})
}

/// Every request, and every place one can name.
fn ops() -> Vec<Value> {
    let attrs = a_session()["attrs"].clone();
    let make = json!({
        "name": "work", "lifetime": "ephemeral", "attrs": attrs, "tabs": [new_tab()],
    });
    let one = new_block("already_running", &json!("shared"));
    let mut ops = vec![
        json!({"session_create": make}),
        json!({"session_ensure": make}),
        json!({"session_rename": {"session": session(1), "name": "n"}}),
        json!({"session_set_lifetime": {"session": session(1), "lifetime": "persistent"}}),
        json!({"session_set_project": {"session": session(1), "project": "p"}}),
        json!({"session_notices": {"session": session(1), "notices": "off"}}),
        json!({"session_move": {"session": session(1), "before": session(2)}}),
        json!({"session_accept": {"session": session(1), "expected": 2}}),
        json!({"tab_open": {"session": session(1), "index": 1, "tab": new_tab()}}),
        json!({"tab_rename": {"tab": tab(1), "name": "n"}}),
        json!({"tab_lock": {"tab": tab(1), "locked": true}}),
        json!({"tab_move": {"tab": tab(1), "to": session(2), "index": 0}}),
        json!({"open": {"block": one, "at": places()[0], "on": FAR}}),
        child_of(&json!("nobody")),
        child_of(&json!({"block": block(1)})),
        json!({"swap": {"a": block(1), "b": block(2)}}),
        json!({"set_divider": {"between": [block(1), block(2)], "share": 3333}}),
        json!({"set_front": {"block": block(1)}}),
        json!({"block_rename": {"block": block(1), "name": "n"}}),
        json!({"block_rename": {"block": block(1), "name": "n", "apart": {"had": "o"}}}),
        json!({"block_tag": {"block": block(1), "add": ["build"], "remove": ["old"]}}),
        json!({"block_notices": {"block": block(1), "notices": "on"}}),
        json!({"set_reach": {"block": block(1), "reach": "owner_only"}}),
        json!({"set_acts_for": {"block": block(1), "acts_for": "shared"}}),
        json!({"rebind": {"block": block(1), "bound_to": block(2), "runs_in": here(2)}}),
        json!({"undo_close": {"close": OPERATION}}),
        json!({"stop_run": {"block": block(1), "run": 2, "force": true}}),
        json!({"run_again": {
            "block": block(1), "expected": 2, "options_digest": DIGEST,
        }}),
        json!({"undo": {"original": OPERATION}}),
    ];
    let place = |at| json!({"place": {"block": block(1), "at": at}});
    ops.extend(places().into_iter().map(place));
    let close = |row: Value| {
        json!({"close": {
            "target": row["target"], "undo_for_ms": 5000, "only_if_empty": true, "force": true,
        }})
    };
    ops.extend(closes().into_iter().map(close));
    ops
}

pub(super) fn records() -> Vec<(&'static str, Vec<Value>)> {
    let host: HostKey = HOST;
    vec![
        ("Op", ops()),
        ("Attribution", attributions()),
        ("ProcIdentity", vec![proc()]),
        ("Outcome", outcomes()),
        (
            "Target",
            vec![
                json!("host"),
                json!({"block": here(1)}),
                json!({"creator": "acme.board"}),
            ],
        ),
        (
            "DataAt",
            vec![
                json!("host"),
                json!({"session": session(1)}),
                json!({"tab": tab(1)}),
                json!({"block": block(1)}),
            ],
        ),
        (
            "Subscription",
            vec![json!({
                "host": true, "every_session": true, "blocks": [here(1)],
                "sessions": [{"host": host, "session": session(1)}],
            })],
        ),
    ]
}
