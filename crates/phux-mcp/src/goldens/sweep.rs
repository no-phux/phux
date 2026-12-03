//! The sweep proving no in-process tool spawns the CLI.

use serde_json::{Value, json};

use crate::cli_adapter::spawn_record;
use crate::tool_table::{Exec, TOOLS};

/// Every in-process tool with minimal valid arguments against a socket
/// nothing listens on: each fails at connect (or earlier), and none may
/// reach the CLI adapter.
fn sweep_args(tool: &str) -> Value {
    let dead = "/nonexistent/phux-mcp-sweep.sock";
    let mut args = match tool {
        "phux_terminal_operation" | "phux_terminal_create" => {
            json!({"idempotency_key":"0123456789abcdef0123456789abcdef", "session":"aebagbafaydqqcikbmga2dqpca"})
        }
        "phux_execution_result" => json!({"execution":{
            "authority":"aebagbafaydqqcikbmga2dqpca", "resource":"aebagbafaydqqcikbmga2dqpca",
            "activation":1, "instance":"0123456789abcdef0123456789abcdef"
        }}),
        "phux_operation_status" => json!({ "idempotency_key": "0123456789abcdef0123456789abcdef" }),
        "phux_api_describe" | "phux_ls" | "phux_spawn" | "phux_agent_clear" | "phux_agent_list"
        | "phux_whoami" | "phux_approvals" => {
            json!({})
        }
        "phux_snapshot"
        | "phux_agent_show"
        | "phux_agent_explain"
        | "phux_agent_questions"
        | "phux_resource_methods"
        | "phux_resource_show"
        | "phux_tree_snapshot"
        | "phux_surface_snapshot" => {
            json!({ "target": "@1" })
        }
        "phux_wait" | "phux_watch" | "phux_resource_wait" => {
            json!({ "target": "@1", "timeout_secs": 1 })
        }
        "phux_tree_wait" => json!({ "target": "@1", "until": "x", "timeout_secs": 1 }),
        "phux_documents" => json!({}),
        "phux_document_navigate" => json!({ "target": "@1", "url": "about:blank" }),
        "phux_document_click" => json!({ "target": "@1", "x": 1, "y": 1 }),
        "phux_document_key" => json!({ "target": "@1", "key": "Enter" }),
        "phux_document_scroll" => json!({ "target": "@1", "dx": 0, "dy": 1 }),
        "phux_click_element" => json!({ "target": "@1", "node": "0" }),
        "phux_app_open" => json!({ "name": "chrome", "browser": true, "headless": true }),
        "phux_app_close" => json!({ "pane": "@1", "confirm": true }),
        "phux_send_keys" => json!({ "target": "@1", "keys": ["x"] }),
        "phux_paste" | "phux_document_type" => json!({ "target": "@1", "text": "x" }),
        "phux_upload" => json!({ "target": "@1", "path": "local.bin" }),
        "phux_git" => json!({ "target": "@1", "op": "status" }),
        "phux_share_ls" | "phux_share_changes" => json!({ "name": "notes" }),
        "phux_share_read" | "phux_share_rm" => json!({ "name": "notes", "path": "note" }),
        "phux_share_write" => {
            json!({ "name": "notes", "path": "note", "text": "x", "if_absent": true })
        }
        "phux_share_edit" => {
            json!({ "name": "notes", "path": "note", "base_rev": 1, "old": "a", "new": "b" })
        }
        "phux_share_grep" => json!({ "name": "notes", "pattern": "x" }),
        "phux_kill" | "phux_rm" => json!({ "target": "@1", "confirm": true }),
        "phux_detach" => json!({ "confirm": true }),
        "phux_ask" => json!({ "target": "@1", "id": "q", "question": "ok?" }),
        "phux_signal" => json!({ "target": "@1", "signal": "freeze" }),
        "phux_tag" => json!({ "action": "ls", "target": "@1" }),
        "phux_rename" => json!({ "session": "a", "new_name": "b" }),
        "phux_insert_pane" => json!({ "target": "@1", "new_pane": "@2" }),
        "phux_move_pane" => json!({ "source": "@1", "target": "@2" }),
        "phux_swap_pane" => json!({ "first": "@1", "second": "@2" }),
        "phux_agent_set" => json!({ "name": "bot" }),
        "phux_approve" => json!({ "id": "0123456789abcdef0123456789abcdef", "decision": "deny" }),
        "phux_relaunch" => json!({ "target": "@1" }),
        "phux_organize" => json!({ "offline": true }),
        // A caller cannot choose an action runner's socket, config or cwd.
        // Refuse before touching local config or starting any process.
        "phux_plugin_action" => {
            return json!({"plugin_id": "none", "action_id": "none", "socket": dead});
        }
        "phux_plugin_profile" => {
            return json!({
                "plugin_id": "none", "action_id": "none",
                "config": "/nonexistent/phux-mcp-sweep/config.toml",
            });
        }
        // Coordination tools never take `socket`, so the sweep's dead socket
        // is refused before the work store is touched.
        coord
            if crate::coord_tools::SPECS
                .iter()
                .any(|spec| spec.name == coord) =>
        {
            json!({})
        }
        other => panic!("{other} is in-process but has no sweep arguments"),
    };
    args["socket"] = json!(dead);
    args
}

#[tokio::test]
async fn no_tool_outside_the_residue_spawns_a_subprocess() {
    let catalog = crate::tools::catalog();
    let names: Vec<&str> = catalog
        .as_array()
        .expect("catalog")
        .iter()
        .map(|tool| tool["name"].as_str().expect("name"))
        .collect();
    let _ = spawn_record::take();
    for row in TOOLS.iter().filter(|row| !matches!(row.exec, Exec::Cli(_))) {
        assert!(names.contains(&row.name), "stale row {}", row.name);
        let result = crate::tools::dispatch(row.name, &sweep_args(row.name)).await;
        if let Err(err) = &result {
            assert!(
                !err.0.contains("must not spawn the phux CLI"),
                "{} reached the CLI adapter: {}",
                row.name,
                err.0
            );
        }
        assert_eq!(
            spawn_record::take(),
            Vec::<String>::new(),
            "{} spawned the CLI",
            row.name
        );
    }

    // Positive control: a residue tool does reach the adapter, so an empty
    // record above is evidence, not a recorder that never fires.
    let _ = crate::tools::dispatch(
        "phux_doctor",
        &json!({ "socket": "/nonexistent/phux-mcp-sweep.sock" }),
    )
    .await;
    assert_eq!(spawn_record::take().len(), 1, "the residue control spawned");
}
