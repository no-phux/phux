//! The `phux_resource_*` tools: one resource's record, the methods it
//! answers here, and a bounded, resumable wait on its exit. Each returns the
//! document `phux resource show|methods|wait --json` prints; a wait timeout
//! is a result, not a tool error.

use std::path::PathBuf;
use std::time::Duration;

use phux_client::deadline::Deadline;
use phux_client::resource::LookupError;
use phux_client::resource::cursor::Cursor;
use phux_client::state;
use phux_protocol::ids::ResourceId;
use serde_json::{Value, json};

use crate::cli_tools::{schema, string_schema};
use crate::tools::{
    ToolError, ToolSpec, parse_selector, required_str, resolve_one, socket_or_default,
    strict_object,
};

/// The resource tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::in_process("phux_execution_result", execution_schema, |args| {
        Box::pin(execution(args))
    }),
    ToolSpec::in_process("phux_resource_show", show_schema, |args| {
        Box::pin(show(args))
    }),
    ToolSpec::in_process("phux_resource_wait", wait_schema, |args| {
        Box::pin(wait(args))
    }),
    ToolSpec::in_process("phux_resource_methods", methods_schema, |args| {
        Box::pin(methods(args))
    }),
];

fn execution_schema() -> Value {
    let mut input = phux_protocol::api::execution_result_request_schema();
    input["properties"]["socket"] = string_schema();
    json!({
        "name": "phux_execution_result",
        "description": "Read or wait for one exact retained execution. Supply authority, resource key, activation and instance from its receipt. Never follows relaunches. A missing or superseded result is not proof that it never ran.",
        "inputSchema": input,
    })
}

async fn execution(args: &Value) -> Result<Value, ToolError> {
    use phux_client::resource::execution::{ExecutionError, result};
    let socket = crate::tools::socket_arg(args)?;
    let mut request = args.clone();
    if let Some(object) = request.as_object_mut() {
        object.remove("socket");
    }
    let request = serde_json::from_value(request)
        .map_err(|error| execution_error(&ExecutionError::InvalidJson(error)))?;
    result(&socket, &request)
        .await
        .map(|result| json!(result))
        .map_err(|error| execution_error(&error))
}

fn execution_error(error: &phux_client::resource::execution::ExecutionError) -> ToolError {
    ToolError::with_document(error.to_string(), json!(error.document()))
}

fn target_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": 4096,
        "description": "Resource selector. A direct id (`@N`, `host/@N`) is used as given, so a resource that already exited can still be named; any other selector resolves against the live inventory.",
    })
}

fn show_schema() -> Value {
    schema(
        "phux_resource_show",
        "Read one resource. A full ^KEY reads the durable current activation (schema 2), even after engine retirement or receipt eviction; removal or scope filtering means absence. Other selectors preserve live-engine inspection (schema 1): kind, parent, lifecycle, how a retained process exited, process facts (pid, foreground process group, cwd, prompt state), input-lease holder, tags, agent record, and OSC 7501 program status. Read-only; the document `phux resource show --json` prints.",
        json!({ "target": target_schema(), "socket": string_schema() }),
        &["target"],
    )
}

fn wait_schema() -> Value {
    schema(
        "phux_resource_wait",
        "Wait until a resource's process exits, race-free. Always bounded: `timeout_secs` is required (1..=3600). Returns `outcome` (exited, gone, or timed_out), the exit status or signal, whether the resource is still retained, and a `cursor`; pass the cursor back as `after` to resume without missing an exit. A timeout is a result, not a tool error. The document `phux resource wait --json` prints.",
        json!({
            "target": target_schema(),
            "timeout_secs": { "type": "integer", "minimum": 1, "maximum": crate::tools::MAX_TIMEOUT_SECS },
            "after": {
                "type": "string",
                "minLength": 3,
                "maxLength": 4096,
                "description": "The `cursor` a previous phux_resource_wait (or `phux watch`) returned.",
            },
            "socket": string_schema(),
        }),
        &["target", "timeout_secs"],
    )
}

fn methods_schema() -> Value {
    schema(
        "phux_resource_methods",
        "List the methods a resource answers on this server: each method's verb, whether it changes state, and whether it is available here, or why not (feature_unadvertised, wrong_kind, transport, unimplemented). Listing grants nothing. The document `phux resource methods --json` prints.",
        json!({ "target": target_schema(), "socket": string_schema() }),
        &["target"],
    )
}

async fn show(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, &["target", "socket"], &["target"])?;
    if let Some(key) = required_str(args, "target")?
        .strip_prefix('^')
        .and_then(phux_protocol::ids::ResourceKey::parse)
    {
        return phux_client::resource::show::show_key(&socket_or_default(args), key)
            .await
            .map(|details| serde_json::to_value(details).unwrap_or_default())
            .map_err(|error| ToolError::new(error.to_string()));
    }
    let (socket, id) = target(args).await?;
    phux_client::resource::show::show(&socket, &id)
        .await
        .map(|details| details.to_json())
        .map_err(|err| lookup_error(&err))
}

