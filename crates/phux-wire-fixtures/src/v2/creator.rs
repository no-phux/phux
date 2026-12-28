//! What a creator and the server say to each other.

use phux_protocol::v2::creator::{
    AnnounceBlock, Announcement, AnswerGiven, AnswerTaken, Asked, BlockInput, BlockResize,
    ClosedHere, Credit, Cut, CutWhy, Ended, InputTaken, InputVerdict, Keep, ListDone, LogOutput,
    Lost, MethodCall, MethodRead, MethodResult, NotKnown, NotTaken, OutputWatched, Ready, Rebind,
    Register, Released, Replaced, Reported, RequestFailed, Review, Reviewed, RunAnswered,
    RunResumed, Save, Saved, SnapshotOutput, Start, StartFailed, Started, StatusChanged, Stop,
    StreamOutput, Unasked, View, Withdraw, WithdrawExternal,
};
use phux_protocol::v2::{
    Act, BlockKey, CreatorGeneration, Failure, FromCreator, RunId, Secret, Stamp, ToCreator,
    Verdict,
};
use serde_json::{Value, json};

use super::blocks::{OPERATION, SERVER, facts, outcomes};
use super::client::{SIZE, data, opaque};
use super::live::{ACTIVITIES, status};
use super::{HOST, block, here, read, sample, written};

const GENERATION: CreatorGeneration = CreatorGeneration(4);
const BLOCK: BlockKey = block(1);
const RUN: RunId = RunId(2);

/// A creator that uses everything a declaration can say.
pub(super) fn declaration() -> Value {
    let verbs = [
        "inventory",
        "observe",
        "create",
        "bind",
        "input",
        "signal",
        "organize",
        "terminate",
    ];
    let need = |class| json!({"verbs": verbs, "class": class});
    let output = |name, delivery, class| json!({"name": name, "delivery": delivery, "formats": ["acme.a/1"], "watch": need(class)});
    let method = |effect, repeat| {
        json!({
            "name": "wipe", "effect": effect, "need": need("page"), "drives": true,
            "names": {"arg": "block", "need": need("window"), "ties": true}, "on_session": true,
            "args_schema": "{}", "result_schema": "{}", "repeat": repeat, "timeout_ms": 5000,
        })
    };
    let flavor = |unit| {
        json!({
            "name": "wide", "other_names": ["big"], "title": "Wide", "opens": false, "open_need": need("page"),
            "options_schema": "{}", "options_format": "acme.x/1",
            "outputs": [
                output("screen", "stream", "page"),
                output("events", "log", "window"),
                output("tree", "snapshot", "display"),
            ],
            "methods": [method("read", "safe"), method("write", "once"), method("dangerous", "once")],
            "events": [{"name": "wiped", "need": need("page"), "schema": "{}"}],
            "input": ["acme.stroke/1"], "input_need": need("page"), "size": unit, "uses_ssh_keys": true, "knows_reader": true,
            "facts": facts("creator"),
        })
    };
    json!({
        "name": "acme.board", "version": "1.2.0", "contract": 1, "requires": ["later"],
        "takes_flavors": true,
        "flavors": [flavor("none"), flavor("cells"), flavor("pixels")],
        "methods": [method("read", "safe")],
    })
}

fn contributed() -> Value {
    json!({"flavor": "poster", "from": "acme.extras"})
}

fn claim() -> Value {
    json!({
        "party": {"outside": {"creator": "acme.board", "id": "u-1", "kind": "person"}},
        "label": "Anna",
    })
}

fn announce(n: usize) -> Value {
    let roles = [json!("unknown"), json!({"one": claim()}), json!("shared")];
    json!({
        "external": "x", "flavor": "wide", "name": "n", "session": "work", "bound_to": BLOCK,
        "runs_in": here(1), "started_by": claim(), "acts_for": roles[n],
        "reach": (["owner_only", "granted"][n % 2]), "status": status(ACTIVITIES[n]),
        "again": claim(),
        "clear": ["name", "status", "acts_for", "reach"],
    })
}

