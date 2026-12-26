//! The command line of each tool, and what is made of what the verb says.

use serde_json::{Value, json};

use super::{call, cli_inputs, input, serves, takes, words};
use crate::cli_adapter::{CliAdapter, fake};
use crate::tools::{ToolError, ToolSpec, registry};

const TWO: &str = "/s/phux2.sock";
const ID: &str = "0123456789abcdef0123456789abcdef";

fn spec(name: &str) -> &'static ToolSpec {
    registry()
        .find(|spec| spec.name == name)
        .unwrap_or_else(|| panic!("no tool {name}"))
}

/// The tools that run their verb on a 2.0 server only.
fn taken() -> Vec<&'static ToolSpec> {
    registry()
        .filter(|spec| takes(spec, &json!({ "socket": TWO })))
        .collect()
}

/// Each tool, its arguments, and below it the command line they are.
const CASES: &str = include_str!("cases.txt");

#[test]
fn each_tool_has_the_command_line_of_its_verb() -> Tested {
    let cases = CASES.replace("ID", ID);
    let lines: Vec<_> = cases.lines().collect();
    for case in lines.chunks(2) {
        let (name, args) = case[0].split_once(' ').ok_or("no arguments")?;
        let args = serde_json::from_str(args)?;
        let words = words(name, &args).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(words.join(" "), case[1].trim_start(), "{name}");
    }
    Ok(())
}

/// A new tool or argument fails here until its verb has a place for it or it
/// is named as one that is refused.
#[test]
fn every_argument_has_a_place_on_the_command_line_or_is_refused_by_name() -> Tested {
    let mut refused = Vec::new();
    for spec in taken() {
        if cli_inputs::verb(spec.name).is_empty() {
            refused.push(spec.name.to_owned());
            continue;
        }
        let schema = (spec.schema)();
        for key in schema["inputSchema"]["properties"]
            .as_object()
            .ok_or("no properties")?
            .keys()
        {
            // Its place is not a flag: [`CASES`] has it, or `watch` does.
            if input(spec.name, &mut json!({ key: "x" })).is_some() {
                continue;
            }
            if matches!(
                key.as_str(),
                "op" | "area" | "decision" | "apply" | "url" | "max_events"
            ) || matches!(spec.name, "phux_terminal_create" | "phux_execution_result")
            {
                continue;
            }
            let args = match (spec.name, key.as_str()) {
                ("phux_git", "sha") => json!({ "action": "show", "sha": 1 }),
                ("phux_git", key) => json!({ "action": "log", key: 1 }),
                ("phux_tag", key) => json!({ "action": "add", key: "add" }),
                (_, key) => json!({ key: 1 }),
            };
            if cli_inputs::without_flag(spec.name, &args).is_some() {
                refused.push(format!("{} {key}", spec.name));
            }
        }
    }
    refused.sort();
    assert_eq!(
        refused,
        [
            "phux_documents",
            "phux_share_read line",
            "phux_share_read max_bytes",
            "phux_share_read max_lines",
            "phux_share_read offset",
        ]
    );
    Ok(())
}

#[test]
fn only_a_tool_that_asks_the_server_runs_its_verb_and_only_on_two() {
    let names: Vec<_> = taken().iter().map(|spec| spec.name).collect();
    for name in ["phux_ls", "phux_kill", "phux_git", "phux_documents"] {
        assert!(names.contains(&name), "{name}");
    }
    for name in [
        "phux_run",
        "phux_mail_send",
        "phux_plugin_profile",
        "phux_operation_status",
    ] {
        assert!(!names.contains(&name), "{name}");
    }
    assert!(!takes(
        spec("phux_ls"),
        &json!({ "socket": "/s/phux.sock" })
    ));
    assert!(serves(&json!({ "socket": TWO })));
}

async fn said(name: &str, args: Value, phux: &CliAdapter) -> Result<Value, ToolError> {
    call(spec(name), &args, phux).await
}