async fn methods(args: &Value) -> Result<Value, ToolError> {
    strict_object(args, &["target", "socket"], &["target"])?;
    let (socket, id) = target(args).await?;
    phux_client::resource::methods::methods(&socket, &id)
        .await
        .map(|report| report.to_json())
        .map_err(|err| lookup_error(&err))
}

async fn wait(args: &Value) -> Result<Value, ToolError> {
    strict_object(
        args,
        &["target", "timeout_secs", "after", "socket"],
        &["target", "timeout_secs"],
    )?;
    let secs = crate::tools::bounded_timeout_secs(args, None)?;
    let after = crate::tools::str_arg(args, "after")
        .map(str::parse::<Cursor>)
        .transpose()
        .map_err(|err| ToolError::new(err.to_string()))?;
    let deadline = Deadline::new(Some(Duration::from_secs(secs)));
    let (socket, id) = target(args).await?;
    phux_client::resource::wait::wait_for_exit(&socket, id, after.as_ref(), deadline)
        .await
        .map(|wait| wait.to_json())
        .map_err(|err| {
            ToolError::new(err.cursor.as_ref().map_or_else(
                || err.to_string(),
                |cursor| format!("{err} (resume with `after`: {cursor})"),
            ))
        })
}

/// The socket and the one resource `target` names. A direct id is taken as
/// given (no lookup), like the CLI, so an exited resource can be named.
pub(crate) async fn target(args: &Value) -> Result<(PathBuf, ResourceId), ToolError> {
    let socket = socket_or_default(args);
    let selector = parse_selector(required_str(args, "target")?)?;
    if let Some(id) = selector.explicit_id() {
        return Ok((socket, id));
    }
    let view = state::get_state(&socket).await?;
    let id = resolve_one(&socket, &selector, &view).await?;
    Ok((socket, id))
}

fn lookup_error(err: &LookupError) -> ToolError {
    match err {
        LookupError::NotFound { unreachable, .. } if !unreachable.is_empty() => {
            ToolError::new(format!(
                "{err}; this server's view of the fleet is incomplete ({}), so the \
                 resource may exist on an unreachable satellite",
                unreachable.join("; ")
            ))
        }
        _ => ToolError::new(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use phux_client::testkit::{ScriptSpec, ScriptedServer};
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::frame::ResourceLifecycle;
    use phux_protocol::wire::info::{ExitFacet, ResourceInfo, SessionSnapshot};
    use tokio::net::UnixListener;

    use super::*;

    fn retained() -> SessionSnapshot {
        SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
            .with_resources(vec![
                ResourceInfo::new(ResourceId::local(7), WindowId::new(1), 80, 24)
                    .with_lifecycle(ResourceLifecycle::Exited)
                    .with_exit(Some(ExitFacet::new(5, 10).with_exit_status(Some(42)))),
            ])
    }

    #[tokio::test]
    async fn the_wait_refuses_an_unbounded_or_malformed_call_before_any_connection() {
        for args in [
            json!({ "target": "@7" }),
            json!({ "target": "@7", "timeout_secs": 0 }),
            json!({ "target": "@7", "timeout_secs": 3601 }),
            json!({ "target": "@7", "timeout_secs": 5, "after": "nope" }),
            json!({ "target": "@7", "timeout_secs": 5, "extra": true }),
        ] {
            let socket = "/nonexistent/phux.sock";
            let mut args = args;
            args["socket"] = json!(socket);
            assert!(wait(&args).await.is_err(), "{args} must be refused");
        }
    }

    #[tokio::test]
    async fn the_wait_tool_returns_the_cli_document() {
        let dir = tempfile::tempdir().expect("temp dir");
        let socket = dir.path().join("mcp-wait.sock");
        let listener = UnixListener::bind(&socket).expect("bind");
        let spec = ScriptSpec::new().state(retained());
        let server = tokio::spawn(async move { ScriptedServer::accept(&listener, spec).await });
        let doc = crate::tools::call_registered(
            "phux_resource_wait",
            &json!({ "target": "@7", "timeout_secs": 20, "socket": socket.to_str().unwrap() }),
        )
        .await
        .expect("wait");
        server.await.expect("scripted server");
        assert_eq!(doc["schema_version"], 1);
        assert_eq!(doc["outcome"], "exited");
        assert_eq!(doc["exit"]["status"], 42);
        assert_eq!(doc["retained"], true);
        crate::contract_tests::validate_output("phux_resource_wait", &doc);
    }

    /// Every method entry, available or not, matches the published schema.
    #[test]
    fn a_methods_document_matches_its_published_schema() {
        use phux_client::resource::methods::{Negotiated, ResourceMethods, availability};
        use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet, ServerFeatureSet};
        use phux_protocol::ids::ResourceKind;
        let negotiated = Negotiated {
            features: ServerFeatureSet::new(),
            features_ext: ServerFeatureExtSet::new(),
            features_ext2: ServerFeatureExt2Set::new(),
            owner_uds: false,
        };
        let report = ResourceMethods {
            resource: ResourceId::local(7),
            kind: ResourceKind::Terminal,
            methods: availability(ResourceKind::Terminal, negotiated),
        };
        let doc = crate::contracts::result_document(report.to_json());
        crate::contract_tests::validate_output("phux_resource_methods", &doc);
    }
}
