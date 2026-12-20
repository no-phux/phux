//! Schemas for the orchestration tools, and the two that still run the CLI.
//!
//! `phux_launch`, `phux_archive`, and `phux_project_inspect` stay on the CLI
//! residue (their reasons are in `crate::tool_table`); spawn, signal, tag,
//! rename, and the spatial edits run in-process in `crate::pane_tools`,
//! registered from here.

#![allow(
    clippy::similar_names,
    reason = "argv and parsed args are deliberately adjacent in thin CLI wrappers"
)]

use serde_json::{Map, Value, json};

use crate::cli_adapter::{CliAdapter, DEFAULT_CALL_TIMEOUT};
use crate::cli_inputs::{argv, strict};
use crate::pane_tools::{self, Spatial};
use crate::tools::{ToolError, ToolSpec};

/// The orchestration tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::cli("phux_launch", launch_schema, |args, adapter| {
        Box::pin(launch(args, adapter))
    }),
    ToolSpec::in_process("phux_spawn", spawn_schema, |args| {
        Box::pin(pane_tools::spawn(args))
    }),
    ToolSpec::in_process("phux_signal", signal_schema, |args| {
        Box::pin(pane_tools::signal(args))
    }),
    ToolSpec::in_process("phux_tag", tag_schema, |args| {
        Box::pin(pane_tools::tag(args))
    }),
    ToolSpec::in_process("phux_rename", rename_schema, |args| {
        Box::pin(pane_tools::rename(args))
    }),
    ToolSpec::in_process("phux_insert_pane", insert_schema, |args| {
        Box::pin(pane_tools::spatial(args, Spatial::Insert))
    }),
    ToolSpec::in_process("phux_move_pane", move_schema, |args| {
        Box::pin(pane_tools::spatial(args, Spatial::Move))
    }),
    ToolSpec::in_process("phux_swap_pane", swap_schema, |args| {
        Box::pin(pane_tools::spatial(args, Spatial::Swap))
    }),
    ToolSpec::cli("phux_archive", archive_schema, |args, adapter| {
        Box::pin(archive(args, adapter))
    }),
    ToolSpec::cli(
        "phux_project_inspect",
        project_inspect_schema,
        |args, adapter| Box::pin(project_inspect(args, adapter)),
    ),
];

pub(crate) fn string_schema() -> Value {
    json!({ "type": "string", "minLength": 1, "maxLength": 4096 })
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "the schema takes ownership of its generated properties object"
)]
pub(crate) fn schema(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": properties,
            "required": required,
        }
    })
}

