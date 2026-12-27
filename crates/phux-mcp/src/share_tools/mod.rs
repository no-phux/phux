//! Share tools: `phux_share_ls`, `phux_share_read`, `phux_share_write`,
//! `phux_share_edit`, `phux_share_grep`, `phux_share_changes`, and
//! `phux_share_rm`.
//!
//! Each call goes through [`phux_client::share::share`], the client `phux
//! share` uses, so a later remote transport does not change this slice.
//! A sandboxed agent is started with `PHUX_SHARE_KEY` set. That process
//! serves these tools (and the adapter ledger) only. It is not the owner
//! MCP server: a share key never receives kill, input, or the owner socket's
//! other tools (confused deputy). The variable only limits the tool list.
//! Until S07 it does not scope access: share calls still send `Command::Share`
//! on the owner Unix socket, with no credential check. An empty, blank, or
//! non-UTF-8 value refuses to start instead of falling open to that catalog.
//!
//! The server checks `base_rev` at publication for writes and edits.
//! The change feed stays unavailable to share keys until grants are enforced.

mod client;
pub(crate) mod document;
mod mutate;
mod read;
mod schema;

use phux_client::blocks::Runs;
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
/// Any present `PHUX_SHARE_KEY`, including an empty or non-UTF-8 one, selects
/// share-only mode. It is not a credential. S07 is what authenticates the
/// client. A value that cannot be used refuses startup in [`validate_share_key`]
/// so this process never falls open to the owner catalog.
pub(crate) fn share_key_set() -> bool {
    std::env::var_os("PHUX_SHARE_KEY").is_some()
}

/// Refuse to start when `PHUX_SHARE_KEY` is set but unusable.
///
/// An empty, blank, or non-UTF-8 value must not continue. Continuing would
/// either serve the owner catalog or pretend a key that is not text is a grant.
///
/// # Errors
///
/// A message for stderr when the variable exists and is not usable text.
pub(crate) fn validate_share_key() -> Result<(), String> {
    let Some(value) = std::env::var_os("PHUX_SHARE_KEY") else {
        return Ok(());
    };
    let Some(text) = value.to_str() else {
        return Err(
            "PHUX_SHARE_KEY is not UTF-8; refusing to start rather than serving the owner catalog"
                .to_owned(),
        );
    };
    if text.trim().is_empty() {
        return Err(
            "PHUX_SHARE_KEY is empty; refusing to start rather than serving the owner catalog"
                .to_owned(),
        );
    }
    Ok(())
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

/// Whether `name` is a share tool, and the server that `args` name a 2.0 one.
pub(crate) fn is_verb(name: &str, args: &Value) -> bool {
    name.starts_with("phux_share_") && Runs::at(&crate::tools::socket_or_default(args)) == Runs::Two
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
        "phux_share_grep" => read::grep(args).await,
        "phux_share_changes" => read::changes(args).await,
        "phux_share_rm" => mutate::rm(args).await,
        other => Err(ToolError::new(format!("unknown share tool: {other}"))),
    }
}
