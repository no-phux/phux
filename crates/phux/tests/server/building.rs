//! The JSON that docs/building.md shows is what phux prints.
//!
//! Every key that a `<!-- contract: NAME -->` block of the page shows is
//! printed, with the same JSON type. New keys are allowed; one that is
//! removed, renamed or of another type fails here, and the page changes with it.

use serde_json::Value;

use crate::cli::{claude, phux, with};
use crate::cli_watch::hears;
use crate::server::{Server, until};

const PAGE: &str = include_str!("../../../../docs/building.md");

/// The JSON block after `<!-- contract: NAME -->`.
fn documented(name: &str) -> Value {
    let marker = format!("<!-- contract: {name} -->\n```json\n");
    let (_, after) = PAGE.split_once(&marker).expect(&marker);
    let (block, _) = after.split_once("\n```").expect("the end of the block");
    serde_json::from_str(block).expect(name)
}

/// A `null` on the page may be anything, and the first element of its array
/// stands for all.
fn is_as_shown(path: &str, shown: &Value, printed: &Value) {
    match (shown, printed) {
        (Value::Object(shown), Value::Object(printed)) => {
            for (key, value) in shown {
                let path = format!("{path}.{key}");
                let printed = printed.get(key);
                let printed = printed.unwrap_or_else(|| panic!("{path} is not printed"));
                is_as_shown(&path, value, printed);
            }
        }
        (Value::Array(shown), Value::Array(printed)) => {
            let Some(first) = shown.first() else { return };
            assert!(!printed.is_empty(), "{path}: none printed");
            for (index, one) in printed.iter().enumerate() {
                is_as_shown(&format!("{path}[{index}]"), first, one);
            }
        }
        (Value::Null, _)
        | (Value::String(_), Value::String(_))
        | (Value::Number(_), Value::Number(_))
        | (Value::Bool(_), Value::Bool(_)) => {}
        _ => panic!("{path}: shown as {shown}, printed as {printed}"),
    }
}

fn assert_documented(name: &str, printed: &Value) {
    is_as_shown(name, &documented(name), printed);
}

#[test]
fn an_agent_that_waits_is_listed_as_the_page_shows() {
    let server = Server::new();
    let script = r"stty -icanon; printf '\033]2;Deploy the app\007'; cat; :";
    let at = with(&server, "demo", &[&claude(&server), "-c", script]);
    let listed = |state: &str| {
        until(state, || {
            let listed = phux(&server, &["agent", "list", "--json"]).json();
            (listed["agents"][0]["state"] == state).then_some(listed)
        })
    };
    listed("idle");
    for said in [
        &["agent", "set", &at, "--name", "reviewer"][..],
        &[
            "agent",
            "session",
            "open",
            "--provider",
            "claude",
            "--native-id",
            "4f0c2a9e",
            &at,
        ],
        &["agent", "report-state", &at, "blocked"],
    ] {
        phux(&server, said).ok();
    }
    assert_documented("agent-list", &listed("blocked"));
}

#[test]
fn a_question_is_told_and_answered_as_the_page_shows() {
    let server = Server::new();
    let at = with(&server, "demo", &["cat"]);
    let ask = ["ask", "--id", "deploy-7", "--suggest", "yes"];
    let args = [
        "watch",
        "--json",
        "--until",
        "asked",
        "--timeout",
        "20s",
        &at,
    ];
    let told = hears(&server, &args, |n| {
        let question = format!("Deploy to staging {n}?");
        let ask = [&ask[..], &["--suggest", "no", &at, &question]].concat();
        phux(&server, &ask);
    });
    assert_documented("asked-event", &told);

    let answer = [
        "agent", "answer", "--id", "deploy-7", "--choice", "1", "--json", &at,
    ];
    assert_documented("agent-answer", &phux(&server, &answer).json());
}
