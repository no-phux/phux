use phux_client::agent::document::{AgentListRequest, AgentTargetRequest};
use serde_json::Value;

use crate::cli_tools::typed_schema;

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

#[cfg(test)]
mod tests {
    use super::super::tests::{assert_argv, fake_cli};
    use serde_json::json;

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

    #[tokio::test]
    async fn list_rejects_invalid_filters() {
        for args in [
            json!({ "states": ["sleeping"] }),
            json!({ "states": "blocked" }),
            json!({ "states": [false] }),
            json!({ "states": vec!["idle"; 65] }),
            json!({ "query": false }),
            json!({ "query": "" }),
            json!({ "query": "x".repeat(4097) }),
        ] {
            let refused = crate::tools::call_registered("phux_agent_list", &args).await;
            let why = refused.expect_err("an invalid filter");
            assert!(!why.0.contains("could not execute"), "{args}: {why}");
        }
    }
}
