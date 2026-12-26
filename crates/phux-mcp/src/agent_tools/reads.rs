use serde_json::{Value, json};

use phux_client::agent::detect::agents_document;
use phux_client::agent::document::{AgentListRequest, AgentTargetRequest};
use phux_client::agent::reads::{self, ListFilter, ReadError};
use phux_client::contract::{self, Refusal};
use phux_client::selector::Selector;

use crate::cli_tools::{typed_args, typed_schema};
use crate::tools::{ToolError, cli_refusal_error, socket_arg, transport_refusal_at};

/// The CLI's status for a whole-fleet miss.
const EXIT_FAILURE: u8 = 1;

/// The CLI's status for a miss against a partial fleet view.
const EXIT_PARTIAL_VIEW: u8 = 3;

// -----------------------------------------------------------------------------
// list / show / explain — the level reads.
// -----------------------------------------------------------------------------

pub(super) fn list_schema() -> Value {
    typed_schema::<AgentListRequest>(
        "phux_agent_list",
        "List every pane's projected agent state (declared phux.agent/v1 record where present, \
         otherwise the server's detector). This is a LEVEL read: it asserts only the absence of \
         contrary evidence, so a pane reported `idle` may equally be finished, crashed, or \
         running a program with no detection manifest. Use phux_agent_wait for a completion gate. \
         Optional states are ORed; query words are ANDed across inventory fields, never terminal contents.",
    )
}

pub(super) fn show_schema() -> Value {
    typed_schema::<AgentTargetRequest>(
        "phux_agent_show",
        "Show the projected agent state for one pane. LEVEL read — see phux_agent_list for what \
         that does and does not assert.",
    )
}

pub(super) fn explain_schema() -> Value {
    typed_schema::<AgentTargetRequest>(
        "phux_agent_explain",
        "Show one pane's projected agent state together with the evidence behind it: every \
         detection source that fired, its confidence, and what it observed. Use this when a \
         state looks wrong. The offline capture-file mode of the CLI verb is deliberately not \
         exposed here — it is a manifest-authoring debugger over a local file, not a \
         control-plane read.",
    )
}

pub(super) async fn list(args: &Value) -> Result<Value, ToolError> {
    let request = typed_args::<AgentListRequest>(args)?;
    let socket = socket_arg(args)?;
    let filter = ListFilter {
        states: &request.states,
        query: request.query.as_deref(),
    };
    let projection = reads::list(&socket, &filter, &mut Vec::new())
        .await
        .map_err(|err| read_error(&err, None, &socket, "agent list"))?;
    Ok(json!(agents_document(&projection.reports)))
}

/// `phux_agent_show` and `phux_agent_explain`: one document, since the
/// `--json` view of both verbs is the same report.
pub(super) async fn projection(args: &Value) -> Result<Value, ToolError> {
    let AgentTargetRequest { target, .. } = typed_args(args)?;
    let socket = socket_arg(args)?;
    let selector = own_or_focused(cli_selector(target.as_deref())?, &socket)?;
    let projection = reads::show(&socket, &selector, &mut Vec::new())
        .await
        .map_err(|err| read_error(&err, target.as_deref(), &socket, "agent"))?;
    Ok(json!(agents_document(&projection.reports)))
}

/// `target` parsed as `phux agent show` parses it. That verb reports a
/// malformed selector as its human error line even under `--json`, and the
/// tool has always carried that line as its error text.
fn cli_selector(target: Option<&str>) -> Result<Selector, ToolError> {
    let Some(target) = target else {
        return Ok(Selector::Current);
    };
    phux_client::selector::parse(target)
        .map_err(|err| ToolError::new(format!("phux: error: invalid target '{target}': {err}")))
}

/// `.`, or no target, as `phux agent show` takes it: the pane this server runs
/// in, and only outside every pane the focused one.
pub(super) fn own_or_focused(
    selector: Selector,
    socket: &std::path::Path,
) -> Result<Selector, ToolError> {
    if selector != Selector::Current {
        return Ok(selector);
    }
    let own = phux_client::own_pane::resolve(socket);
    match (own.target(), own.doubt()) {
        (Some(id), _) => Ok(Selector::ResourceId(id)),
        (None, Some(doubt)) => Err(ToolError::new(format!("{doubt}; name the pane by its @id"))),
        (None, None) => Ok(selector),
    }
}

/// A level read's failure as the error document the CLI prints for it.
fn read_error(
    err: &ReadError,
    target: Option<&str>,
    socket: &std::path::Path,
    verb: &str,
) -> ToolError {
    match err {
        ReadError::Transport(err) => {
            cli_refusal_error(&transport_refusal_at(err, socket, verb), EXIT_FAILURE)
        }
        ReadError::Resolve(err) => cli_refusal_error(
            &Refusal::new(err.code(), err.to_string(), err.remedy()),
            err.exit_code(),
        ),
        ReadError::Miss(miss) => {
            let exit = if miss.degradation.is_complete() {
                EXIT_FAILURE
            } else {
                EXIT_PARTIAL_VIEW
            };
            cli_refusal_error(&contract::target_miss(target, &miss.degradation), exit)
        }
        ReadError::Ambiguous(message) => cli_refusal_error(
            &Refusal::new(
                contract::codes::AMBIGUOUS_TARGET,
                message.clone(),
                "name one pane by its @id",
            ),
            2,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_argv, fake_cli};
    use super::*;

    /// `phux_agent_send_keys` executes the exact canonical argv, with the
    /// `--` separator ahead of the caller-supplied positionals.
    #[tokio::test]
    async fn send_keys_executes_the_exact_canonical_argv() {
        let (_temp, adapter, log) = fake_cli();
        assert_argv(
            &adapter,
            &log,
            "phux_agent_send_keys",
            json!({
                "target": "@7", "keys": ["yes", "Enter"],
                "expect_agent": "bot", "expect_kind": "codex", "socket": "/sock"
            }),
            &[
                "agent",
                "send-keys",
                "--expect-agent",
                "bot",
                "--expect-kind",
                "codex",
                "--json",
                "--socket",
                "/sock",
                "--",
                "@7",
                "yes",
                "Enter",
            ],
        )
        .await;
    }

    /// Invalid filters are refused before the socket is dialed: each is an
    /// argument error, not the dead socket's `no_server`.
    #[tokio::test]
    async fn list_rejects_invalid_filters_before_dialing() {
        for mut args in [
            json!({ "states": ["sleeping"] }),
            json!({ "states": "blocked" }),
            json!({ "states": [false] }),
            json!({ "states": vec!["idle"; 65] }),
            json!({ "query": false }),
            json!({ "query": "" }),
            json!({ "query": "x".repeat(4097) }),
        ] {
            args["socket"] = json!("/nonexistent/phux-mcp-agent-list.sock");
            let err = list(&args).await.expect_err("an invalid filter");
            assert!(!err.0.contains("no_server"), "{args}: {}", err.0);
        }
    }
}