fn launch_schema() -> Value {
    crate::cli_inputs::schema(
        "phux_launch",
        "Launch a configured agent integration, optionally creating it beside a split leaf in the shared arrangement.",
        &[
            "integration",
            "list",
            "target",
            "split",
            "ratio",
            "cwd",
            "extra",
            "socket",
        ],
        &json!({
            "ratio": { "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1 },
        }),
    )
}

fn spawn_schema() -> Value {
    schema(
        "phux_spawn",
        "Spawn a pane without attaching; target/split/ratio atomically creates it beside a split leaf in the shared arrangement.",
        json!({
            "target": string_schema(),
            "satellite": string_schema(),
            "split": placement_split_schema(),
            "ratio": { "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1 },
            "cwd": string_schema(),
            "command": { "type": "array", "maxItems": 64, "items": string_schema() },
            "retain_secs": {
                "type": "integer",
                "minimum": 0,
                "maximum": 86400,
                "description": "Unplaced spawn only. Keep the pane inspectable this many seconds after its process exits (0: the server's default).",
            },
            "idempotency_key": {
                "type": "string",
                "minLength": 32,
                "maxLength": 32,
                "pattern": "^[0-9a-fA-F]{32}$",
                "description": "Deduplicate an identical spawn. For an unknown placed spawn result, read the receipt with phux_terminal_operation rather than resolving the selector again.",
            },
            "socket": string_schema(),
        }),
        &[],
    )
}

fn signal_schema() -> Value {
    schema(
        "phux_signal",
        "Send a process-group signal to exactly one target. terminate/kill/interrupt require confirm=true.",
        json!({
            "target": string_schema(),
            "signal": { "type": "string", "enum": crate::tools::signals::signal_names() },
            "confirm": { "type": "boolean", "description": "Required true for interrupt, terminate, and kill." },
            "idempotency_key": {
                "type": "string",
                "minLength": 32,
                "maxLength": 32,
                "pattern": "^[0-9a-fA-F]{32}$",
                "description": "Make the signal safe to retry: a repeat with the same key answers the first signal's result and delivers nothing. Refused with unsupported_server when the server does not advertise keyed_signal.",
            },
            "socket": string_schema(),
        }),
        &["target", "signal"],
    )
}

fn tag_schema() -> Value {
    schema(
        "phux_tag",
        "List, add, or remove pane tags through the canonical phux tag command.",
        json!({
            "action": { "type": "string", "enum": ["ls", "add", "rm"] },
            "target": string_schema(),
            "tags": { "type": "array", "maxItems": 64, "items": string_schema() },
            "socket": string_schema(),
        }),
        &["action", "target"],
    )
}

fn rename_schema() -> Value {
    schema(
        "phux_rename",
        "Rename an existing session.",
        json!({ "session": string_schema(), "new_name": string_schema(), "socket": string_schema() }),
        &["session", "new_name"],
    )
}

/// `split` for a pane created beside `target`: the divider, as `direction`
/// in [`spatial_schema`] and `--split` on the CLI.
fn placement_split_schema() -> Value {
    json!({
        "type": "string",
        "enum": ["horizontal", "vertical"],
        "description": "Where the new pane goes beside `target`: `horizontal` (default) stacks \
                        it below, `vertical` places it to the right.",
    })
}

fn spatial_schema(name: &str, description: &str, roles: &[&str], geometry: bool) -> Value {
    let mut properties = Map::new();
    for role in roles {
        properties.insert((*role).to_owned(), string_schema());
    }
    if geometry {
        properties.insert(
            "direction".to_owned(),
            json!({
                "type": "string",
                "enum": ["horizontal", "vertical"],
                "description": "The divider: `horizontal` stacks the panes, `vertical` places them \
                                side by side, as phux_spawn's `split`.",
            }),
        );
        properties.insert(
            "ratio".to_owned(),
            json!({ "type": "number", "exclusiveMinimum": 0, "exclusiveMaximum": 1 }),
        );
    }
    properties.insert("socket".to_owned(), string_schema());
    schema(name, description, Value::Object(properties), roles)
}

fn insert_schema() -> Value {
    spatial_schema(
        "phux_insert_pane",
        "Insert an already-created local pane beside an exact same-session target; never spawns.",
        &["target", "new_pane"],
        true,
    )
}

fn move_schema() -> Value {
    spatial_schema(
        "phux_move_pane",
        "Move one exact local pane beside another, including across sessions.",
        &["source", "target"],
        true,
    )
}

fn swap_schema() -> Value {
    spatial_schema(
        "phux_swap_pane",
        "Swap two exact local pane leaves in the same session without changing focus.",
        &["first", "second"],
        false,
    )
}

fn archive_schema() -> Value {
    crate::cli_inputs::schema(
        "phux_archive",
        "Export the running server's sessions as an archive document, or import an archive file: \
         its missing sessions are recreated empty and persistent, and nothing is started.",
        &["action", "archive", "socket"],
        // The CLI also reads `-` as stdin, which this tool refuses.
        &json!({ "action": { "required": true }, "archive": { "description": null } }),
    )
}

fn project_inspect_schema() -> Value {
    crate::cli_inputs::schema(
        "phux_project_inspect",
        "Map a git repository and its checked-out worktrees. Local only: never contacts a \
         server, never creates or deletes a worktree.",
        &["path"],
        &Value::Null,
    )
}

async fn launch(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &launch_schema())?;
    // `phux launch` is two verbs behind one tool: enumerate the configured
    // integrations, or start exactly one.
    let list = args["list"] == true;
    if list == args.get("integration").is_some() {
        return Err(ToolError::new(
            "provide exactly one of `integration` or `list: true`",
        ));
    }
    if args.get("target").is_none() && (args.get("split").is_some() || args.get("ratio").is_some())
    {
        return Err(ToolError::new("`split` and `ratio` require `target`"));
    }
    // Enumeration takes no argument that only makes sense while launching.
    if list {
        reject_present(
            args,
            &["target", "split", "ratio", "cwd", "extra", "socket"],
        )?;
    }
    adapter
        .run_json(argv("phux_launch", args), DEFAULT_CALL_TIMEOUT)
        .await
}

async fn archive(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &archive_schema())?;
    if args["action"] == "export" {
        reject_present(args, &["archive"])?;
    } else if args.get("archive").is_none() {
        return Err(ToolError::new("missing required string `archive`"));
    } else if args["archive"] == "-" {
        return Err(ToolError::new(
            "stdin archive input is unavailable over MCP; provide a bounded path",
        ));
    }
    adapter
        .run_json(argv("phux_archive", args), DEFAULT_CALL_TIMEOUT)
        .await
}

