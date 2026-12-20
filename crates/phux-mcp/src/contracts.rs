//! MCP-specific contracts layered over the canonical CLI documents.
use crate::tools::ToolError;
use phux_client::agent::document as agent;
use phux_client::app;
use phux_client::tree::replies as tree;
use serde_json::{Map, Value, json};

mod workspace_outputs;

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

#[allow(
    clippy::expect_used,
    reason = "the compiled schema file is validated in contract tests"
)]
pub(crate) fn enhance(catalog: &mut Value) {
    let Some(entries) = catalog.as_array_mut() else {
        return;
    };
    let outputs = output_schemas();
    for entry in entries {
        let name = entry["name"].as_str().unwrap_or_default().to_owned();
        let mut output = outputs[&name].clone();
        let definitions = output
            .as_object_mut()
            .and_then(|object| object.remove("$defs"));
        if crate::operations::supports_mutation(&name) {
            let properties = &mut entry["inputSchema"]["properties"];
            if properties.get("idempotency_key").is_none() {
                properties["idempotency_key"] = key_schema();
            }
            entry["inputSchema"]["if"] = json!({ "properties": { "background": { "const": true } }, "required": ["background"] });
            entry["inputSchema"]["then"] = json!({ "required": ["idempotency_key"] });
            entry["inputSchema"]["properties"]["background"] = json!({ "type": "boolean", "description": "Return an operation receipt immediately instead of waiting (including server approval holds). Requires idempotency_key. Observe with phux_operation_status; cancellation only ends observation. Adapter exit loses the ledger and cancels unfinished work; effects may already have happened." });
            output = json!({ "type": "object", "anyOf": [output, operation_output()] });
        }
        if let Some(definitions) = definitions {
            output["$defs"] = definitions;
        }
        entry["outputSchema"] = output;
        if name != "phux_agent_questions" {
            add_resource_id(&mut entry["inputSchema"]);
        }
        drop_numeric_formats(entry);
    }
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

/// Every tool's output schema, by tool name: typed documents' own schemas,
/// and hand-kept files for the families not yet typed.
#[allow(
    clippy::expect_used,
    reason = "the compiled schema files are validated in contract tests"
)]
pub(crate) fn output_schemas() -> Value {
    let mut fragments: Map<String, Value> =
        serde_json::from_str(include_str!("output_fragments.json"))
            .expect("compiled output schema fragments");
    for fragment in fragments.values_mut() {
        expand_output_fragments(fragment, None);
    }
    let mut schemas: Map<String, Value> =
        serde_json::from_str(include_str!("outputs.json")).expect("compiled output schemas");
    for schema in schemas.values_mut() {
        expand_output_fragments(schema, Some(&fragments));
    }
    for (name, schema) in [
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
    ] {
        schemas.insert(name.into(), schema);
    }
    for (name, mut schema) in [
        ("phux_agent_list", typed::<agent::AgentsDocument<'static>>()),
        ("phux_agent_show", typed::<agent::AgentsDocument<'static>>()),
        (
            "phux_agent_explain",
            typed::<agent::AgentsDocument<'static>>(),
        ),
        (
            "phux_agent_set",
            typed::<agent::AgentSetDocument<'static>>(),
        ),
        ("phux_agent_clear", typed::<agent::AgentClearDocument>()),
        ("phux_agent_wait", typed::<agent::AgentWaitDocument>()),
        (
            "phux_agent_send_keys",
            typed::<agent::AgentSendKeysDocument>(),
        ),
        ("phux_agent_prompt", typed::<agent::AgentPromptDocument>()),
        ("phux_agent_answer", typed::<agent::AgentAnswerDocument>()),
        ("phux_agent_start", typed::<agent::AgentStartDocument>()),
        (
            "phux_agent_session_open",
            typed::<agent::AgentSessionOpenDocument>(),
        ),
        (
            "phux_agent_session_close",
            typed::<agent::AgentSessionCloseDocument>(),
        ),
        ("phux_agent_emit", typed::<agent::AgentEmitDocument>()),
        ("phux_agent_log", typed::<agent::AgentLogDocument>()),
    ] {
        // `result_document` adds it to every reply naming one resource.
        schema["properties"]["resource_id"] = fragments["resource_id"].clone();
        schemas.insert(name.into(), schema);
    }
    document_schemas(&mut schemas, &fragments["resource_id"]);
    host_schemas(&mut schemas, &fragments["resource_id"]);
    workspace_outputs::workspace_schemas(&mut schemas, &fragments["resource_id"]);
    workspace_outputs::pane_schemas(&mut schemas, &fragments["resource_id"]);
    for name in ["phux_terminal_operation", "phux_terminal_create"] {
        let schema = phux_protocol::api::terminal_created_schema();
        schemas.insert(name.into(), schema);
    }
    schemas.insert(
        "phux_execution_result".into(),
        phux_protocol::api::execution_result_schema(),
    );
    schemas.insert("phux_git".into(), crate::git_tool::output_schema());
    schemas.insert(
        "phux_api_describe".into(),
        crate::terminal_tools::description_schema(),
    );
    schemas.insert(
        "phux_agent_questions".into(),
        phux_protocol::native_agent::questions::current_questions_schema(),
    );
    schemas.insert("phux_operation_status".into(), operation_output());
    let mut durable = phux_protocol::api::resource_observed_schema();
    let definitions = durable
        .as_object_mut()
        .and_then(|object| object.remove("$defs"));
    let live = schemas.remove("phux_resource_show").unwrap_or_default();
    let mut show = json!({"type":"object", "anyOf":[live, durable]});
    if let Some(definitions) = definitions {
        show["$defs"] = definitions;
    }
    schemas.insert("phux_resource_show".into(), show);
    Value::Object(schemas)
}

/// The document and app tools' schemas: their typed documents', and
/// `phux_kill`'s for `phux_app_close`, which kills the app's pane.
fn document_schemas(schemas: &mut Map<String, Value>, resource_id: &Value) {
    for (name, schema) in [
        (
            "phux_documents",
            typed::<app::DocumentListDocument<'static>>(),
        ),
        ("phux_tree_snapshot", typed::<tree::TreeSnapshotDocument>()),
        ("phux_tree_wait", typed::<tree::TreeWaitDocument>()),
        (
            "phux_surface_snapshot",
            typed::<tree::SurfaceSnapshotDocument>(),
        ),
        (
            "phux_click_element",
            typed::<tree::ElementClickedDocument>(),
        ),
        ("phux_app_open", typed::<app::AppOpenDocument>()),
    ] {
        schemas.insert(name.into(), schema);
    }
    for name in ["navigate", "click", "type", "key", "scroll"] {
        let schema = typed::<tree::DocumentSentDocument>();
        schemas.insert(format!("phux_document_{name}"), schema);
    }
    // `result_document` adds it: the reply names the pane's `terminal_id`.
    schemas["phux_app_open"]["properties"]["resource_id"] = resource_id.clone();
    let kill = schemas["phux_kill"].clone();
    schemas.insert("phux_app_close".into(), kill);
}

/// The host tools' schemas: diagnostics, resources, approvals and perf.
fn host_schemas(schemas: &mut Map<String, Value>, resource_id: &Value) {
    use phux_client::resource::document as resource;
    for (name, schema) in [
        (
            "phux_status",
            typed::<phux_client::diagnostics::StatusDocument<'static>>(),
        ),
        (
            "phux_doctor",
            typed::<phux_client::diagnostics::DoctorDocument<'static>>(),
        ),
        // The record as read, so as it deserializes: an older server's
        // omits `ssh_client`.
        (
            "phux_whoami",
            schemars::schema_for!(phux_protocol::wire::frame::WhoamiRecord).to_value(),
        ),
        (
            "phux_approvals",
            typed::<phux_client::approvals::ApprovalsDocument<'static>>(),
        ),
        (
            "phux_approve",
            typed::<phux_client::approvals::ApprovalDecidedDocument>(),
        ),
        ("phux_perf", typed::<phux_perf::PerfReport>()),
        ("phux_perf_trace", typed::<phux_perf::trace::Written>()),
    ] {
        schemas.insert(name.into(), schema);
    }
    for (name, mut schema) in [
        (
            "phux_resource_show",
            typed::<resource::ResourceShowDocument<'static>>(),
        ),
        (
            "phux_resource_wait",
            typed::<resource::ResourceWaitDocument<'static>>(),
        ),
        (
            "phux_resource_methods",
            typed::<resource::ResourceMethodsDocument>(),
        ),
    ] {
        // `result_document` adds it: each names its `resource`.
        schema["properties"]["resource_id"] = resource_id.clone();
        schemas.insert(name.into(), schema);
    }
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

/// A `{"$reuse": "name"}` object stands for one literal fragment from
/// `output_fragments.json`. Replace it in place to preserve field order.
/// With no fragment table, require literal JSON Schema without further markers.
#[allow(
    clippy::expect_used,
    reason = "compiled output schemas and fragment names are covered by the catalog golden"
)]
fn expand_output_fragments(schema: &mut Value, fragments: Option<&Map<String, Value>>) {
    match schema {
        Value::Object(fields) => {
            if let Some(reference) = fields.get("$reuse") {
                assert_eq!(fields.len(), 1, "output schema marker must stand alone");
                let name = reference.as_str().expect("output schema fragment name");
                *schema = fragments
                    .expect("output schema fragments must not contain $reuse markers")
                    .get(name)
                    .expect("known output schema fragment")
                    .clone();
            } else {
                for field in fields.values_mut() {
                    expand_output_fragments(field, fragments);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                expand_output_fragments(item, fragments);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
#[test]
#[should_panic(expected = "output schema fragments must not contain $reuse markers")]
fn output_fragments_must_be_literal() {
    let mut fragment =
        json!({ "items": [{ "properties": { "id": { "$reuse": "resource_id" } } }] });
    expand_output_fragments(&mut fragment, None);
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
