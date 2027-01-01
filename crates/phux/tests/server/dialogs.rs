//! What Claude Code says of itself while it shows its dialogs, as it was
//! captured, and what becomes of the questions that its hook tells of.

use serde_json::Value;

use crate::cli::{claude, phux, with};
use crate::cli_asks::open_in;
use crate::server::{Server, until};

const CAPTURED: &str =
    include_str!("../../../phux-agent-rules/src/fixtures/claude/osc-7501-capture/reports.jsonl");

fn state(server: &Server, at: &str) -> String {
    let shown = phux(server, &["agent", "show", "--json", at]).json();
    let state = shown["agents"][0]["state"].as_str();
    state.unwrap_or_default().to_owned()
}

/// A person answers in the dialog itself, and no hook says so: only the
/// program does. A tool may run for long after that.
#[test]
fn a_question_ends_with_the_dialog_that_the_agent_says_it_has() {
    const SAYS: &str = r#"
while IFS= read -r line; do printf '\033]7501;%s\033\\' "$line"; done
"#;
    let server = Server::new();
    let at = with(&server, "work", &[&claude(&server), "-c", SAYS]);
    let lines: Vec<Value> = CAPTURED
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let (mut waited, mut asked, mut ended) = (false, 0, Vec::new());
    for report in lines.iter().filter_map(|line| line["report"].as_str()) {
        phux(&server, &["send-keys", &at, report, "Enter"]).ok();
        let says = report.strip_prefix("state=").unwrap();
        let (says, _) = says.split_once(':').unwrap();
        until(report, || (state(&server, &at) == says).then_some(()));
        let waits = says == "blocked";
        if waits {
            // Its hook starts with the dialog and is heard after the report.
            asked += 1;
            let words = format!("Claude needs you, {asked}");
            let ask = ["ask", "--for-program", &at, &words];
            until("the agent in front", || {
                (phux(&server, &ask).code == Some(0)).then_some(())
            });
            assert_eq!(open_in(&server, &at)["question"], words);
        } else if waited {
            until("nothing is asked", || {
                open_in(&server, &at)["id"].is_null().then_some(())
            });
            ended.push(says);
        }
        waited = waits;
    }
    // A yes, a no, an answer, and both dialogs of a tool that asks.
    assert_eq!(ended, ["working", "idle", "working", "working", "working"]);
}

/// The hook starts with the dialog, so it can be heard first.
#[test]
fn a_question_that_comes_before_the_report_ends_with_it() {
    let server = Server::new();
    let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'; read -r line; ");
    let script = [says("working"), says("blocked"), says("idle")].concat();
    let at = with(&server, "work", &[&claude(&server), "-c", &script]);
    let does = |wanted: &str| until(wanted, || (state(&server, &at) == wanted).then_some(()));
    does("working");
    until("the agent in front", || {
        let ask = ["ask", "--for-program", &at, "Go?"];
        (phux(&server, &ask).code == Some(0)).then_some(())
    });
    for (next, asks) in [("blocked", true), ("idle", false)] {
        phux(&server, &["send-keys", &at, "Enter"]).ok();
        does(next);
        until(next, || {
            (open_in(&server, &at)["id"].is_null() != asks).then_some(())
        });
    }
}

/// Whoever ran `phux ask` in the agent's block still waits.
#[test]
fn what_somebody_asks_stays_while_the_agent_goes_on() {
    let server = Server::new();
    let says = |state: &str| format!("printf '\\033]7501;state={state}\\007'; read -r line; ");
    let script = [says("blocked"), says("working"), says("idle")].concat();
    let at = with(&server, "work", &[&claude(&server), "-c", &script]);
    let does = |wanted: &str| until(wanted, || (state(&server, &at) == wanted).then_some(()));
    does("blocked");
    phux(&server, &["ask", "--id", "go", &at, "Go?"]).ok();
    for next in ["working", "idle"] {
        phux(&server, &["send-keys", &at, "Enter"]).ok();
        does(next);
        assert_eq!(open_in(&server, &at)["question"], "Go?", "{next}");
    }
}
