//! What reads return and events say.

use serde_json::{Value, json};

use super::blocks::{
    OPERATION, SERVER, a_session, a_tab, blocks, closes, facts, made_by, outcomes, owed, owner,
    stop,
};
use super::creator::declaration;
use super::{FAR, HOST, block, here, session, tab};

pub(super) fn status(activity: &str) -> Value {
    json!({
        "title": "t", "activity": activity, "directory": "/work",
        "progress": {"done": 1, "total": 2}, "note": "n",
        "detail": {"made up": [1, {"by": "its creator"}]},
    })
}

pub(super) const ACTIVITIES: [&str; 5] = ["unknown", "idle", "working", "needs_you", "done"];

fn size(unit: &str) -> Value {
    json!({"width": 80, "height": 24, "unit": unit, "cell": [8, 16]})
}

fn client(id: u32) -> Value {
    json!({"id": id, "name": "tui"})
}

fn size_owner(unit: &str) -> Value {
    json!({"size": size(unit), "owner": client(1), "pinned": true, "waiting": [client(2)]})
}

fn typed() -> Value {
    json!({"client": client(1), "platform": "macos", "remote": true})
}

fn lease() -> Value {
    json!({"holder": client(1), "by": owner(), "until": 9})
}

fn down(why: &str) -> Value {
    json!({"why": why, "note": "open the app", "again": 9})
}

const DOWN: [&str; 4] = [
    "not_installed",
    "creator_away",
    "overloaded",
    "host_unreachable",
];

fn ask(form: &Value, answer_by: &str) -> Value {
    json!({
        "id": "q1", "revision": 2, "title": "Deploy?", "body": "To production", "form": form,
        "open_in": "https://acme.example/q1", "answerable": true, "answer_by": answer_by,
        "until": 9, "exact": true,
    })
}

pub(super) fn asks() -> Vec<Value> {
    let option = json!({"id": "a", "label": "A", "note": "n"});
    let items = json!([{"id": "a", "title": "A", "form": "confirm"}]);
    vec![
        ask(&json!("confirm"), "person"),
        ask(
            &json!({"choice": {"options": [option], "many": true, "custom": true}}),
            "anyone",
        ),
        ask(&json!({"text": {"multiline": true}}), "person"),
        ask(&json!({"several": {"items": items}}), "person"),
        ask(&json!({"fields": {"schema": "{}"}}), "person"),
        ask(&json!("open_link"), "person"),
    ]
}

const UNSEEN: [&str; 3] = ["output", "bell", "finished"];

fn unseen(what: &str) -> Value {
    json!({"what": what, "since": 8})
}

fn left() -> Vec<Value> {
    let mut why = vec![
        json!("closed"),
        json!("withdrawn"),
        json!({"moved": {"to": session(2)}}),
        json!("unshown"),
        json!("replaced"),
    ];
    let ended = |outcome| json!({"ended": {"outcome": outcome}});
    why.extend(outcomes().into_iter().map(ended));
    let left = |why| {
        json!({
            "block": block(5), "name": "tests", "made_by": made_by(), "converses": true, "at": 8,
            "why": why,
        })
    };
    why.into_iter().map(left).collect()
}

fn block_views() -> Vec<Value> {
    let units = ["none", "cells", "pixels"];
    let view = |(n, row): (usize, Value)| {
        json!({
            "block": row, "down": down(DOWN[n % 4]), "status": status(ACTIVITIES[n % 5]),
            "size": size_owner(units[n % 3]), "lease": lease(), "asks": asks(),
            "unseen": unseen(UNSEEN[n % 3]), "finished": 8, "typed": typed(),
        })
    };
    blocks().into_iter().enumerate().map(view).collect()
}

fn session_view() -> Value {
    json!({
        "host": HOST, "server": SERVER, "view": 40, "live": 9, "session": a_session(),
        "tabs": [a_tab()], "blocks": block_views(), "closes": closes(),
        "left": left(), "last_shown": {"tab": tab(1), "block": block(1)},
    })
}

fn host_line(link: &str) -> Value {
    json!({"host": FAR, "name": "studio", "link": link, "note": "n"})
}

fn client_line() -> Value {
    json!({
        "client": client(1), "platform": "macos", "session": session(1), "tab": tab(1),
        "block": here(1), "zoomed": true, "features": ["open_link"],
    })
}

fn creator_line() -> Value {
    json!({
        "name": "acme.board", "declared": declaration(), "down": down("creator_away"),
        "blocks": 2,
        "opens": [{"flavor": "board", "schemes": ["https"], "formats": ["text/plain"]}],
    })
}

