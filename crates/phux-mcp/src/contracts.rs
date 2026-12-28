//! MCP-specific contracts layered over the canonical CLI documents.
use crate::tools::ToolError;
use serde_json::{Map, Value, json};

/// Object-valued structured content and its equivalent JSON text fallback,
/// with tool failures marked by `isError`.
pub(crate) fn tool_content(value: &Value, is_error: bool) -> Value {
    let mut document = if value.is_object() {
        value.clone()
    } else {
        json!({ "result": value })
    };
    // An image travels as its own content block, never inside the JSON.
    let image = document
        .as_object_mut()
        .and_then(|object| object.remove(crate::document_tools::IMAGE_CONTENT_KEY));
    let text = serde_json::to_string_pretty(&document)
        .unwrap_or_else(|err| format!("<failed to serialize result: {err}>"));
    let mut content = vec![json!({ "type": "text", "text": text })];
    content.extend(image);
    json!({
        "content": content,
        "structuredContent": document,
        "isError": is_error,
    })
}

pub(crate) fn operation_status_schema() -> Value {
    crate::cli_tools::schema(
        "phux_operation_status",
        "Observe an adapter_receipt_id via its legacy idempotency_key argument: pending, completed with result, or failed with a structured error. This adapter-local identity is not a durable mail or input operation identity. Pending operations may need phux_approvals and a separate authorized phux_approve caller. No waiting or execution. The ledger does not survive adapter restart.",
        json!({ "idempotency_key": key_schema() }),
        &["idempotency_key"],
    )
}

fn key_schema() -> Value {
    json!({ "type": "string", "minLength": 32, "maxLength": 32, "pattern": "^[0-9a-fA-F]{32}$", "description": "Nonzero 32-hex-digit retry key. Same tool and arguments replay one invocation during this adapter's lifetime (128 keys, no eviction). Not durable across reconnect/restart. phux_new/spawn/kill/signal additionally forward server-backed keys. Reconcile state before retrying after a disconnect." })
}

pub(crate) fn enhance(catalog: &mut Value) {
    let Some(entries) = catalog.as_array_mut() else {
        return;
    };
    let mut outputs = output_schemas();
    for entry in entries {
        let name = entry["name"].as_str().unwrap_or_default().to_owned();
        let takes_key = crate::operations::supports_mutation(&name);
        if takes_key {
            offer_background(&mut entry["inputSchema"]);
        }
        if let Some(output) = outputs.remove(&name) {
            entry["outputSchema"] = if takes_key {
                or_receipt(output)
            } else {
                output
            };
        }
        if name != "phux_agent_questions" {
            add_resource_id(&mut entry["inputSchema"]);
        }
        drop_numeric_formats(entry);
    }
}

/// The retry key and `background` of a tool that changes something.
fn offer_background(input: &mut Value) {
    let properties = &mut input["properties"];
    if properties.get("idempotency_key").is_none() {
        properties["idempotency_key"] = key_schema();
    }
    properties["background"] = json!({ "type": "boolean", "description": "Return an operation receipt immediately instead of waiting (including server approval holds). Requires idempotency_key. Observe with phux_operation_status; cancellation only ends observation. Adapter exit loses the ledger and cancels unfinished work; effects may already have happened." });
    input["if"] =
        json!({ "properties": { "background": { "const": true } }, "required": ["background"] });
    input["then"] = json!({ "required": ["idempotency_key"] });
}

/// `output`, or the receipt of an operation in the background.
fn or_receipt(mut output: Value) -> Value {
    let definitions = output
        .as_object_mut()
        .and_then(|object| object.remove("$defs"));
    let mut either = json!({ "type": "object", "anyOf": [output, operation_output()] });
    if let Some(definitions) = definitions {
        either["$defs"] = definitions;
    }
    either
}

/// Drop the `format` words a Rust schema generator writes for integer widths
/// (`uint32`, `int64`, `double`): JSON Schema does not define them, and MCP
/// clients that validate with Ajv print a warning per word, which `OpenCode`
/// 1.x paints over its own screen.
pub(crate) fn drop_numeric_formats(schema: &mut Value) {
    match schema {
        Value::Object(object) => {
            if object
                .get("format")
                .and_then(Value::as_str)
                .is_some_and(|word| {
                    matches!(word, "double" | "float")
                        || word
                            .trim_start_matches('u')
                            .strip_prefix("int")
                            .is_some_and(|bits| bits.bytes().all(|b| b.is_ascii_digit()))
                })
            {
                object.remove("format");
            }
            object.values_mut().for_each(drop_numeric_formats);
        }
        Value::Array(items) => items.iter_mut().for_each(drop_numeric_formats),
        _ => {}
    }
}