pub(super) fn records() -> Vec<(&'static str, Vec<Value>)> {
    let block = here(1);
    let states = ["starting", "running", "stopping", "ended", "failed", "lost"];
    let runs = states.map(|state| {
        json!({
            "block": block, "run": 2, "flavor": "wide", "contributed": contributed(),
            "external": "x", "state": state,
        })
    });
    let mut withdrawn = vec![json!("archived"), json!("not_shared")];
    let ended = |outcome| json!({"ended": {"outcome": outcome}});
    withdrawn.extend(outcomes().into_iter().map(ended));
    vec![
        ("Declaration", vec![declaration()]),
        ("CreatorClaim", vec![claim()]),
        ("Announce", (0..3).map(announce).collect()),
        (
            "Announced",
            vec![
                json!({"new": {"block": block, "run": 1}}),
                json!({"known": {"block": block, "run": 2, "logs": {"events": 4}}}),
                json!({"closed_here": {"block": block, "closed": 9}}),
                json!({"held_elsewhere": {"block": block, "generation": 3}}),
            ],
        ),
        ("Withdrawn", withdrawn),
        ("Contributed", vec![contributed()]),
        (
            "GoneWhy",
            vec![json!("closed"), json!({"with": {"block": BLOCK}})],
        ),
        (
            "RunAnswer",
            vec![
                json!({"kept": {"logs": {"events": 4}}}),
                json!("closed_here"),
                json!({"held_elsewhere": {"generation": 3}}),
                json!("over"),
            ],
        ),
        (
            "Standing",
            vec![json!({
                "host": HOST, "server": SERVER, "runs": runs,
                "limits": {
                    "record": 1, "snapshot": 2, "event": 3, "asks": 4, "blocks": 5, "credit": 6,
                },
            })],
        ),
        (
            "StartSummary",
            vec![
                json!({"argv": ["cat"], "directory": "/work", "env_names": ["PATH"]}),
                json!({"argv": ["cat"], "directory": null, "env_names": [], "note": "Anew.", "whole": "Anew, with all of it."}),
            ],
        ),
    ]
}

pub(super) fn from() -> Vec<FromCreator> {
    let mut all = about_runs();
    all.extend(outputs());
    all.extend(answers());
    all
}

/// A message about [`RUN`] of [`BLOCK`], with these other fields.
macro_rules! about {
    ($message:ident { $($field:ident: $value:expr),* $(,)? }) => {
        $message {
            generation: GENERATION,
            block: BLOCK,
            run: RUN,
            $($field: $value,)*
        }
        .into()
    };
}

fn about_runs() -> Vec<FromCreator> {
    vec![
        Register {
            request_id: 1,
            declaration: written(declaration()),
            proof: Some(Secret([9; 32])),
        }
        .into(),
        about!(RunResumed {
            proc: Some(sample("ProcIdentity", 0)),
        }),
        ListDone {
            generation: GENERATION,
        }
        .into(),
        about!(Started {
            proc: Some(sample("ProcIdentity", 0)),
        }),
        about!(StartFailed {
            stage: "open".to_owned(),
            errno: Some(-2),
            message: "no such file".to_owned(),
        }),
        AnnounceBlock {
            request_id: 2,
            generation: GENERATION,
            what: sample("Announce", 1),
        }
        .into(),
        about!(Withdraw {
            why: sample("Withdrawn", 2),
        }),
        WithdrawExternal {
            generation: GENERATION,
            external: read("x".into()),
            why: sample("Withdrawn", 1),
        }
        .into(),
        about!(Rebind {
            bound_to: Some(block(2)),
            runs_in: Some(here(2)),
        }),
        about!(StatusChanged {
            status: sample("Status", 3),
        }),
        about!(Reported {
            name: "wiped".to_owned(),
            body: Some(opaque()),
        }),
        about!(Asked {
            ask: sample("Ask", 1),
        }),
        about!(Unasked {
            ask: read("q1".into()),
        }),
        about!(Ended {
            outcome: sample("Outcome", 0),
        }),
        about!(Keep { state: opaque() }),
        about!(Lost {}),
    ]
}

fn outputs() -> Vec<FromCreator> {
    vec![
        Cut {
            request_id: Some(7),
            generation: GENERATION,
            block: BLOCK,
            run: RUN,
            output: "screen".into(),
            format: "acme.a/1".into(),
            after: 30,
            size: Some(SIZE),
            why: Some(CutWhy::Resized),
            bytes: data(),
            more: Some(true),
            leaves_out: Some(true),
        }
        .into(),
        about!(StreamOutput {
            output: "screen".into(),
            seq: 31,
            bytes: data(),
        }),
        about!(LogOutput {
            output: "events".into(),
            source_seq: Some(4),
            at: Some(Stamp(9)),
            kind: "said".into(),
            withheld: Some(true),
            by: Some(sample("CreatorClaim", 0)),
            body: data(),
        }),
        about!(SnapshotOutput {
            output: "tree".into(),
            format: "acme.a/1".into(),
            size: Some(SIZE),
            body: data(),
        }),
    ]
}

