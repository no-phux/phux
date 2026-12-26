//! A tool on a 2.0 server is its verb: `phux VERB --json`.
//!
//! This crate speaks 1.x. The verb speaks 2.0 already, so a tool whose handler
//! would talk to the server runs the program instead, with the words that
//! [`cli_inputs::argv`] makes from the CLI's own grammar. Here is only what
//! that grammar cannot tell: where a tool's argument is another thing than the
//! flag of its name. What the server does not do, the verb refuses.

use std::process::ExitStatus;
use std::time::Duration;

use phux_client::contract::codes;
use phux_client::tree::Document;
use phux_client::tree::replies::TreeWaitDocument;
use phux_config::socket::is_line_two;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, BufReader};

use crate::cli_adapter::{CliAdapter, read_stderr};
use crate::cli_inputs;
use crate::document_tools::{WAIT_DEFAULT_SECS, surface_json};
use crate::tool_table::{self, Exec, Row, Touches};
use crate::tools::document::WatchDocument;
use crate::tools::{ToolError, ToolSpec, contract_error, socket_arg, socket_or_default};

/// The verb ends by itself, or waits for as long as it is asked to. The child
/// dies with the call.
const UNTIL_CANCELLED: Duration = Duration::MAX;
/// How a verb exits when its `--timeout` is over: what it saw is the result.
const TIMED_OUT: i32 = 124;

/// Whether `args` lead to a 2.0 server.
pub(crate) fn serves(args: &Value) -> bool {
    is_line_two(&socket_or_default(args))
}

/// Whether `spec` runs its verb for `args`. One that needs no server runs here
/// on either line, and one that ran the CLI already goes on as it did.
pub(crate) fn takes(spec: &ToolSpec, args: &Value) -> bool {
    tool_table::row(spec.name)
        .is_some_and(|row| matches!(row.exec, Exec::InProcess) && asks_the_server(row))
        && serves(args)
}

const fn asks_the_server(row: &Row) -> bool {
    matches!(row.touches, Touches::Wire(_))
}

/// Take the `outputSchema` from the tools that ask the server when it is a 2.0
/// one: they are of the 1.x documents, and a client may refuse a result that is
/// not what they say.
pub(crate) fn without_outputs(mut catalog: Value) -> Value {
    if !serves(&Value::Null) {
        return catalog;
    }
    for tool in catalog.as_array_mut().into_iter().flatten() {
        let row = tool["name"].as_str().and_then(tool_table::row);
        if row.is_some_and(asks_the_server) {
            take(tool, "outputSchema");
        }
    }
    catalog
}

/// Run `spec`'s verb and give its document.
///
/// # Errors
///
/// What the tool's schema refuses, and what the verb does, in its words.
pub(crate) async fn call(
    spec: &ToolSpec,
    args: &Value,
    adapter: &CliAdapter,
) -> Result<Value, ToolError> {
    cli_inputs::strict(args, &(spec.schema)())?;
    socket_arg(args)?;
    if cli_inputs::verb(spec.name).is_empty() {
        return Err(not_yet(spec.name));
    }
    match spec.name {
        "phux_watch" => return watch(args, adapter).await,
        "phux_surface_snapshot" => return surface(args, adapter).await,
        "phux_tree_wait" => return tree_wait(args, adapter).await,
        _ => {}
    }
    let mut args = args.clone();
    let input = input(spec.name, &mut args);
    let words = words(spec.name, &args)?;
    let (status, stdout, stderr) = adapter.execute_raw(words, input, UNTIL_CANCELLED).await?;
    match serde_json::from_slice::<Value>(&stdout) {
        Ok(document) if is_result(status) => Ok(document),
        Ok(document) => Err(ToolError::with_document(document.to_string(), document)),
        Err(_) => Err(said(status, &stderr)),
    }
}

/// The text that a verb reads from its standard input, having no argument for
/// it.
fn input(name: &str, args: &mut Value) -> Option<String> {
    if name != "phux_share_write" {
        return None;
    }
    take(args, "text").as_str().map(str::to_owned)
}

