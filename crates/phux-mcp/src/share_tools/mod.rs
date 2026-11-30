//! Share tools: `phux_share_ls`, `phux_share_read`, `phux_share_write`,
//! `phux_share_edit`, `phux_share_grep`, `phux_share_changes`, and
//! `phux_share_rm`.
//!
//! Each call goes through [`phux_client::share::share`], the client `phux
//! share` uses, so a later remote transport does not change this slice.
//! A sandboxed agent is started with `PHUX_SHARE_KEY` set. That process
//! serves these tools (and the adapter ledger) only. It is not the owner
//! MCP server: a share key never receives kill, input, or the owner socket's
//! other tools (confused deputy).
//!
//! Compare-and-swap edit, grep, and the change feed are not on this branch.
//! Those tools keep their final schemas and return `not_yet_available`.
//! A `base_rev` that does not match the file's current revision is a real
//! `stale_revision` from the read. A match does not write.

mod client;
mod mutate;
mod read;
mod schema;

use serde_json::Value;

use crate::tools::{ToolError, ToolFuture, ToolSpec, contract_error};

/// Share tools, in catalog order.
pub(crate) const SPECS: &[ToolSpec] = &[
    ToolSpec::by_name("phux_share_ls", schema::ls_schema, boxed_call),
    ToolSpec::by_name("phux_share_read", schema::read_schema, boxed_call),
    ToolSpec::by_name("phux_share_write", schema::write_schema, boxed_call),
    ToolSpec::by_name("phux_share_edit", schema::edit_schema, boxed_call),
    ToolSpec::by_name("phux_share_grep", schema::grep_schema, boxed_call),
    ToolSpec::by_name("phux_share_changes", schema::changes_schema, boxed_call),
    ToolSpec::by_name("phux_share_rm", schema::rm_schema, boxed_call),
];

/// Whether this process is the share deputy for a sandboxed agent.
///
/// The key is not sent on the wire. Its presence is what keeps the owner
/// tool catalog off this process. S07 authenticates the same client remotely.
pub(crate) fn share_key_set() -> bool {
    std::env::var("PHUX_SHARE_KEY").is_ok_and(|key| !key.trim().is_empty())
}

/// A share-key process may call share tools and the adapter ledger only.
pub(crate) fn admits(name: &str) -> bool {
    !share_key_set() || name.starts_with("phux_share_") || name == "phux_operation_status"
}

/// Drop owner tools from `catalog` when [`share_key_set`] is set.
pub(crate) fn served_tools(catalog: Value) -> Value {
    let Value::Array(tools) = catalog else {
        return catalog;
    };
    if !share_key_set() {
        return Value::Array(tools);
    }
    Value::Array(
        tools
            .into_iter()
            .filter(|tool| tool.get("name").and_then(Value::as_str).is_some_and(admits))
            .collect(),
    )
}

/// Refusal for an owner tool called with a share key.
pub(crate) fn owner_socket_refused(name: &str) -> ToolError {
    contract_error(
        "share_key_only",
        format!("a share key cannot call {name}; sandboxed agents do not get the owner MCP socket"),
        "call a phux_share_* tool, or run the owner MCP without PHUX_SHARE_KEY",
        1,
    )
}

fn boxed_call<'a>(name: &'static str, args: &'a Value) -> ToolFuture<'a> {
    Box::pin(call(name, args))
}

async fn call(name: &str, args: &Value) -> Result<Value, ToolError> {
    match name {
        "phux_share_ls" => read::ls(args).await,
        "phux_share_read" => read::read(args).await,
        "phux_share_write" => mutate::write(args).await,
        "phux_share_edit" => mutate::edit(args).await,
        "phux_share_grep" => mutate::grep(args).await,
        "phux_share_changes" => mutate::changes(args).await,
        "phux_share_rm" => mutate::rm(args).await,
        other => Err(ToolError::new(format!("unknown share tool: {other}"))),
    }
}