async fn project_inspect(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &project_inspect_schema())?;
    adapter
        .run_json(argv("phux_project_inspect", args), DEFAULT_CALL_TIMEOUT)
        .await
}

pub(crate) fn optional_bool(args: &Value, key: &str) -> Result<Option<bool>, ToolError> {
    args.get(key)
        .map(|value| {
            value
                .as_bool()
                .ok_or_else(|| ToolError::new(format!("`{key}` must be a boolean")))
        })
        .transpose()
}

fn reject_present(args: &Value, keys: &[&str]) -> Result<(), ToolError> {
    keys.iter()
        .find(|key| args.get(**key).is_some())
        .map_or(Ok(()), |key| {
            Err(ToolError::new(format!(
                "`{key}` is not valid for this action"
            )))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli_adapter::fake;
    use crate::tools::call_with_adapter;

    #[tokio::test]
    async fn dispatch_validation_blocks_malformed_residue_calls_before_execution() {
        let adapter = CliAdapter::new("must-not-execute");
        for (name, args) in [
            ("phux_launch", json!({})),
            (
                "phux_launch",
                json!({ "integration": "codex", "list": true }),
            ),
            (
                "phux_launch",
                json!({ "integration": "codex", "split": "vertical" }),
            ),
            ("phux_archive", json!({ "action": "delete" })),
            (
                "phux_archive",
                json!({ "action": "import", "archive": "-" }),
            ),
            ("phux_archive", json!({ "action": "import" })),
            ("phux_project_inspect", json!({ "socket": "/sock" })),
        ] {
            assert!(
                call_with_adapter(name, &args, &adapter).await.is_err(),
                "{name} accepted {args}"
            );
        }
    }

    /// The residue tools execute the exact canonical argv.
    #[tokio::test]
    async fn residue_handlers_execute_the_exact_canonical_argv() {
        let (_temp, adapter, log) = fake::cli("printf '{}\\n'\n");

        fake::assert_argv(
            &adapter,
            &log,
            "phux_launch",
            json!({
                "integration": "codex", "target": "@1", "split": "vertical",
                "ratio": 0.25, "cwd": "/work", "socket": "/sock",
                "extra": ["--model", "x"]
            }),
            &[
                "launch", "--cwd", "/work", "--ratio", "0.25", "--split", "vertical", "--target",
                "@1", "--json", "--socket", "/sock", "--", "codex", "--model", "x",
            ],
        )
        .await;
        fake::assert_argv(
            &adapter,
            &log,
            "phux_project_inspect",
            json!({ "path": "/repo" }),
            &["project", "inspect", "--json", "--", "/repo"],
        )
        .await;
        fake::assert_argv(
            &adapter,
            &log,
            "phux_archive",
            json!({ "action": "import", "archive": "/a.json", "socket": "/sock" }),
            &["archive", "import", "--socket", "/sock", "--", "/a.json"],
        )
        .await;
    }
}
