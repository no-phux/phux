use std::error::Error;

use super::*;

type Tested = Result<(), Box<dyn Error>>;

fn line(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn update(update: &Value) -> Vec<u8> {
    let params = json!({ "sessionId": "s", "update": update });
    line(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }))
}

fn says(kind: &str, id: Option<&str>, text: &str) -> Vec<u8> {
    let content = json!({ "type": "text", "text": text });
    update(&json!({ "sessionUpdate": kind, "messageId": id, "content": content }))
}

fn can(version: u64, loads: bool) -> Vec<u8> {
    let can = json!({ "loadSession": loads });
    line(&json!({ "id": 0, "result": { "protocolVersion": version, "agentCapabilities": can } }))
}

/// One that is asked to load its session.
fn loading() -> Result<Speaks, Over> {
    let mut speaks = Speaks::new("s".to_owned(), Path::new("/here"));
    assert_eq!(speaks.hears(&can(1, true))?, Heard::Load);
    speaks.loads();
    Ok(speaks)
}

fn loaded(speaks: &mut Speaks) -> Result<Heard, Over> {
    speaks.hears(&line(&json!({ "id": 1, "result": {} })))
}

fn texts(speaks: &mut Speaks) -> Vec<(Role, String)> {
    let entries = speaks.picture.cut().entries.into_iter();
    entries.map(|entry| (entry.role, entry.text)).collect()
}

#[test]
fn it_loads_the_session_and_offers_nothing() -> Tested {
    let mut speaks = Speaks::new("s".to_owned(), Path::new("/here"));
    let begins: Value = serde_json::from_slice(&Speaks::begins())?;
    assert_eq!(begins.pointer("/method"), Some(&json!("initialize")));
    let offers = begins.pointer("/params/clientCapabilities");
    assert_eq!(offers, Some(&json!({})));
    assert_eq!(speaks.hears(&can(1, true)), Ok(Heard::Load));
    let load: Value = serde_json::from_slice(&speaks.loads())?;
    let params = json!({ "sessionId": "s", "cwd": "/here", "mcpServers": [] });
    assert_eq!(
        (load.get("method"), load.get("params")),
        (Some(&json!("session/load")), Some(&params))
    );
    Ok(())
}

#[test]
fn one_that_cant_load_is_not_asked_to() {
    for (answer, why) in [
        (can(2, true), OTHER_VERSION),
        (can(1, false), CANT_LOAD),
        (line(&json!({ "id": 1, "result": {} })), UNKNOWN),
        (line(&json!({ "id": 0 })), UNKNOWN),
        (b"[]".to_vec(), UNKNOWN),
        (b"secret".to_vec(), UNKNOWN),
    ] {
        let mut speaks = Speaks::new("s".to_owned(), Path::new("/here"));
        assert_eq!(speaks.hears(&answer), Err(why.into()));
    }
}

#[test]
fn whatever_it_asks_for_is_refused() -> Tested {
    let mut speaks = loading().map_err(|over| over.why)?;
    for (method, no) in [
        ("session/request_permission", "cancelled"),
        ("fs/read_text_file", "Method not found"),
        ("terminal/create", "Method not found"),
    ] {
        let asks = line(&json!({ "id": "x1", "method": method, "params": {} }));
        let Ok(Heard::Answer(answer)) = speaks.hears(&asks) else {
            return Err(method.into());
        };
        let answer = String::from_utf8(answer)?;
        assert!(answer.contains(no) && answer.contains("\"x1\""), "{answer}");
    }
    Ok(())
}

