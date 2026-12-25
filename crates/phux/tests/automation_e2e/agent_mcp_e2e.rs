//! The `phux_agent_*` tools over the real adapter, CLI and server: every
//! reply matches the output schema the tool publishes, which is generated
//! from the document type the CLI prints.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;

use crate::common::ServerGuard;
use crate::mcp::Mcp;

#[test]
#[ignore = "spawns a real server, CLI and MCP adapter; run via `just e2e`."]
fn agent_tool_replies_match_their_published_schemas() {
    let server = ServerGuard::builder("agent-mcp")
        .seed_command("exec cat")
        .start();
    let mut mcp = Mcp::start(&server.socket, "agent-mcp-e2e", |_| {});
    let set = mcp.call(
        "phux_agent_set",
        &json!({"target": "work", "name": "bot", "state": "working"}),
    );
    let pane = set["terminal"].as_str().unwrap_or_default().to_owned();
    let target = json!({ "target": pane });
    mcp.call("phux_agent_list", &json!({}));
    mcp.call("phux_agent_show", &target);
    mcp.call("phux_agent_explain", &target);
    mcp.call(
        "phux_agent_send_keys",
        &json!({"target": pane, "keys": ["x"]}),
    );

    // Flip the record until the wait sees it go idle, so the satisfied
    // shape (edge, agent, detection) is the one checked.
    let done = AtomicBool::new(false);
    let waited = std::thread::scope(|scope| {
        scope.spawn(|| {
            for state in ["working", "idle"].iter().cycle() {
                if done.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
                server.run(&["agent", "set", &pane, "--name", "bot", "--state", state]);
            }
        });
        let waited = mcp.call(
            "phux_agent_wait",
            &json!({"target": pane, "until": ["idle"], "timeout_secs": 15}),
        );
        done.store(true, Ordering::SeqCst);
        waited
    });
    assert_eq!(waited["satisfied"], true, "{waited}");
    // The unsatisfied `--any` shape: every field but the counts is null.
    let any = mcp.call("phux_agent_wait", &json!({"any": true, "timeout_secs": 1}));
    assert_eq!(any["satisfied"], false, "{any}");
    mcp.call(
        "phux_agent_prompt",
        &json!({"target": pane, "text": "hi", "timeout_secs": 1}),
    );

    let opened = mcp.call(
        "phux_agent_session_open",
        &json!({"target": pane, "provider": "test"}),
    );
    let session = json!({ "target": opened["resource"] });
    mcp.call(
        "phux_agent_emit",
        &json!({"target": opened["resource"], "type": "prompt"}),
    );
    mcp.call("phux_agent_log", &session);
    mcp.call("phux_agent_session_close", &session);
    mcp.call("phux_agent_clear", &target);
}