type Tested = Result<(), Box<dyn std::error::Error>>;

#[tokio::test]
async fn the_document_is_what_the_verb_prints() -> Tested {
    let (_dir, phux, log) = fake::scripted("{\n \"a\": 1\n}\n", "phux: warning: x\n", 0);
    let args = json!({ "target": "@1", "socket": TWO });
    assert_eq!(said("phux_snapshot", args, &phux).await?, json!({ "a": 1 }));
    assert_eq!(
        fake::logged(&log),
        ["snapshot", "--json", "--socket", TWO, "--", "@1"]
    );
    // A wait that is over has a result; any other failure is one.
    let (_dir, phux, _) = fake::scripted("{\"outcome\":\"timed_out\"}", "", 124);
    let over = said("phux_wait", json!({}), &phux).await?;
    assert_eq!(over["outcome"], "timed_out");
    let (_dir, phux, _) = fake::scripted("{\"answer\":{\"refused\":1}}", "", 1);
    let git = json!({ "target": "@1", "op": "pr" });
    let refused = said("phux_git", git, &phux).await.unwrap_err();
    assert_eq!(refused.document()["answer"]["refused"], 1);
    Ok(())
}

#[tokio::test]
async fn a_refusal_keeps_its_code_and_words() {
    let refusal = r#"{"schema_version":1,"error":{"code":"no_such_target","message":"no @9"}}"#;
    let (_dir, phux, _) = fake::scripted("", &format!("phux: warning: x\n{refusal}\n"), 1);
    let no = said("phux_snapshot", json!({ "target": "@9" }), &phux).await;
    let no = no.unwrap_err().document();
    assert_eq!(no["error"]["code"], "no_such_target");
    assert_eq!(no["error"]["message"], "no @9");
    let (_dir, phux, _) = fake::scripted("", "phux: broken\n", 1);
    let no = said("phux_ls", json!({}), &phux).await.unwrap_err();
    assert_eq!(no.0, "phux: broken");
}

/// What the tool's schema forbids does not reach the verb, and neither does
/// what it cannot be told.
#[tokio::test]
async fn what_is_refused_here_starts_nothing() {
    let phux = CliAdapter::new("must-not-execute");
    for (name, args, words) in [
        ("phux_ls", json!({ "extra": 1 }), "extra"),
        ("phux_kill", json!({ "target": "@1" }), "confirm"),
        (
            "phux_tree_wait",
            json!({ "target": "@1", "until": "x", "timeout_secs": 0 }),
            "timeout_secs",
        ),
        (
            "phux_documents",
            json!({}),
            "phux_documents does not work on a phux 2.0",
        ),
        (
            "phux_share_read",
            json!({ "name": "n", "path": "p", "line": 1 }),
            "`line` of phux_share_read does not work on a phux 2.0",
        ),
    ] {
        let no = said(name, args, &phux).await.unwrap_err();
        assert!(no.0.contains(words), "{name}: {no}");
    }
}

#[tokio::test]
async fn a_watch_ends_after_so_many_events_or_with_its_time() -> Tested {
    let args = json!({ "target": "@1", "max_events": 2 });
    let lines = "printf '%s\\n' '{\"event\":\"a\"}' '{\"event\":\"b\"}'\n";
    let (_dir, phux, _) = fake::cli(&format!("{lines}exec sleep 60\n"));
    let watched = said("phux_watch", args.clone(), &phux).await?;
    assert_eq!(
        watched,
        json!({ "schema_version": 3, "count": 2, "events": [{ "event": "a" }, { "event": "b" }] })
    );
    let (_dir, phux, _) = fake::scripted("{\"event\":\"a\"}\n", "{\"error\":{}}", 124);
    let over = said("phux_watch", args.clone(), &phux).await?;
    assert_eq!(over["count"], 1);
    let (_dir, phux, _) = fake::scripted("{\"event\":\"a\"}\n", "phux: gone\n", 1);
    let before = said("phux_watch", args.clone(), &phux).await?;
    assert_eq!(before["count"], 1);
    let (_dir, phux, _) = fake::scripted("", "phux: gone\n", 1);
    let gone = said("phux_watch", args, &phux).await.unwrap_err();
    assert_eq!(gone.0, "phux: gone");
    Ok(())
}