#[test]
fn messages_are_joined_by_their_name_or_their_place() -> Result<(), Over> {
    let mut speaks = loading()?;
    for said in [
        says("user_message_chunk", Some("1"), "Hi\u{1b}[1m"),
        says("agent_message_chunk", Some("1"), "Hel"),
        says("agent_message_chunk", Some("1"), "lo"),
        says("agent_thought_chunk", None, "hm"),
        says("agent_thought_chunk", None, "m"),
        says("agent_message_chunk", None, "A"),
        says("user_message_chunk", None, "B"),
        update(&json!({ "sessionUpdate": "plan", "entries": [] })),
        update(&json!({ "sessionUpdate": "session_info_update", "title": "T\nt" })),
    ] {
        assert_eq!(speaks.hears(&said)?, Heard::Nothing);
    }
    let other = json!({ "sessionId": "child", "update": {
        "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "no" }
    } });
    speaks.hears(&line(
        &json!({ "method": "session/update", "params": other }),
    ))?;
    assert!(!speaks.is_loaded());
    loaded(&mut speaks)?;
    assert!(speaks.is_loaded());
    assert_eq!(speaks.picture.state().title.as_deref(), Some("T t"));
    let had = texts(&mut speaks);
    let had: Vec<_> = had
        .iter()
        .map(|(role, text)| (*role, text.as_str()))
        .collect();
    let all = [
        (Role::User, "Hi"),
        (Role::Assistant, "Hello"),
        (Role::Thinking, "hmm"),
        (Role::Assistant, "A"),
        (Role::User, "B"),
    ];
    assert_eq!(had, all);
    Ok(())
}

#[test]
fn a_tool_is_one_entry_that_changes() -> Result<(), Over> {
    let mut speaks = loading()?;
    let long = format!("{}end\u{7}", "o".repeat(9999));
    for call in [
        json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "title": "ls\n-l", "name": "Bash", "kind": "execute", "status": "pending" }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "1", "kind": "execute", "status": "completed",
            "content": [{ "type": "content", "content": { "type": "text", "text": long } }] }),
        json!({ "sessionUpdate": "tool_call", "toolCallId": "2", "title": "x", "kind": "read" }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "2", "status": "failed", "rawOutput": "gone" }),
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": "never", "status": "failed" }),
    ] {
        speaks.hears(&update(&call))?;
    }
    let entries = speaks.picture.cut().entries;
    let had = entries.iter().filter_map(|entry| {
        let tool = entry.tool.as_ref()?;
        let last = tool.output.get(tool.output.len().saturating_sub(4)..)?;
        Some((
            tool.name.as_str(),
            tool.summary.as_str(),
            tool.status,
            last,
            entry.truncated,
        ))
    });
    let all = [
        ("Bash", "ls -l", ToolStatus::Ok, "oend", true),
        ("read", "x", ToolStatus::Error, "gone", false),
    ];
    assert_eq!(had.collect::<Vec<_>>(), all);
    Ok(())
}

/// As when a person went back in the conversation.
#[test]
fn one_that_is_another_now_is_loaded_again() -> Result<(), Over> {
    let changed = line(&json!({ "method": CHANGED }));
    let mut speaks = loading()?;
    speaks.hears(&says("user_message_chunk", None, "old"))?;
    // It changes while it is loaded, so this one is not shown.
    assert_eq!(speaks.hears(&changed)?, Heard::Nothing);
    assert_eq!(loaded(&mut speaks)?, Heard::Load);
    assert!(!speaks.is_loaded());
    speaks.loads();
    assert!(texts(&mut speaks).is_empty());
    speaks.hears(&says("user_message_chunk", None, "new"))?;
    loaded(&mut speaks)?;
    assert_eq!(texts(&mut speaks), [(Role::User, "new".to_owned())]);
    assert_eq!(speaks.hears(&changed)?, Heard::Load);
    assert!(speaks.is_loaded(), "it is shown until it is loaded again");
    speaks.loads();
    assert!(!speaks.is_loaded());
    Ok(())
}

#[test]
fn why_it_cant_is_said_and_marked_as_theirs() -> Tested {
    let mut speaks = loading().map_err(|over| over.why)?;
    let no = line(&json!({ "id": 1, "error": { "code": -1, "message": "No\nfile\u{1b}[2J" } }));
    let over = speaks.hears(&no).err().ok_or("it goes on")?;
    assert_eq!((over.why, over.says.as_deref()), (REFUSED, Some("No file")));
    Ok(())
}