/// What tools answer, by tool name: of each tool that asks no server, and of
/// those whose documents the integration runtime's types are made from
/// (`tools/src/integrations/wire-types.ts`), which `tools/list` leaves out.
pub(crate) fn output_schemas() -> Map<String, Value> {
    let local = [
        ("phux_mail_send", typed::<phux_work::MailSendDocument>()),
        ("phux_mail_read", typed::<phux_work::MailReadDocument>()),
        ("phux_mail_ack", typed::<phux_work::MailAckDocument>()),
        ("phux_claim_take", typed::<phux_work::ClaimTakeDocument>()),
        ("phux_claim_renew", typed::<phux_work::ClaimRenewDocument>()),
        (
            "phux_claim_release",
            typed::<phux_work::ClaimReleaseDocument>(),
        ),
        ("phux_claim_list", typed::<phux_work::ClaimListDocument>()),
        (
            "phux_plugin_action",
            typed::<phux_plugin::PluginActionOutput>(),
        ),
        (
            "phux_plugin_profile",
            typed::<crate::plugin_tools::ProfileDocument>(),
        ),
        ("phux_operation_status", operation_output()),
    ];
    // `result_document` adds the ID to every reply that names one resource.
    let of_one_resource = resource_documents().into_iter().map(|(name, mut schema)| {
        schema["properties"]["resource_id"] = json!({ "type": "string", "description": "Exact reusable resource ID, when this result identifies one resource." });
        (name, schema)
    });
    local
        .into_iter()
        .chain(runtime_documents())
        .chain(of_one_resource)
        .map(|(name, schema)| (name.to_owned(), schema))
        .collect()
}