#[tokio::test]
async fn a_picture_is_an_image_and_no_tree_in_time_is_a_result() -> Tested {
    let target = json!({ "target": "@1" });
    let picture = include_bytes!("../../../phux-core/testdata/baseline-5x3.jpg");
    let (dir, phux, _) = fake::cli("cat \"$(dirname \"$0\")/picture\"\n");
    std::fs::write(dir.path().join("picture"), picture)?;
    let seen = said("phux_surface_snapshot", target, &phux).await?;
    assert_eq!(
        (&seen["width"], &seen["format"]),
        (&json!(5), &json!("jpeg"))
    );
    let image = &seen[crate::document_tools::IMAGE_CONTENT_KEY];
    assert_eq!(image["mimeType"], "image/jpeg");

    let until = json!({ "target": "@1", "until": "Save" });
    let (_dir, phux, log) = fake::scripted(r#"{"seq":1,"document":{}}"#, "", 0);
    let found = said("phux_tree_wait", until.clone(), &phux).await?;
    assert_eq!(found["outcome"], "matched");
    assert_eq!(
        fake::logged(&log).join(" "),
        "agent tree follow --timeout 60 --until Save --json -- @1"
    );
    for (code, is_late) in [("timed_out", true), ("workload", false)] {
        let why = format!("{{\"error\":{{\"code\":\"{code}\",\"message\":\"x\"}}}}");
        let (_dir, phux, _) = fake::scripted("", &why, 1);
        let over = said("phux_tree_wait", until.clone(), &phux).await;
        assert_eq!(
            over.is_ok_and(|over| over["outcome"] == "timed_out"),
            is_late
        );
    }
    Ok(())
}

/// What an agent types, sends or answers may be a secret. The fake fails when
/// it is started with it.
#[tokio::test]
async fn no_text_is_on_the_command_line() {
    let text = "-a secret";
    let at = |key: &str| json!({ "target": "@1", key: text });
    for (name, args) in [
        ("phux_paste", at("text")),
        ("phux_send_keys", json!({ "target": "@1", "keys": [text] })),
        (
            "phux_ask",
            json!({ "target": "@1", "id": "q", "question": text }),
        ),
        (
            "phux_agent_send_keys",
            json!({ "target": "@1", "keys": [text] }),
        ),
        ("phux_agent_prompt", at("text")),
        (
            "phux_agent_answer",
            json!({ "target": "@1", "id": "q", "text": text }),
        ),
    ] {
        let (_dir, phux, log) = fake::cli("echo '{}'\n");
        let done = if takes(spec(name), &json!({ "socket": TWO })) {
            said(name, args, &phux).await
        } else {
            crate::tools::call_with_adapter(name, &args, &phux).await
        };
        assert!(done.is_ok(), "{name}: {done:?}");
        let mut words = fake::logged(&log).into_iter();
        assert!(words.any(|word| word.ends_with(text)), "{name}");
    }
}

/// `phux share write` has no argument for it.
#[tokio::test]
async fn the_text_of_a_file_follows_the_words() -> Tested {
    let (dir, phux, _) = fake::cli("cat > \"$(dirname \"$0\")/read\"\necho '{}'\n");
    let args = json!({ "name": "n", "path": "p", "if_absent": true, "text": "a\nb" });
    said("phux_share_write", args, &phux).await?;
    let read = std::fs::read_to_string(dir.path().join("read"))?;
    assert_eq!(read, "a\nb");
    Ok(())
}
