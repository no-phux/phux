//! The stdio JSON-RPC loop: one writer, abortable `tools/call` tasks.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::task::{AbortHandle, JoinSet};

use phux_client::contract::codes;

use super::{Dispatcher, MCP_PROTOCOL_VERSION, default_dispatcher};
use crate::contracts::tool_content;
use crate::jsonrpc::{
    INTERNAL_ERROR, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR, REQUEST_CANCELLED, Request,
};
use crate::successor::{Installed, Successor};
use crate::tools;

/// Drive the protocol with each tool call an abortable task. Only this loop
/// writes, so output stays framed while replies complete out of order.
pub(super) async fn serve_io<R, W>(
    reader: R,
    writer: W,
    dispatcher: Dispatcher,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    serve_until_replaced(reader, writer, dispatcher, &Installed::here()).await
}

/// [`serve_io`], which `installed` takes over from once the phux server speaks
/// a newer protocol major.
pub(super) async fn serve_until_replaced<R, W>(
    reader: R,
    mut writer: W,
    dispatcher: Dispatcher,
    installed: &Installed,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    // Tools such as `phux_send_keys` connect through `phux-client`, which
    // would otherwise announce the headless `phux-cli` token.
    phux_client::attach::connection::install_client_name(Some(
        phux_client::attach::connection::product_client_name(
            phux_client::attach::connection::MCP_CLIENT_PRODUCT,
        ),
    ));
    // `next_line` keeps a half-read message when a reply wins the race;
    // `read_line` would drop it, and with it an agent's call.
    let mut lines = reader.lines();
    let mut in_flight = InFlight {
        tasks: JoinSet::new(),
        pending: std::collections::HashMap::new(),
    };
    let mut initialize = None;
    let mut relay = Relay::default();

    loop {
        tokio::select! {
            read = lines.next_line() => {
                let line = match read {
                    Ok(None) => {
                        in_flight.abort_all().await;
                        return Ok(());
                    }
                    Err(err) => {
                        in_flight.abort_all().await;
                        return Err(err);
                    }
                    Ok(Some(line)) => line,
                };
                if !relay.pass_on(&line, &in_flight) {
                    let params = handle_message(&line, &mut writer, &dispatcher, &mut in_flight).await?;
                    initialize = params.or(initialize);
                }
            }
            joined = in_flight.tasks.join_next(), if !in_flight.tasks.is_empty() => {
                if let Some(Ok((key, mut response, failure))) = joined
                    && in_flight.pending.remove(&key).is_some()
                {
                    let changed = relay
                        .take_over(installed, failure, initialize.as_ref(), &mut response)
                        .await;
                    write_response(&mut writer, &response).await?;
                    if changed {
                        write_response(&mut writer, &tools_changed()).await?;
                    }
                }
            }
            answer = relay.next() => {
                for message in answer {
                    write_line(&mut writer, &message).await?;
                }
            }
        }
    }
}

/// The newer tool server that answers once it has taken over.
#[derive(Default)]
struct Relay {
    successor: Option<Successor>,
    /// Requests it has yet to answer, by key.
    asked: std::collections::HashMap<String, Value>,
}

impl Relay {
    /// Send `line` to the successor. `false` when there is none, or when the
    /// line cancels a call this program still runs.
    fn pass_on(&mut self, line: &str, in_flight: &InFlight) -> bool {
        let Some(successor) = &self.successor else {
            return false;
        };
        let message = line.trim();
        let request = parse_request(message).ok();
        let cancels = (request.as_ref())
            .filter(|request| request.method == "notifications/cancelled")
            .and_then(|request| request.params.as_ref()?.get("requestId"));
        if cancels.is_some_and(|id| in_flight.pending.contains_key(&request_key(id))) {
            return false;
        }
        if let Some(id) = request.and_then(|request| request.id) {
            self.asked.insert(request_key(&id), id);
        }
        successor.send(message);
        true
    }

    /// What to write to the client next. Pending while nothing has taken over.
    async fn next(&mut self) -> Vec<String> {
        let Some(successor) = &mut self.successor else {
            return std::future::pending().await;
        };
        if let Ok(Some(message)) = successor.next().await {
            if let Ok(answer) = serde_json::from_str::<Value>(&message)
                && answer.get("method").is_none()
            {
                self.asked.remove(&request_key(&answer["id"]));
            }
            return vec![message];
        }
        // It ended. This program answers again, and tries it again when the
        // server refuses the next call.
        self.successor = None;
        let lost = self.asked.drain().map(|(_, id)| {
            let why = "the newer phux tool server ended before it answered; try again";
            response_line(&crate::jsonrpc::error(id, INTERNAL_ERROR, why))
        });
        lost.collect()
    }