fn session_line() -> Value {
    json!({"host": HOST, "session": a_session(), "blocks": 4, "needs_you": 1, "unseen": 2, "shown_at": 8})
}

fn changes() -> Vec<Value> {
    let key = block(1);
    vec![
        json!("missed"),
        json!("other"),
        json!({"session": a_session()}),
        json!("session_gone"),
        json!({"line": session_line()}),
        json!({"line_gone": {"host": HOST, "session": session(1)}}),
        json!({"tab": a_tab()}),
        json!({"tab_gone": {"tab": tab(1)}}),
        json!({"block": blocks()[0]}),
        json!({"block_gone": {"block": key, "left": left()[0]}}),
        json!({"unseen": {"block": key, "unseen": unseen("finished")}}),
        json!({"finished": {"block": key, "at": 8}}),
        json!({"closing": closes()[0]}),
        json!({"closing_over": {"close": OPERATION, "undone": true}}),
        json!({"owed": owed()}),
        json!({"owed_settled": {"host": FAR, "block": key, "close": OPERATION}}),
        json!({"ending": stop()}),
        json!({"ending_over": {"block": key, "run": 2}}),
        json!({"status": {"block": key, "status": status("idle")}}),
        json!({"ask": {"block": key, "ask": asks()[0]}}),
        json!({"ask_over": {"block": key, "ask": "q1"}}),
        json!({"size": {"block": key, "size": size_owner("cells")}}),
        json!({"lease": {"block": key, "lease": lease()}}),
        json!({"down": {"block": key, "down": down("overloaded")}}),
        json!({"custom": {"block": key, "name": "wiped"}}),
        json!({"host": host_line("up")}),
        json!({"host_gone": {"host": FAR}}),
        json!({"client": client_line()}),
        json!({"client_gone": {"client": 1}}),
        json!({"creator": creator_line()}),
        json!({"show": {"block": here(1), "by": owner()}}),
        json!({"data": {"at": "host", "key": "k", "revision": 3}}),
        json!({"typed": {"block": key, "typed": typed()}}),
    ]
}

pub(super) fn records() -> Vec<(&'static str, Vec<Value>)> {
    let links = ["up", "unreachable", "needs_update", "different_host"];
    let found = json!({
        "block": here(1), "alias": 7, "name": "tests", "session": session(1),
        "made_by": made_by(),
    });
    let flavor = json!({
        "made_by": made_by(), "other_names": ["big"], "title": "Wide", "facts": facts("itself"),
        "default": true,
    });
    vec![
        (
            "HostView",
            vec![json!({
                "host": HOST, "server": SERVER, "name": "studio", "intake": session(9), "opens": "work", "live": 3,
                "sessions": [session_line()], "hosts": links.map(host_line), "clients": [client_line()], "owed": [owed()], "stops": [stop()],
            })],
        ),
        ("SessionView", vec![session_view()]),
        (
            "Looked",
            vec![json!({"blocks": [{"block": here(1), "up_to": 8}]})],
        ),
        ("Matches", vec![json!({"blocks": [found]})]),
        ("FlavorList", vec![json!({"flavors": [flavor]})]),
        ("CreatorList", vec![json!({"creators": [creator_line()]})]),
        (
            "Applied",
            vec![json!({
                "operation": OPERATION, "again": true,
                "blocks": [{"block": here(1), "alias": 7, "run": 1}], "tabs": [tab(1)],
                "session": session(1), "views": [{"session": session(1), "view": 41}],
                "closing": {"close": OPERATION, "until": 9},
                "is_close": true,
            })],
        ),
        (
            "Refusal",
            vec![json!({
                "reason": "tab_locked", "why": ["n"], "blocks": [here(1)], "tabs": [tab(1)],
                "held_by": client(1), "again_in_ms": 500,
            })],
        ),
        (
            "Event",
            changes()
                .into_iter()
                .map(|change| json!({"change": change}))
                .collect(),
        ),
        ("Status", ACTIVITIES.map(status).to_vec()),
        ("Ask", asks()),
        (
            "Reply",
            vec![
                json!({"confirm": true}),
                json!({"choice": {"chosen": ["a"], "custom": "c"}}),
                json!({"text": "yes"}),
                json!({"several": {"a": {"confirm": false}}}),
                json!({"fields": {"port": 80}}),
            ],
        ),
        (
            "Tell",
            ["queue", "steer", "refuse"]
                .map(|when| json!({"text": "run the tests", "when_busy": when}))
                .to_vec(),
        ),
        (
            "TellResult",
            vec![json!("accepted"), json!("queued"), json!("typed")],
        ),
    ]
}