fn answers() -> Vec<FromCreator> {
    vec![
        about!(InputTaken {
            operation: OPERATION,
            verdict: InputVerdict::Refused,
            why: Some("read only".to_owned()),
        }),
        about!(AnswerTaken {
            ask: read("q1".into()),
            operation: OPERATION,
            verdict: Verdict::Refused,
            why: Some("not now".to_owned()),
        }),
        MethodResult {
            request_id: 5,
            generation: GENERATION,
            result: opaque(),
        }
        .into(),
        RequestFailed {
            request_id: 5,
            generation: GENERATION,
            failure: Failure::Unknown,
            why: "it went away".to_owned(),
        }
        .into(),
        NotKnown {
            request_id: Some(5),
            what: "BLOCK_SING".to_owned(),
        }
        .into(),
        Saved {
            request_id: 8,
            generation: GENERATION,
            state: Some(opaque()),
        }
        .into(),
        Reviewed {
            request_id: 9,
            generation: GENERATION,
            options: opaque(),
            summary: sample("StartSummary", 0),
            needs_owner: true,
        }
        .into(),
    ]
}

pub(super) fn to() -> Vec<ToCreator> {
    let mut all = told();
    all.extend(asked());
    all
}

fn told() -> Vec<ToCreator> {
    vec![
        Ready {
            request_id: 1,
            generation: GENERATION,
            standing: sample("Standing", 0),
            proof: Secret([9; 32]),
        }
        .into(),
        Replaced {}.into(),
        about!(RunAnswered {
            answer: sample("RunAnswer", 0),
        }),
        about!(Released {
            external: Some(read("x".into())),
        }),
        Announcement {
            request_id: 2,
            generation: GENERATION,
            answer: sample("Announced", 2),
        }
        .into(),
        about!(BlockInput {
            act: Act::Typed,
            format: "acme.stroke/1".into(),
            bytes: data(),
            operation: Some(OPERATION),
            quiet_ms: Some(1000),
            for_reader: Some("claude".to_owned()),
        }),
        about!(BlockResize {
            size: SIZE,
            scale: Some(200),
        }),
        about!(OutputWatched {
            output: "screen".to_owned(),
            watched: true,
        }),
        Credit {
            generation: GENERATION,
            bytes: 65536,
        }
        .into(),
        about!(Stop {
            within_ms: Some(5000),
        }),
        about!(ClosedHere {
            why: sample("GoneWhy", 1),
            within_ms: Some(5000),
        }),
        NotTaken {
            request_id: Some(4),
            block: Some(BLOCK),
            run: Some(RUN),
            what: "BLOCK_STATUS".to_owned(),
            why: "an old run".to_owned(),
            external: Some(read("x".into())),
        }
        .into(),
    ]
}

fn asked() -> Vec<ToCreator> {
    vec![
        about!(Start {
            flavor: read("wide".into()),
            options: opaque(),
            saved: Some(opaque().into()),
            size: Some(SIZE),
            directory: Some("/work".to_owned()),
            colors: Some(opaque().into()),
            contributed: Some(sample("Contributed", 0)),
            socket: Some(data()),
            token: Some(Secret([9; 32])),
            scale: Some(200),
        }),
        MethodRead {
            request_id: 5,
            generation: GENERATION,
            block: Some(BLOCK),
            run: Some(RUN),
            method: "log.before".to_owned(),
            args: opaque(),
            by: sample("Attribution", 0),
            within_ms: Some(5000),
        }
        .into(),
        MethodCall {
            request_id: 6,
            generation: GENERATION,
            block: Some(BLOCK),
            run: Some(RUN),
            method: "wipe".to_owned(),
            args: opaque(),
            by: sample("Attribution", 0),
            within_ms: Some(5000),
            operation: OPERATION,
        }
        .into(),
        about!(View {
            request_id: 7,
            output: "screen".to_owned(),
            formats: vec!["acme.a/1".to_owned()],
            size: Some(SIZE),
        }),
        about!(AnswerGiven {
            ask: read("q1".into()),
            revision: 2,
            operation: OPERATION,
            by: sample("Attribution", 0),
            reply: sample("Reply", 0),
        }),
        about!(Save { request_id: 8 }),
        Review {
            request_id: 9,
            generation: GENERATION,
            flavor: read("wide".into()),
            options: opaque(),
            saved: Some(opaque().into()),
        }
        .into(),
    ]
}
