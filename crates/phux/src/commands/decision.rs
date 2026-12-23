//! One local keeper API for command, JSON-RPC and replayable change streams.

use std::io::{self, BufRead as _, Read as _};
use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};

pub(super) use super::decision_live::call;

/// Review and answer durable decisions
///
/// With no arguments, open keyboard triage. Tab switches views; j/k move;
/// Enter opens a decision, Space steers, p visits its live pane, q quits.
///
/// Use list, get, put, act or events with a JSON object. A write uses
/// `expected_revision`; act also requires a stable `request_id`. Watch emits
/// decision.changed notifications. rpc accepts one JSON-RPC 2.0 call per line.
///
/// Exit status: 0 success; 1 the request failed; 2 invalid command line.
#[derive(Debug, usage::Args)]
#[usage(
    example = "phux decision list --json",
    example = "phux decision put - --json",
    example = "phux decision watch"
)]
pub(crate) struct Args {
    /// list, get, put, act, events, watch, or rpc.
    #[usage(value_name = "METHOD")]
    pub(crate) method: Option<String>,
    /// Parameter object or - for stdin. Defaults to {}.
    #[usage(value_name = "JSON")]
    params: Option<String>,
    #[usage(flatten)]
    json: super::JsonOpt,
}

pub(crate) fn run(args: &Args, socket: Option<&Path>) -> ExitCode {
    let json = args.json.json;
    let client = match super::mission::client_watching(json, socket.map(Path::to_path_buf)) {
        Ok(client) => client,
        Err(exit) => return exit,
    };
    if args.method.is_none() && !json {
        return super::triage::run(socket, client);
    }
    let call = |method: &str, params| call(socket, &client, method, params);
    let method = args.method.as_deref().unwrap_or("list");
    match execute(method, args.params.as_deref(), json, &call) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => super::json_err::Refusal::new(
            super::json_err::codes::MISSION_STORE,
            error,
            "refresh with `phux decision list --json` before retrying",
            crate::exit_codes::EXIT_FAILURE,
        )
        .emit(json),
    }
}

type Call<'a> = dyn Fn(&str, Value) -> Result<Value, String> + 'a;

fn execute(method: &str, raw: Option<&str>, json: bool, call: &Call<'_>) -> Result<(), String> {
    if method == "rpc" {
        return rpc(call).map_err(|e| e.to_string());
    }
    let params: Value = match raw {
        Some("-") => serde_json::from_reader(io::stdin().take(1 << 20)),
        other => serde_json::from_str(other.unwrap_or("{}")),
    }
    .map_err(|e| e.to_string())?;
    if method == "watch" {
        return watch(call, params);
    }
    let result = call(&format!("decision.{method}"), params)?;
    if json {
        outln!("{result}");
    } else {
        outln!("{result:#}");
    }
    Ok(())
}

fn watch(call: &Call<'_>, mut params: Value) -> Result<(), String> {
    loop {
        let page = call("decision.events", params.clone())?;
        for event in page["events"].as_array().ok_or("invalid events response")? {
            let change = json!({"jsonrpc":"2.0","method":"decision.changed",
                "params":{"id":event["id"],"revision":event["revision"],"seq":event["seq"]}});
            outln!("{change}");
        }
        params["after"] = page["next_after"].clone();
        if params["after"] == page["cursor"] {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}

fn rpc(call: &Call<'_>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    loop {
        let mut line = String::new();
        if input.by_ref().take(1 << 20).read_line(&mut line)? == 0 {
            return Ok(());
        }
        if line.len() == 1 << 20 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too large",
            ));
        }
        if let Some(reply) = rpc_line(&line, call) {
            outln!("{reply}");
        }
    }
}

fn rpc_line(line: &str, call: &Call<'_>) -> Option<Value> {
    let error = |id: &Value, code: i32, message: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}});
    let Ok(req) = serde_json::from_str::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "Parse error"));
    };
    let id = &req["id"];
    let Some(method) = req["method"].as_str() else {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    };
    if req["jsonrpc"] != "2.0" || !matches!(id, Value::Null | Value::String(_) | Value::Number(_)) {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    let reply = match method {
        name @ ("decision.get" | "decision.list" | "decision.put" | "decision.act"
        | "decision.events") => {
            let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            // Only an explicit one-shot local act grants a rule the
            // caller's approval authority over this particular hold.
            if !params.is_object() || (name == "decision.act" && params.get("rule").is_some()) {
                return req.get("id").map(|_| error(id, -32602, "Invalid params"));
            }
            match call(name, params) {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err(message) => json!({"jsonrpc":"2.0","id":id,
                    "error":{"code":-32000,"message":"Decision request failed","data":{"reason":message}}}),
            }
        }
        _ => error(id, -32601, "Method not found"),
    };
    req.get("id").map(|_| reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_requests_dispatch_and_notifications_are_silent() -> Result<(), &'static str> {
        let calls = std::cell::Cell::new(0);
        let call = |method: &str, params: Value| {
            assert_eq!(method, "decision.list");
            assert_eq!(params, json!({}));
            calls.set(calls.get() + 1);
            Ok(json!({"schema_version":1,"items":[]}))
        };
        for (line, code) in [
            ("{", -32700),
            ("{}", -32600),
            (r#"{"jsonrpc":"2.0","id":3,"method":"mail.send"}"#, -32601),
            (
                r#"{"jsonrpc":"2.0","id":4,"method":"decision.act","params":{"rule":"return {approve=true}"}}"#,
                -32602,
            ),
        ] {
            let reply = rpc_line(line, &call).ok_or("missing protocol error")?;
            assert_eq!(reply["error"]["code"], code);
        }
        assert_eq!(calls.get(), 0);
        assert!(rpc_line(r#"{"jsonrpc":"2.0","method":"decision.list"}"#, &call).is_none());
        let reply = rpc_line(
            r#"{"jsonrpc":"2.0","method":"decision.list","id":"a"}"#,
            &call,
        )
        .ok_or("missing list response")?;
        assert_eq!(reply["id"], "a");
        assert_eq!(reply["result"]["items"], json!([]));
        assert_eq!(calls.get(), 2);
        Ok(())
    }
}
