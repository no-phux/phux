#![expect(clippy::indexing_slicing, reason = "a test may panic")]

use serde_json::json;

use super::*;
use crate::Tested;

fn entries(message: Value) -> Vec<Entry> {
    let message = serde_json::from_value(message);
    message.map_or_else(|error| panic!("{error}"), Message::entries)
}

/// Id, role and text of each.
fn short(message: Value) -> Vec<(String, Role, String)> {
    let entries = entries(message).into_iter();
    entries
        .map(|entry| (entry.id, entry.role, entry.text))
        .collect()
}

fn one(id: &str, role: Role, text: &str) -> Vec<(String, Role, String)> {
    vec![(id.to_owned(), role, text.to_owned())]
}

#[test]
fn a_prompt_names_what_comes_with_it() {
    let files = json!([
        { "data": "aGVsbG8=", "mime": "text/plain", "source": { "type": "inline" }, "name": "a\nb.txt" },
        { "data": "", "mime": "image/png", "source": { "type": "inline" } },
    ]);
    let message = json!({ "id": "msg_1", "type": "user", "time": { "created": 1 }, "text": "see",
        "files": files });
    assert_eq!(
        short(message),
        one("msg_1", Role::User, "see\na b.txt\nimage/png")
    );
}

#[test]
fn a_step_is_its_parts() -> Tested {
    let message = json!({
        "id": "msg_1", "type": "assistant", "agent": "build",
        "model": { "id": "m", "providerID": "p", "variant": "high" },
        "time": { "created": 1, "streamed": 2 },
        "content": [
            { "type": "reasoning", "text": "hm", "time": { "created": 1, "completed": 2 } },
            { "type": "text", "text": "" },
            { "type": "text", "text": "I do" },
            { "type": "new" },
            { "type": "tool", "id": "call_1", "name": "shell", "time": { "created": 1 },
              "state": { "status": "running", "input": { "command": "ls\n-l" }, "metadata": {} } },
            { "type": "tool", "id": "call_2", "name": "read", "time": { "created": 1 },
              "state": { "status": "error", "input": { "path": "/a" },
                "content": [{ "type": "text", "text": "a" }, { "type": "file", "uri": "x", "mime": "y" }],
                "error": { "type": "t", "message": "not there" } } },
        ],
    });
    let message: Message = serde_json::from_value(message)?;
    assert!(message.is_open());
    let Message::Assistant(said) = &message else {
        panic!("{message:?}");
    };
    assert_eq!(
        said.model.as_ref().map(Model::label).as_deref(),
        Some("m (high)")
    );
    let entries = message.entries();
    let ids: Vec<_> = entries.iter().map(|entry| entry.id.as_str()).collect();
    let parts = ["reasoning/0", "text/1", "call_1", "call_2"].map(|id| format!("msg_1/{id}"));
    assert_eq!(ids, parts);
    let is_final: Vec<_> = entries.iter().map(|entry| entry.is_final).collect();
    assert_eq!(is_final, [true, true, false, true]);
    let tools: Vec<_> = entries.into_iter().filter_map(|entry| entry.tool).collect();
    assert_eq!(
        (tools[0].summary.as_str(), tools[0].status),
        ("ls -l", ToolStatus::Running)
    );
    assert_eq!(
        (tools[1].output.as_str(), tools[1].status),
        ("a\nnot there", ToolStatus::Error)
    );
    Ok(())
}

/// One that is written has an end only when that is said.
#[test]
fn a_step_that_is_written_is_open() {
    let message = |time: Value| {
        json!({ "id": "msg_1", "type": "assistant", "time": time,
            "content": [{ "type": "text", "text": "so" }],
            "retry": { "attempt": 1, "at": 2, "error": { "type": "t", "message": "busy" } } })
    };
    let open = entries(message(json!({ "created": 1 })));
    assert!(!open[0].is_final);
    assert_eq!(
        (open[1].id.as_str(), open[1].text.as_str()),
        ("msg_1/retry", "Trying again: busy")
    );
    let over = entries(message(json!({ "created": 1, "completed": 2 })));
    assert!(over.len() == 1 && over[0].is_final);
}

/// What only the model reads is not shown.
#[test]
fn notices_are_for_people() {
    let notice = |kind: &str, mut message: Value| {
        message["id"] = json!("msg_1");
        message["type"] = json!(kind);
        message["text"] = json!("for the model");
        message
    };
    let system = |text| one("msg_1", Role::System, text);
    assert_eq!(short(notice("system", json!({}))), []);
    assert_eq!(
        short(notice("synthetic", json!({ "metadata": { "agent": 1 } }))),
        []
    );
    let restarted = notice(
        "synthetic",
        json!({ "description": "Continuing after restart" }),
    );
    assert_eq!(short(restarted), system("Continuing after restart"));
    let child =
        json!({ "description": "tests", "metadata": { "agent": "General", "state": "completed" } });
    assert_eq!(
        short(notice("synthetic", child)),
        system("General: tests (completed)")
    );
    assert_eq!(
        short(notice("skill", json!({ "name": "poem" }))),
        system("Skill: poem")
    );
    assert_eq!(
        short(notice("agent-switched", json!({ "agent": "plan" }))),
        []
    );
    assert_eq!(short(notice("something-new", json!({}))), []);
}

#[test]
fn an_end_is_told_when_it_is_no_good_one() {
    let idle = |outcome: &str, error: Value| {
        short(json!({ "id": "msg_1", "type": "idle", "outcome": outcome, "error": error }))
    };
    assert_eq!(idle("succeeded", Value::Null), []);
    assert_eq!(
        idle("interrupted", Value::Null),
        one("msg_1", Role::System, "Interrupted")
    );
    let error = json!({ "type": "t", "message": "the model is broken" });
    assert_eq!(
        idle("failed", error),
        one("msg_1", Role::System, "the model is broken")
    );
    let compaction =
        json!({ "id": "msg_1", "type": "compaction", "status": "running", "summary": "x" });
    assert!(!entries(compaction)[0].is_final);
}

#[test]
fn a_command_of_a_person_is_a_tool() -> Tested {
    let shell = |status: &str, exit: i32| {
        let message = json!({ "id": "msg_1", "type": "shell", "command": "ls", "status": status,
            "exit": exit, "output": { "output": "x".repeat(5000) + "end", "cursor": 1 } });
        entries(message).remove(0).tool.ok_or("no tool")
    };
    let used = shell("exited", 0)?;
    assert_eq!(
        (used.status, used.output.len()),
        (ToolStatus::Ok, MAX_OUTPUT_BYTES)
    );
    assert!(used.output.ends_with("end"));
    assert_eq!(shell("exited", 1)?.status, ToolStatus::Error);
    assert_eq!(shell("killed", 0)?.status, ToolStatus::Error);
    assert_eq!(shell("running", 0)?.status, ToolStatus::Running);
    Ok(())
}

#[test]
fn a_call_is_told_in_one_line() {
    let cases = [
        (json!({ "path": "/a", "pattern": "x.*" }), "x.*"),
        (json!({ "questions": [{ "question": "Which?" }] }), "Which?"),
        (
            json!({ "limit": 3, "to": "b\nc", "deep": {} }),
            "limit=3 to=b c",
        ),
        (json!({}), ""),
        (json!("text"), ""),
    ];
    for (input, line) in cases {
        assert_eq!(summary(&input), line);
    }
    let long = json!({ "command": "x".repeat(5000) });
    assert_eq!(summary(&long).len(), MAX_SUMMARY_BYTES);
}