    /// Let the installed phux take over when `failure` says the server speaks a
    /// newer major. Returns whether it did. `response`, the failed call's, then
    /// says to call again: the call is not repeated here, because an earlier
    /// part of it may have been carried out before the server changed.
    async fn take_over(
        &mut self,
        installed: &Installed,
        failure: Option<String>,
        initialize: Option<&Value>,
        response: &mut Value,
    ) -> bool {
        let Some(failure) = failure.filter(|_| self.successor.is_none()) else {
            return false;
        };
        let Some(result) = installed.take_over(&failure, initialize).await else {
            return false;
        };
        let id = response["id"].clone();
        let (code, message, remedy, took_over) = match result {
            Ok(successor) => {
                self.successor = Some(successor);
                let message = "phux was updated while this agent was running; its tools now come \
                               from the new version";
                (
                    codes::UPDATED,
                    message.to_owned(),
                    "call the tool again",
                    true,
                )
            }
            Err(why) => {
                let message = format!(
                    "the phux server was updated past these tools, and no installed phux can take \
                     over: {why}"
                );
                let remedy = "update phux on this computer, then call the tool again; the server \
                              is fine, leave it running";
                (codes::TRANSPORT, message, remedy, false)
            }
        };
        let error = tools::contract_error(code, message, remedy, 1);
        *response = crate::jsonrpc::success(id, tool_content(&error.document(), true));
        took_over
    }
}

/// The client may list the tools again: the new version's differ.
fn tools_changed() -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })
}

/// In-flight tool calls, keyed by the JSON-RPC request id each answers.
struct InFlight {
    /// Each call's key, response, and failure text if it failed.
    tasks: JoinSet<(String, Value, Option<String>)>,
    pending: std::collections::HashMap<String, (Value, AbortHandle)>,
}

impl InFlight {
    /// Abort and drain every tracked call, so none outlives the loop.
    async fn abort_all(&mut self) {
        for (_, task) in self.pending.drain().map(|(_, value)| value) {
            task.abort();
        }
        self.tasks.abort_all();
        while self.tasks.join_next().await.is_some() {}
    }
}

/// Parse one line and route it, writing whatever reply it owes. A blank
/// line is not a message. Returns the parameters of an `initialize`.
async fn handle_message(
    line: &str,
    writer: &mut (impl AsyncWrite + Unpin),
    dispatcher: &Dispatcher,
    in_flight: &mut InFlight,
) -> std::io::Result<Option<Value>> {
    let message = line.trim();
    if message.is_empty() {
        return Ok(None);
    }
    let request = match parse_request(message) {
        Ok(request) => request,
        Err(response) => return write_response(writer, &response).await.map(|()| None),
    };

    if request.method == "notifications/cancelled" {
        cancel_request(&request, writer, in_flight).await?;
        return Ok(None);
    }
    if request.method == "tools/call" && !request.is_notification() {
        spawn_tools_call(request, writer, dispatcher, in_flight).await?;
        return Ok(None);
    }
    let initialize = (request.method == "initialize")
        .then(|| request.params.clone().unwrap_or_else(|| json!({})));
    if let Some(response) = handle_request(request).await {
        write_response(writer, &response).await?;
    }
    Ok(initialize)
}

/// Abort the cancelled request's task and answer it with a cancellation
/// error; an untracked id (already finished) is ignored.
async fn cancel_request(
    request: &Request,
    writer: &mut (impl AsyncWrite + Unpin),
    in_flight: &mut InFlight,
) -> std::io::Result<()> {
    let Some(cancelled_id) = request
        .params
        .as_ref()
        .and_then(|params| params.get("requestId"))
    else {
        return Ok(());
    };
    let Some((id, task)) = in_flight.pending.remove(&request_key(cancelled_id)) else {
        return Ok(());
    };
    task.abort();
    let response = crate::jsonrpc::error(id, REQUEST_CANCELLED, "request cancelled");
    write_response(writer, &response).await
}

