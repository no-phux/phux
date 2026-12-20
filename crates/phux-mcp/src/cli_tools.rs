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

use phux_client::pane_requests::{
    InsertPaneRequest, MovePaneRequest, RenameRequest, SignalRequest, SpawnRequest,
    SwapPaneRequest, TagRequest,
};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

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

/// A tool's `tools/list` entry, its `inputSchema` generated from the
/// request struct `T` the handler deserializes, so the two cannot drift.
pub(crate) fn typed_schema<T: JsonSchema>(name: &str, description: &str) -> Value {
    let mut root = SchemaSettings::draft2020_12()
        .with(|settings| settings.inline_subschemas = true)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    let required: Vec<String> = serde_json::from_value(root["required"].take()).unwrap_or_default();
    let required: Vec<&str> = required.iter().map(String::as_str).collect();
    let mut properties = root["properties"].take();
    properties
        .as_object_mut()
        .into_iter()
        .flat_map(|properties| properties.values_mut())
        .for_each(|property| {
            plain(property);
            crate::cli_inputs::bound(property);
        });
    crate::contracts::drop_numeric_formats(&mut properties);
    schema(name, description, properties, &required)
}

/// One generated property as the catalog spells it: an `Option` without
/// its `null` (absent is how a caller omits it; `null` stays refused), a
/// unit enum as a string `enum`, no `default`, and one-line descriptions.
fn plain(property: &mut Value) {
    let Some(object) = property.as_object_mut() else {
        return;
    };
    object.remove("default");
    // A doc comment's line breaks are source wrapping, not text.
    if let Some(Value::String(text)) = object.get_mut("description") {
        *text = text.replace('\n', " ");
    }
    if let Some(Value::Array(types)) = object.get("type")
        && let [kind, null] = types.as_slice()
        && null == "null"
    {
        object.insert("type".to_owned(), kind.clone());
    }
    // `Option<Enum>` is `anyOf: [Enum, null]`.
    if let Some(Value::Array(mut variants)) = object.remove("anyOf")
        && let Some(Value::Object(inner)) = variants.first_mut().map(Value::take)
    {
        for (key, value) in inner {
            object.entry(key).or_insert(value);
        }
    }
    // A unit enum with documented variants is `oneOf` its `const`s.
    if let Some(Value::Array(variants)) = object.remove("oneOf") {
        let names: Vec<Value> = variants
            .into_iter()
            .map(|variant| variant["const"].clone())
            .collect();
        object.insert("type".to_owned(), json!("string"));
        object.insert("enum".to_owned(), Value::Array(names));
    }
}

/// `args` as the request `T`, after [`strict`] refused anything `T`'s
/// schema does not admit with a message naming the argument.
///
/// # Errors
///
/// An unknown or missing argument, or a value outside its schema.
pub(crate) fn typed_args<T: JsonSchema + DeserializeOwned>(args: &Value) -> Result<T, ToolError> {
    strict(args, &typed_schema::<T>("", ""))?;
    T::deserialize(args).map_err(|err| ToolError::new(format!("invalid arguments: {err}")))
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
    typed_schema::<SpawnRequest>(
        "phux_spawn",
        "Spawn a pane without attaching; target/split/ratio atomically creates it beside a split leaf in the shared arrangement.",
    )
}

fn signal_schema() -> Value {
    typed_schema::<SignalRequest>(
        "phux_signal",
        "Send a process-group signal to exactly one target. terminate/kill/interrupt require confirm=true.",
    )
}

fn tag_schema() -> Value {
    typed_schema::<TagRequest>(
        "phux_tag",
        "List, add, or remove pane tags through the canonical phux tag command.",
    )
}

fn rename_schema() -> Value {
    typed_schema::<RenameRequest>("phux_rename", "Rename an existing session.")
}

fn insert_schema() -> Value {
    typed_schema::<InsertPaneRequest>(
        "phux_insert_pane",
        "Insert an already-created local pane beside an exact same-session target; never spawns.",
    )
}

fn move_schema() -> Value {
    typed_schema::<MovePaneRequest>(
        "phux_move_pane",
        "Move one exact local pane beside another, including across sessions.",
    )
}

fn swap_schema() -> Value {
    typed_schema::<SwapPaneRequest>(
        "phux_swap_pane",
        "Swap two exact local pane leaves in the same session without changing focus.",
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