/// The documents the integration runtime reads that name no one resource.
fn runtime_documents() -> [(&'static str, Value); 9] {
    use phux_client::{run, session_list, snapshot, spatial, tree::replies as tree};
    [
        ("phux_ls", typed::<session_list::SessionListJson>()),
        ("phux_snapshot", typed::<snapshot::ScreenState>()),
        ("phux_run", typed::<run::RunDocument<'static>>()),
        ("phux_tree_snapshot", typed::<tree::TreeSnapshotDocument>()),
        ("phux_tree_wait", typed::<tree::TreeWaitDocument>()),
        (
            "phux_surface_snapshot",
            typed::<tree::SurfaceSnapshotDocument>(),
        ),
        ("phux_insert_pane", typed::<spatial::InsertPaneDocument>()),
        ("phux_move_pane", typed::<spatial::MovePaneDocument>()),
        ("phux_swap_pane", typed::<spatial::SwapPaneDocument>()),
    ]
}

/// The documents the integration runtime reads that name one resource.
fn resource_documents() -> [(&'static str, Value); 8] {
    use phux_client::{agent::document as agent, ask, resource::document as resource};
    use phux_client::{session, spawn};
    [
        ("phux_new", typed::<session::NewSessionDocument<'static>>()),
        ("phux_ask", typed::<ask::AskedDocument<'static>>()),
        ("phux_launch", typed::<LaunchOutput>()),
        ("phux_spawn", typed::<spawn::SpawnedDocument<'static>>()),
        (
            "phux_agent_session_open",
            typed::<agent::AgentSessionOpenDocument>(),
        ),
        (
            "phux_agent_session_close",
            typed::<agent::AgentSessionCloseDocument>(),
        ),
        ("phux_agent_emit", typed::<agent::AgentEmitDocument>()),
        (
            "phux_resource_wait",
            typed::<resource::ResourceWaitDocument<'static>>(),
        ),
    ]
}

/// `phux_launch`: the pane `launch` started, or the integrations `list`
/// prints.
// Only its schema is used; the tool returns the CLI's output.
#[derive(schemars::JsonSchema)]
#[serde(untagged)]
#[expect(dead_code, reason = "a schema, never built")]
enum LaunchOutput {
    Launched(phux_client::launch::LaunchedDocument<'static>),
    List(phux_client::launch::LaunchListDocument),
}

/// The schema of a document a tool returns by serializing `T`, so the
/// published contract and the output cannot drift apart.
fn typed<T: schemars::JsonSchema>() -> Value {
    schemars::generate::SchemaSettings::default()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

fn add_resource_id(input: &mut Value) {
    let Some(target) = input["properties"].get_mut("target") else {
        return;
    };
    target["description"] = json!(
        "For resource_show, a full ^KEY inspects the durable record/current activation without a live engine (schema 2). Otherwise prefer a direct resource ID returned by inventory (@N or host/@N), or use resource_id. Selector strings remain supported for compatibility; names, tags, and focus can resolve differently over time."
    );
    input["properties"]["resource_id"] = json!({ "type": "string", "minLength": 2, "maxLength": 4096, "description": "Exact resource ID (@N or host/@N). Preferred over target selectors; mutually exclusive with target. IDs belong to one server incarnation." });
    input["properties"]["resource_id"]["pattern"] = json!("^(.+/)?@[0-9]+$");
    input["not"] = json!({ "required": ["target", "resource_id"] });
    let Some(required) = input.get_mut("required").and_then(Value::as_array_mut) else {
        return;
    };
    if required.iter().any(|key| key == "target") {
        required.retain(|key| key != "target");
        input["anyOf"] = json!([{ "required": ["target"] }, { "required": ["resource_id"] }]);
    }
}

pub(crate) fn normalize_target(mut args: Value) -> Result<Value, ToolError> {
    let object = args
        .as_object_mut()
        .ok_or_else(|| ToolError::new("tool arguments must be an object"))?;
    let Some(value) = object.remove("resource_id") else {
        return Ok(args);
    };
    if object.contains_key("target") {
        return Err(ToolError::new("`resource_id` conflicts with `target`"));
    }
    let raw = value
        .as_str()
        .filter(|raw| raw.len() <= 4096)
        .ok_or_else(|| ToolError::new("`resource_id` must be an exact resource ID"))?;
    if crate::tools::parse_selector(raw)?.explicit_id().is_none() {
        return Err(ToolError::new(
            "`resource_id` must be @N or host/@N, not a selector",
        ));
    }
    object.insert("target".to_owned(), value);
    Ok(args)
}

/// Preserve the CLI document while exposing a directly reusable resource ID.
pub(crate) fn result_document(mut value: Value) -> Value {
    let Some(object) = value.as_object_mut() else {
        return json!({ "result": value });
    };
    let direct = ["resource", "terminal", "pane", "terminal_id"]
        .iter()
        .filter_map(|key| object.get(*key).and_then(Value::as_str))
        .find(|raw| {
            phux_client::selector::parse(raw)
                .ok()
                .and_then(|selector| selector.explicit_id())
                .is_some()
        })
        .map(str::to_owned);
    let resource_id = direct.or_else(|| {
        let id = object
            .get("terminal_id")?
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())?;
        let id = object.get("satellite").and_then(Value::as_str).map_or_else(
            || phux_protocol::ids::ResourceId::local(id),
            |host| phux_protocol::ids::ResourceId::satellite(host, id),
        );
        Some(phux_client::selector::format_terminal_id(&id))
    });
    if let Some(id) = resource_id {
        object.insert("resource_id".to_owned(), json!(id));
    }
    value
}

pub(crate) fn operation_output() -> Value {
    json!({ "type": "object", "required": ["schema_version", "operation_id", "state"], "properties": {
        "schema_version": { "type": "integer", "const": 1 },
        "operation_id": { "type": "string", "description": "Legacy alias of adapter_receipt_id, not a backend operation identity." },
        "adapter_receipt_id": { "type": "string" },
        "scope": { "type": "object", "required": ["kind"], "properties": { "kind": { "type": "string", "const": "mcp_adapter" }, "id": { "type": "string" } } },
        "state": { "type": "string", "enum": ["pending", "completed", "failed"] },
        "result": {}, "error": { "type": "object" },
        "status_tool": { "type": "string" }, "approval_check": { "type": "object" },
        "request": { "type": "object", "required": ["tool"], "properties": { "tool": { "type": "string" } }, "additionalProperties": false }
    } })
}