/// Start a `tools/call` as an abortable task keyed by request id; reusing
/// an in-flight id is an invalid request.
async fn spawn_tools_call(
    request: Request,
    writer: &mut (impl AsyncWrite + Unpin),
    dispatcher: &Dispatcher,
    in_flight: &mut InFlight,
) -> std::io::Result<()> {
    let id = request.id.clone().unwrap_or(Value::Null);
    let key = request_key(&id);
    let std::collections::hash_map::Entry::Vacant(entry) = in_flight.pending.entry(key.clone())
    else {
        let response = crate::jsonrpc::error(id, INVALID_REQUEST, "duplicate in-flight request id");
        return write_response(writer, &response).await;
    };
    let params = request.params;
    let dispatcher = Arc::clone(dispatcher);
    let task_id = id.clone();
    let abort = in_flight.tasks.spawn(async move {
        let (response, failure) =
            handle_tools_call_with(task_id, params.as_ref(), dispatcher.as_ref()).await;
        (key, response, failure)
    });
    entry.insert((id, abort));
    Ok(())
}

fn request_key(id: &Value) -> String {
    serde_json::to_string(id).unwrap_or_else(|_| "null".to_owned())
}

async fn write_response(
    writer: &mut (impl AsyncWrite + Unpin),
    response: &Value,
) -> std::io::Result<()> {
    write_line(writer, &response_line(response)).await
}

async fn write_line(writer: &mut (impl AsyncWrite + Unpin), line: &str) -> std::io::Result<()> {
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

fn response_line(response: &Value) -> String {
    serde_json::to_string(response).unwrap_or_else(|err| {
        serde_json::to_string(&crate::jsonrpc::error(
            Value::Null,
            INTERNAL_ERROR,
            format!("failed to serialize response: {err}"),
        ))
        .unwrap_or_else(|_| {
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"serialization failed"}}"#
                .to_owned()
        })
    })
}

/// Parse one message; a malformed one is a parse error with a null id (the
/// request id is unrecoverable).
pub(super) fn parse_request(message: &str) -> Result<Request, Value> {
    serde_json::from_str(message).map_err(|err| {
        crate::jsonrpc::error(Value::Null, PARSE_ERROR, format!("parse error: {err}"))
    })
}

/// Dispatch a parsed request; `None` for a notification (no reply).
pub(super) async fn handle_request(request: Request) -> Option<Value> {
    let is_notification = request.is_notification();
    let id = request.id.clone().unwrap_or(Value::Null);

    match request.method.as_str() {
        "initialize" => Some(crate::jsonrpc::success(
            id,
            initialize_result(request.params.as_ref()),
        )),
        "notifications/initialized" | "notifications/cancelled" => None,
        "tools/list" => Some(crate::jsonrpc::success(
            id,
            json!({ "tools": tools::served_catalog() }),
        )),
        "tools/call" if is_notification => None,
        "tools/call" => Some(handle_tools_call(id, request.params.as_ref()).await),
        "ping" => Some(crate::jsonrpc::success(id, json!({}))),
        _ if is_notification => None,
        other => Some(crate::jsonrpc::error(
            id,
            METHOD_NOT_FOUND,
            format!("method not found: {other}"),
        )),
    }
}

/// The `initialize` result: protocol version, advertised capabilities, and
/// server identity. Preserve older hosts' supported revision when requested.
pub(super) fn initialize_result(params: Option<&Value>) -> Value {
    let requested = params
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str);
    let version = requested
        .filter(|version| ["2024-11-05", "2025-03-26", MCP_PROTOCOL_VERSION].contains(version))
        .unwrap_or(MCP_PROTOCOL_VERSION);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": true } },
        "serverInfo": {
            "name": "phux",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// Handle `tools/call`: a tool failure is a successful JSON-RPC response
/// carrying `isError: true`, never a JSON-RPC error or a crash. Its text comes
/// back too.
async fn handle_tools_call(id: Value, params: Option<&Value>) -> Value {
    let dispatcher = default_dispatcher();
    handle_tools_call_with(id, params, dispatcher.as_ref())
        .await
        .0
}

async fn handle_tools_call_with(
    id: Value,
    params: Option<&Value>,
    dispatcher: &(dyn Fn(String, Value) -> super::DispatchFuture + Send + Sync),
) -> (Value, Option<String>) {
    let invalid = |id, why| (crate::jsonrpc::error(id, INVALID_REQUEST, why), None);
    let Some(params) = params else {
        return invalid(id, "tools/call requires params");
    };
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return invalid(id, "tools/call requires a string `name`");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    match dispatcher(name.to_owned(), args).await {
        Ok(value) => (
            crate::jsonrpc::success(id, tool_content(&value, false)),
            None,
        ),
        Err(error) => (
            crate::jsonrpc::success(id, tool_content(&error.document(), true)),
            Some(error.to_string()),
        ),
    }
}

#[cfg(test)]
mod tests;