/// The command line of the tool `name`.
fn words(name: &str, args: &Value) -> Result<Vec<String>, ToolError> {
    let mut args = args.clone();
    let mut is_denial = false;
    match name {
        // The number of the flag is one of seconds.
        "phux_wait" => {
            if let Some(idle) = args.get_mut("idle_ms") {
                *idle = json!(format!("{idle}ms"));
            }
        }
        "phux_git" => {
            let op = take(&mut args, "op");
            args["action"] = op;
            // The verb shows what is `unstaged` when it has no flag.
            if let Some(area @ ("staged" | "untracked")) = take(&mut args, "area").as_str() {
                args[area] = json!(true);
            }
        }
        "phux_app_open" => {
            if let url @ Value::String(_) = take(&mut args, "url") {
                args["browser"] = url;
            }
        }
        "phux_organize" => {
            let is_plan = take(&mut args, "apply") != true;
            args["dry_run"] = json!(is_plan);
        }
        "phux_approve" => {
            is_denial = take(&mut args, "decision") == "deny";
            if is_denial {
                take(&mut args, "confirm");
            }
        }
        "phux_terminal_create" | "phux_execution_result" => {
            let socket = take(&mut args, "socket");
            args = json!({ "request_json": args });
            if socket.is_string() {
                args["socket"] = socket;
            }
        }
        _ => {}
    }
    if let Some(argument) = cli_inputs::without_flag(name, &args) {
        return Err(not_yet(&format!("`{argument}` of {name}")));
    }
    let mut words = cli_inputs::argv(name, &args);
    if is_denial {
        "deny".clone_into(&mut words[0]);
    }
    Ok(words)
}

/// `key` out of `args`; `null` when it is not there.
fn take(args: &mut Value, key: &str) -> Value {
    args.as_object_mut()
        .and_then(|args| args.remove(key))
        .unwrap_or_default()
}

/// `phux watch` prints one event a line and cannot be told to end after so
/// many, so it is stopped here after `max_events`.
async fn watch(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    let mut args = args.clone();
    let most = take(&mut args, "max_events").as_u64();
    if args.get("target").is_none() {
        args["all"] = json!(true);
    }
    let (mut child, stdout, stderr) = adapter.spawn_capturing(words("phux_watch", &args)?, None)?;
    let mut events: Vec<Value> = Vec::new();
    let collect = async {
        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await? {
            events.extend(serde_json::from_str::<Value>(&line));
            if most.is_some_and(|most| events.len() as u64 >= most) {
                child.kill().await?;
                return Ok(None);
            }
        }
        child.wait().await.map(Some)
    };
    let (ended, why) = tokio::join!(collect, read_stderr(stderr));
    let ended = ended
        .map_err(|err: std::io::Error| ToolError::new(format!("phux CLI I/O failed: {err}")))?;
    // When the server goes away, what came before it did is still the result.
    if events.is_empty()
        && let Some(status) = ended.filter(|status| !is_result(*status))
    {
        return Err(said(status, &why?));
    }
    Ok(json!(WatchDocument {
        schema_version: 3,
        count: events.len(),
        events,
    }))
}

/// `phux agent surface snapshot` prints the picture itself.
async fn surface(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    let words = words("phux_surface_snapshot", args)?;
    let (status, bytes, stderr) = adapter.execute_raw(words, None, UNTIL_CANCELLED).await?;
    if !status.success() {
        return Err(said(status, &stderr));
    }
    Ok(surface_json(&Document {
        // A picture is made for who asks, so there is no other of it.
        seq: u64::from(!bytes.is_empty()),
        bytes,
        content_type: None,
    }))
}

/// `phux agent tree follow --until` prints the tree that matched. That none
/// did in time is a result here.
async fn tree_wait(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    let mut args = args.clone();
    if args.get("timeout_secs").is_none() {
        args["timeout_secs"] = json!(WAIT_DEFAULT_SECS);
    }
    let words = words("phux_tree_wait", &args)?;
    let (status, output) = adapter.execute(words, UNTIL_CANCELLED).await?;
    if let Ok(mut document) = serde_json::from_str::<Value>(&output.stdout) {
        document["outcome"] = json!("matched");
        return Ok(document);
    }
    let why = said(status, &output.stderr);
    if why.document()["error"]["code"] == codes::TIMED_OUT {
        return Ok(json!(TreeWaitDocument::unmatched("timed_out")));
    }
    Err(why)
}

fn is_result(status: ExitStatus) -> bool {
    status.success() || status.code() == Some(TIMED_OUT)
}

/// What the verb said on standard error. Its last line is the error document;
/// a warning may stand before it.
fn said(status: ExitStatus, stderr: &str) -> ToolError {
    let words = stderr.trim();
    let last = words.lines().next_back().unwrap_or_default();
    if serde_json::from_str::<Value>(last).is_ok_and(|said| said["error"].is_object()) {
        return ToolError::new(last);
    }
    if words.is_empty() {
        return ToolError::new(format!("phux CLI exited with {status}"));
    }
    ToolError::new(words)
}

fn not_yet(what: &str) -> ToolError {
    let message = format!("{what} does not work on a phux 2.0 server yet");
    contract_error(codes::UNSUPPORTED_SERVER, message, "", 2)
}

#[cfg(test)]
mod tests;
